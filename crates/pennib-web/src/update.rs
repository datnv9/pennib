//! Update from GitHub Releases, shared by the desktop app (`Help > Check for Updates`, status-bar notice) and
//! `pennib update`.
//!
//! Flow: `check()` asks the GitHub API for the latest release (one GET, nothing about the machine is sent besides a
//! generic User-Agent) and returns `Some(Release)` when it is newer than this build and has a package for this system.
//! `download()` fetches the package and its `.sha256` from the release, compares the SHA-256, unpacks to a staging
//! folder next to the install, and runs the new binary with `--version` before anything is replaced. `apply()` swaps the
//! files (Windows: the running exe is renamed to `*.old`, then the new one is copied in; Linux and bare macOS binaries:
//! atomic rename over the old file; macOS `.app`: the bundle is renamed aside and the new one moved in) and rolls back
//! when a step fails. `relaunch()` starts the new build after the old process exits.
//!
//! Download URLs are built here from a validated tag (`vX.Y.Z`) and fixed asset names, never taken from the API
//! reply. Network access is the system `curl` (System32\curl.exe on Windows), like the Git download.
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::Mutex;

pub const REPO: &str = "datnv9/pennib";
/// Automatic checks run at most this often (12 hours).
pub const CHECK_EVERY_SECS: u64 = 12 * 3600;
const STAGE: &str = ".pennib-update";

pub fn current() -> &'static str {
    env!("CARGO_PKG_VERSION")
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    /// Windows `.zip` with `pennib.exe` (and `pennib-web.exe`).
    Zip,
    /// Linux / bare macOS `.tar.gz` with `pennib` (and `pennib-web`).
    Tar,
    /// macOS `Pennib.app` in a `.zip`.
    MacApp,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Release {
    pub version: String,
    pub tag: String,
    pub page: String,
    pub notes: String,
    pub kind: Kind,
    pub asset: String,
    pub sha_asset: String,
}

/// Platform part of the asset names, or None when no package is published for this CPU / OS.
pub fn label() -> Option<&'static str> {
    match (std::env::consts::OS, std::env::consts::ARCH) {
        ("windows", "x86_64") => Some("windows-x64"),
        ("linux", "x86_64") => Some("linux-x64"),
        ("macos", "aarch64") => Some("macos-arm64"),
        ("macos", "x86_64") => Some("macos-x64"),
        _ => None,
    }
}

/// `1.2.3` or `v1.2.3` -> (1, 2, 3). Anything else (suffixes, fewer or more parts) is not a release tag.
pub fn parse_version(v: &str) -> Option<(u64, u64, u64)> {
    let mut it = v.strip_prefix('v').unwrap_or(v).split('.');
    let r = (it.next()?.parse().ok()?, it.next()?.parse().ok()?, it.next()?.parse().ok()?);
    if it.next().is_some() {
        return None;
    }
    Some(r)
}

pub fn is_newer(candidate: &str, than: &str) -> bool {
    match (parse_version(candidate), parse_version(than)) {
        (Some(a), Some(b)) => a > b,
        _ => false,
    }
}

fn pick(tag: &str, names: &[String], label: &str, mac_app: bool) -> Option<(Kind, String, String)> {
    let (kind, asset, sha) = match label {
        "windows-x64" => (Kind::Zip, format!("pennib-{tag}-windows-x64.zip"), format!("pennib-{tag}-windows-x64.zip.sha256")),
        "linux-x64" => (Kind::Tar, format!("pennib-{tag}-linux-x64.tar.gz"), format!("pennib-{tag}-linux-x64.tar.gz.sha256")),
        l if mac_app => (Kind::MacApp, format!("pennib-{tag}-{l}-app.zip"), format!("pennib-{tag}-{l}.sha256")),
        l => (Kind::Tar, format!("pennib-{tag}-{l}.tar.gz"), format!("pennib-{tag}-{l}.sha256")),
    };
    (names.contains(&asset) && names.contains(&sha)).then_some((kind, asset, sha))
}

/// Parse the `releases/latest` reply. Ok(None): not newer than `current`, a draft / pre-release, or not a `vX.Y.Z` tag.
pub fn parse_release(json: &str, label: &str, mac_app: bool, current: &str) -> Result<Option<Release>, String> {
    let v: serde_json::Value = serde_json::from_str(json).map_err(|e| format!("unreadable reply from GitHub: {e}"))?;
    if v["draft"].as_bool() == Some(true) || v["prerelease"].as_bool() == Some(true) {
        return Ok(None);
    }
    let Some(tag) = v["tag_name"].as_str() else { return Err("the GitHub reply has no tag_name".into()) };
    if parse_version(tag).is_none() || !tag.starts_with('v') || !is_newer(tag, current) {
        return Ok(None);
    }
    let names: Vec<String> = v["assets"].as_array().map(|a| a.iter().filter_map(|x| x["name"].as_str().map(str::to_string)).collect()).unwrap_or_default();
    let Some((kind, asset, sha_asset)) = pick(tag, &names, label, mac_app) else {
        return Err(format!("release {tag} has no package for this system ({label})"));
    };
    let notes: String = v["body"].as_str().unwrap_or("").chars().filter(|c| !c.is_control() || *c == '\n').take(900).collect();
    Ok(Some(Release {
        version: tag.trim_start_matches('v').to_string(),
        tag: tag.to_string(),
        page: format!("https://github.com/{REPO}/releases/tag/{tag}"),
        notes: notes.trim().to_string(),
        kind,
        asset,
        sha_asset,
    }))
}

/// `sha256sum` / `shasum -a 256` output ("<hex>  <name>" or "<hex> *<name>"): the hash listed for `name`.
pub fn sha_for(text: &str, name: &str) -> Option<String> {
    text.lines().find_map(|l| {
        let (h, n) = l.trim().split_once(char::is_whitespace)?;
        let n = n.trim().trim_start_matches('*');
        (n == name && h.len() == 64 && h.bytes().all(|b| b.is_ascii_hexdigit())).then(|| h.to_ascii_lowercase())
    })
}

// ---------------------------------------------------------------- network

fn loopback(u: &str) -> bool {
    u.starts_with("http://127.0.0.1:") || u.starts_with("http://localhost:")
}

/// Test hooks: a loopback URL in `PENNIB_UPDATE_API` / `PENNIB_UPDATE_DL` replaces GitHub. Anything else is ignored.
fn env_override(k: &str) -> Option<String> {
    std::env::var(k).ok().filter(|u| loopback(u))
}

fn curl_exe() -> PathBuf {
    #[cfg(windows)]
    {
        let root = std::env::var_os("SystemRoot").map(PathBuf::from).unwrap_or_else(|| PathBuf::from(r"C:\Windows"));
        root.join("System32").join("curl.exe")
    }
    #[cfg(not(windows))]
    {
        PathBuf::from("curl")
    }
}

fn run(cmd: &mut Command) -> Result<std::process::Output, String> {
    cmd.stdin(std::process::Stdio::null());
    crate::sys::no_window(cmd);
    cmd.output().map_err(|e| e.to_string())
}

fn curl(url: &str, out: Option<&Path>, max_secs: u32) -> Result<Vec<u8>, String> {
    let proto = if loopback(url) { "=http,https" } else { "=https" };
    let mut c = Command::new(curl_exe());
    c.args(["-fsSL", "--proto", proto, "--tlsv1.2", "--retry", "2", "--connect-timeout", "15", "--max-time", &max_secs.to_string()])
        .args(["-H", "User-Agent: pennib-updater", "-H", "Accept: application/vnd.github+json"]);
    if let Some(o) = out {
        c.arg("-o").arg(o);
    }
    c.arg(url);
    let o = run(&mut c).map_err(|e| format!("cannot run curl: {e}"))?;
    if !o.status.success() {
        let e = String::from_utf8_lossy(&o.stderr).trim().to_string();
        return Err(if e.is_empty() { format!("download failed (curl exit {:?})", o.status.code()) } else { format!("download failed: {e}") });
    }
    Ok(o.stdout)
}

fn running_in_mac_app() -> bool {
    cfg!(target_os = "macos") && std::env::current_exe().map(|e| e.ancestors().nth(3).is_some_and(|b| b.extension().is_some_and(|x| x == "app"))).unwrap_or(false)
}

/// Ask GitHub for the latest release. Ok(None): up to date (or no package for this system).
pub fn check() -> Result<Option<Release>, String> {
    let Some(label) = label() else { return Ok(None) };
    let api = env_override("PENNIB_UPDATE_API").unwrap_or_else(|| format!("https://api.github.com/repos/{REPO}/releases/latest"));
    let body = curl(&api, None, 20)?;
    parse_release(&String::from_utf8_lossy(&body), label, running_in_mac_app(), current())
}

// ---------------------------------------------------------------- install location

struct Target {
    /// Folder that holds the files: the exe folder, or the folder that holds `Pennib.app`.
    dir: PathBuf,
    exe: PathBuf,
    bundle: Option<PathBuf>,
}

fn target() -> Result<Target, String> {
    let exe = std::env::current_exe().map_err(|e| format!("cannot find this program: {e}"))?;
    if running_in_mac_app() {
        if let Some(b) = exe.ancestors().nth(3).map(Path::to_path_buf) {
            let dir = b.parent().ok_or("bad app location")?.to_path_buf();
            return Ok(Target { dir, exe, bundle: Some(b) });
        }
    }
    let dir = exe.parent().ok_or("bad program location")?.to_path_buf();
    Ok(Target { dir, exe, bundle: None })
}

fn exe_name(base: &str) -> String {
    if cfg!(windows) { format!("{base}.exe") } else { base.to_string() }
}

#[derive(Debug)]
pub struct Staged {
    pub version: String,
    pub kind: Kind,
    stage: PathBuf,
    payload: PathBuf,
}

fn tool(name: &str) -> PathBuf {
    #[cfg(windows)]
    {
        let root = std::env::var_os("SystemRoot").map(PathBuf::from).unwrap_or_else(|| PathBuf::from(r"C:\Windows"));
        root.join("System32").join(name)
    }
    #[cfg(not(windows))]
    {
        PathBuf::from(name)
    }
}

/// Download `rel` into a staging folder next to the install, check it and make sure the new build runs.
pub fn download(rel: &Release, say: &dyn Fn(&str)) -> Result<Staged, String> {
    let t = target()?;
    let stage = t.dir.join(STAGE);
    let _ = std::fs::remove_dir_all(&stage);
    std::fs::create_dir_all(&stage).map_err(|e| format!("cannot write to {}: {e}", t.dir.display()))?;
    let r = download_into(rel, &stage, say);
    if r.is_err() {
        let _ = std::fs::remove_dir_all(&stage);
    }
    r
}

fn download_into(rel: &Release, stage: &Path, say: &dyn Fn(&str)) -> Result<Staged, String> {
    let base = env_override("PENNIB_UPDATE_DL").unwrap_or_else(|| format!("https://github.com/{REPO}/releases/download/{}", rel.tag));
    let pkg = stage.join(&rel.asset);
    say(&format!("Downloading {} ...", rel.asset));
    curl(&format!("{base}/{}", rel.asset), Some(&pkg), 600)?;
    say("Checking the SHA-256 ...");
    let sums = curl(&format!("{base}/{}", rel.sha_asset), None, 60)?;
    let want = sha_for(&String::from_utf8_lossy(&sums), &rel.asset).ok_or_else(|| format!("{} does not list {}", rel.sha_asset, rel.asset))?;
    let got = crate::gitbin::sha256_file(&pkg)?;
    if got != want {
        return Err(format!("the download does not match its SHA-256 (expected {want}, got {got}); nothing was changed"));
    }
    say("Unpacking ...");
    let out = stage.join("x");
    std::fs::create_dir_all(&out).map_err(|e| e.to_string())?;
    let mut c = match rel.kind {
        Kind::Zip => {
            let mut c = Command::new(tool("tar.exe"));
            c.arg("-xf").arg(&pkg).arg("-C").arg(&out);
            c
        }
        Kind::Tar => {
            let mut c = Command::new(tool("tar"));
            c.arg("-xzf").arg(&pkg).arg("-C").arg(&out);
            c
        }
        Kind::MacApp => {
            let mut c = Command::new("ditto");
            c.args(["-x", "-k"]).arg(&pkg).arg(&out);
            c
        }
    };
    let o = run(&mut c)?;
    if !o.status.success() {
        return Err(format!("unpacking failed: {}", String::from_utf8_lossy(&o.stderr).trim()));
    }
    let payload = find_payload(&out, rel.kind)?;
    let exe = match rel.kind {
        Kind::MacApp => payload.join("Contents/MacOS/pennib"),
        _ => payload.join(exe_name("pennib")),
    };
    say("Checking the new version runs ...");
    let o = run(Command::new(&exe).arg("--version")).map_err(|e| format!("the new build does not start: {e}"))?;
    let said = String::from_utf8_lossy(&o.stdout);
    if !o.status.success() || !said.contains(&rel.version) {
        return Err(format!("the new build did not report version {} (it said: {})", rel.version, said.trim()));
    }
    Ok(Staged { version: rel.version.clone(), kind: rel.kind, stage: stage.to_path_buf(), payload })
}

fn find_payload(out: &Path, kind: Kind) -> Result<PathBuf, String> {
    let rd = std::fs::read_dir(out).map_err(|e| e.to_string())?;
    for e in rd.flatten() {
        let p = e.path();
        let ok = match kind {
            Kind::MacApp => p.extension().is_some_and(|x| x == "app") && p.is_dir(),
            _ => p.is_dir() && p.join(exe_name("pennib")).is_file(),
        };
        if ok {
            return Ok(p);
        }
    }
    Err("the package does not contain the expected files".into())
}

// ---------------------------------------------------------------- replace

static LAUNCH: Mutex<Option<PathBuf>> = Mutex::new(None);

/// Put `new` in place of `dest`; returns a backup path to restore on failure (Windows) when there is one.
fn replace_file(dest: &Path, new: &Path) -> Result<Option<PathBuf>, String> {
    #[cfg(windows)]
    {
        let old = PathBuf::from(format!("{}.old", dest.display()));
        let _ = std::fs::remove_file(&old);
        let had = dest.exists();
        if had {
            std::fs::rename(dest, &old).map_err(|e| format!("cannot move {} aside: {e}", dest.display()))?;
        }
        if let Err(e) = std::fs::copy(new, dest) {
            if had {
                let _ = std::fs::rename(&old, dest);
            }
            return Err(format!("cannot write {}: {e}", dest.display()));
        }
        Ok(had.then_some(old))
    }
    #[cfg(not(windows))]
    {
        use std::os::unix::fs::PermissionsExt;
        let tmp = dest.with_file_name(format!(".{}.new", dest.file_name().map(|s| s.to_string_lossy().into_owned()).unwrap_or_default()));
        std::fs::copy(new, &tmp).map_err(|e| format!("cannot write {}: {e}", tmp.display()))?;
        let _ = std::fs::set_permissions(&tmp, std::fs::Permissions::from_mode(0o755));
        std::fs::rename(&tmp, dest).map_err(|e| {
            let _ = std::fs::remove_file(&tmp);
            format!("cannot replace {}: {e}", dest.display())
        })?;
        Ok(None)
    }
}

/// Swap the installed files for the staged ones. On error nothing is left half replaced where a rollback is possible.
pub fn apply(st: &Staged) -> Result<(), String> {
    let t = target()?;
    let r = match (&st.kind, &t.bundle) {
        (Kind::MacApp, Some(b)) => apply_bundle(b, &st.payload),
        (Kind::MacApp, None) => Err("this copy of Pennib is not inside an .app".to_string()),
        (_, _) => apply_exes(&t, &st.payload),
    };
    let _ = std::fs::remove_dir_all(&st.stage);
    r
}

fn apply_exes(t: &Target, payload: &Path) -> Result<(), String> {
    let mut backups: Vec<(PathBuf, PathBuf)> = vec![];
    for (i, base) in ["pennib-web", "pennib"].iter().enumerate() {
        let name = exe_name(base);
        let new = payload.join(&name);
        let dest = t.dir.join(&name);
        if !new.is_file() || (i == 0 && !dest.exists()) {
            continue;
        }
        let dest = if i == 1 { t.exe.clone() } else { dest };
        match replace_file(&dest, &new) {
            Ok(Some(old)) => backups.push((dest, old)),
            Ok(None) => {}
            Err(e) => {
                for (d, o) in backups.iter().rev() {
                    let _ = std::fs::remove_file(d);
                    let _ = std::fs::rename(o, d);
                }
                return Err(e);
            }
        }
    }
    *LAUNCH.lock().unwrap() = Some(t.exe.clone());
    Ok(())
}

fn apply_bundle(bundle: &Path, new: &Path) -> Result<(), String> {
    let aside = bundle.with_file_name(format!("{}.pennib-old", bundle.file_name().map(|s| s.to_string_lossy().into_owned()).unwrap_or_default()));
    let _ = std::fs::remove_dir_all(&aside);
    std::fs::rename(bundle, &aside).map_err(|e| format!("cannot move {} aside: {e}", bundle.display()))?;
    if let Err(e) = std::fs::rename(new, bundle) {
        let _ = std::fs::rename(&aside, bundle);
        return Err(format!("cannot move the new app into place: {e}"));
    }
    let _ = std::fs::remove_dir_all(&aside);
    *LAUNCH.lock().unwrap() = Some(bundle.to_path_buf());
    Ok(())
}

/// Start the updated build with the same command-line arguments. Call from the exit path after `apply`.
pub fn relaunch() {
    let Some(p) = LAUNCH.lock().unwrap().take() else { return };
    let args: Vec<std::ffi::OsString> = std::env::args_os().skip(1).collect();
    #[cfg(target_os = "macos")]
    let _ = {
        let mut c = Command::new("open");
        c.arg("-n").arg(&p);
        if !args.is_empty() {
            c.arg("--args").args(&args);
        }
        c.spawn()
    };
    #[cfg(not(target_os = "macos"))]
    let _ = Command::new(&p).args(&args).spawn();
}

/// True after a successful `apply` in this process.
pub fn pending_restart() -> bool {
    LAUNCH.lock().unwrap().is_some()
}

/// Remove what an earlier update left behind (`*.old` files, the staging folder, the previous app bundle).
pub fn cleanup_leftovers() {
    let Ok(t) = target() else { return };
    let _ = std::fs::remove_dir_all(t.dir.join(STAGE));
    for base in ["pennib", "pennib-web"] {
        let _ = std::fs::remove_file(t.dir.join(format!("{}.old", exe_name(base))));
    }
    if let Some(b) = &t.bundle {
        let _ = std::fs::remove_dir_all(b.with_file_name(format!("{}.pennib-old", b.file_name().map(|s| s.to_string_lossy().into_owned()).unwrap_or_default())));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn names(tag: &str) -> String {
        let n = [
            format!("pennib-{tag}-windows-x64.zip"),
            format!("pennib-{tag}-windows-x64.zip.sha256"),
            format!("pennib-{tag}-linux-x64.tar.gz"),
            format!("pennib-{tag}-linux-x64.tar.gz.sha256"),
            format!("pennib-{tag}-macos-arm64-app.zip"),
            format!("pennib-{tag}-macos-arm64.tar.gz"),
            format!("pennib-{tag}-macos-arm64.sha256"),
        ];
        n.iter().map(|x| format!("{{\"name\":\"{x}\"}}")).collect::<Vec<_>>().join(",")
    }
    fn reply(tag: &str, extra: &str) -> String {
        format!("{{\"tag_name\":\"{tag}\",\"body\":\"What's new\\n- fix\",{extra}\"assets\":[{}]}}", names(tag))
    }

    #[test]
    fn versions_compare_numerically() {
        assert!(is_newer("v0.1.10", "0.1.9"));
        assert!(is_newer("1.0.0", "v0.9.99"));
        assert!(!is_newer("v0.1.1", "0.1.1"));
        assert!(!is_newer("v0.1.0", "0.1.1"));
        assert_eq!(parse_version("v1.2"), None);
        assert_eq!(parse_version("v1.2.3.4"), None);
        assert_eq!(parse_version("v1.2.3-rc1"), None);
    }

    #[test]
    fn picks_the_package_for_each_system() {
        let r = parse_release(&reply("v0.2.0", ""), "windows-x64", false, "0.1.1").unwrap().unwrap();
        assert_eq!((r.kind, r.asset.as_str(), r.sha_asset.as_str()), (Kind::Zip, "pennib-v0.2.0-windows-x64.zip", "pennib-v0.2.0-windows-x64.zip.sha256"));
        assert_eq!(r.version, "0.2.0");
        assert_eq!(r.page, "https://github.com/datnv9/pennib/releases/tag/v0.2.0");
        assert!(r.notes.starts_with("What's new"));
        let r = parse_release(&reply("v0.2.0", ""), "linux-x64", false, "0.1.1").unwrap().unwrap();
        assert_eq!((r.kind, r.asset.as_str()), (Kind::Tar, "pennib-v0.2.0-linux-x64.tar.gz"));
        let r = parse_release(&reply("v0.2.0", ""), "macos-arm64", true, "0.1.1").unwrap().unwrap();
        assert_eq!((r.kind, r.asset.as_str(), r.sha_asset.as_str()), (Kind::MacApp, "pennib-v0.2.0-macos-arm64-app.zip", "pennib-v0.2.0-macos-arm64.sha256"));
        let r = parse_release(&reply("v0.2.0", ""), "macos-arm64", false, "0.1.1").unwrap().unwrap();
        assert_eq!((r.kind, r.asset.as_str()), (Kind::Tar, "pennib-v0.2.0-macos-arm64.tar.gz"));
    }

    #[test]
    fn skips_what_is_not_an_update() {
        assert_eq!(parse_release(&reply("v0.1.1", ""), "windows-x64", false, "0.1.1").unwrap(), None);
        assert_eq!(parse_release(&reply("v0.0.9", ""), "windows-x64", false, "0.1.1").unwrap(), None);
        assert_eq!(parse_release(&reply("v0.2.0", "\"draft\":true,"), "windows-x64", false, "0.1.1").unwrap(), None);
        assert_eq!(parse_release(&reply("v0.2.0", "\"prerelease\":true,"), "windows-x64", false, "0.1.1").unwrap(), None);
        assert_eq!(parse_release(&reply("nightly", ""), "windows-x64", false, "0.1.1").unwrap(), None);
        assert_eq!(parse_release(&reply("0.2.0", ""), "windows-x64", false, "0.1.1").unwrap(), None);
    }

    #[test]
    fn missing_package_or_bad_reply_is_an_error() {
        assert!(parse_release(&reply("v0.2.0", ""), "macos-x64", true, "0.1.1").is_err());
        assert!(parse_release("not json", "windows-x64", false, "0.1.1").is_err());
        assert!(parse_release("{}", "windows-x64", false, "0.1.1").is_err());
    }

    #[test]
    fn sha_lines_match_by_name() {
        let h = "a".repeat(64);
        let t = format!("{h}  pennib-v1-app.zip\n{}  *pennib-v1.tar.gz\n", "B".repeat(64));
        assert_eq!(sha_for(&t, "pennib-v1-app.zip"), Some(h));
        assert_eq!(sha_for(&t, "pennib-v1.tar.gz"), Some("b".repeat(64)));
        assert_eq!(sha_for(&t, "other"), None);
        assert_eq!(sha_for("short  pennib-v1-app.zip", "pennib-v1-app.zip"), None);
    }

    #[test]
    fn only_loopback_overrides_are_honoured() {
        assert!(loopback("http://127.0.0.1:8080/x"));
        assert!(loopback("http://localhost:1/x"));
        assert!(!loopback("http://example.com/x"));
        assert!(!loopback("https://127.0.0.1:8080/x"));
        assert!(!loopback("http://127.0.0.1.evil.com/x"));
    }

    #[test]
    fn replace_file_swaps_content_and_keeps_a_backup_on_windows() {
        let d = std::env::temp_dir().join(format!("pennib-upd-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        std::fs::create_dir_all(&d).unwrap();
        let (dest, new) = (d.join("pennib.exe"), d.join("new.exe"));
        std::fs::write(&dest, b"old").unwrap();
        std::fs::write(&new, b"new").unwrap();
        let bak = replace_file(&dest, &new).unwrap();
        assert_eq!(std::fs::read(&dest).unwrap(), b"new");
        if cfg!(windows) {
            assert_eq!(std::fs::read(bak.unwrap()).unwrap(), b"old");
        }
        // a missing destination is created
        let fresh = d.join("fresh.exe");
        assert!(replace_file(&fresh, &new).unwrap().is_none());
        assert_eq!(std::fs::read(&fresh).unwrap(), b"new");
        let _ = std::fs::remove_dir_all(&d);
    }
}
