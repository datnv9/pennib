//! Which git.exe Pennib runs, and getting one when the machine has none.
//!
//! Lookup order: `git.exe` on PATH (absolute folders only, never the current folder or the exe folder), the usual
//! Git for Windows install folders, then a private MinGit that Pennib downloaded itself: `pennib-git\` next to the exe
//! (or `%LOCALAPPDATA%\Pennib\git` when the exe folder is not writable).
//! `download_mingit` fetches the pinned official MinGit zip with the system curl.exe, checks its SHA-256 and unpacks it
//! with the system tar.exe; `install_winget` is the fallback (system-wide Git for Windows, asks for admin).
use std::path::{Path, PathBuf};
use std::sync::Mutex;

/// Folder next to the exe that holds a downloaded MinGit.
pub const DIR_NAME: &str = "pennib-git";
/// Pinned MinGit release (git-for-windows/git v2.56.1.windows.2).
pub const MINGIT_VERSION: &str = "2.56.1.2";
#[cfg(any(windows, test))]
const MINGIT_TAG: &str = "v2.56.1.windows.2";
/// (arch, asset name, sha256, size in bytes)
const MINGIT: [(&str, &str, &str, u64); 2] = [
    ("x86_64", "MinGit-2.56.1.2-64-bit.zip", "e9a9cad9be796c049d2bf709aadb728d85615011675b8e0c67548bda66f30d28", 52_686_313),
    ("aarch64", "MinGit-2.56.1.2-arm64.zip", "84ae1d8b39131a6ad363004a3681cc9fa7490ce8eb82bc4f956fa047a2701caf", 50_605_000),
];
/// Marker written in the data folder after a winget install, so `uninstall` can say how to remove it.
pub const WINGET_MARKER: &str = "git-installed-with-winget.txt";

static CACHE: Mutex<Option<Option<PathBuf>>> = Mutex::new(None);

fn exe_dir() -> PathBuf {
    std::env::current_exe().ok().and_then(|p| p.parent().map(Path::to_path_buf)).unwrap_or_default()
}

fn same_dir(a: &Path, b: &Path) -> bool {
    let n = |p: &Path| std::fs::canonicalize(p).unwrap_or_else(|_| p.to_path_buf()).to_string_lossy().trim_end_matches(['\\', '/']).to_lowercase();
    n(a) == n(b)
}

fn exe_name() -> &'static str {
    if cfg!(windows) {
        "git.exe"
    } else {
        "git"
    }
}

fn on_path() -> Option<PathBuf> {
    let cwd = std::env::current_dir().ok();
    let me = exe_dir();
    std::env::split_paths(&std::env::var_os("PATH")?)
        .filter(|d| d.is_absolute())
        .filter(|d| cwd.as_deref().map(|c| !same_dir(d, c)).unwrap_or(true) && !(cfg!(windows) && same_dir(d, &me)))
        .map(|d| d.join(exe_name()))
        .find(|p| p.is_file())
}

fn local_app_data() -> Option<PathBuf> {
    std::env::var_os("LOCALAPPDATA").filter(|v| !v.is_empty()).map(PathBuf::from)
}

/// Folders where Pennib itself may have put a MinGit (both are removed by `pennib uninstall`).
pub fn private_dirs() -> Vec<PathBuf> {
    let mut v = vec![exe_dir().join(DIR_NAME)];
    if let Some(l) = local_app_data() {
        v.push(l.join("Pennib").join("git"));
    }
    v
}

/// git.exe of a private MinGit folder.
fn private_exe(dir: &Path) -> PathBuf {
    dir.join("cmd").join("git.exe")
}

/// Git for Windows installed the usual way (machine or per-user, e.g. by winget), even when this process has an
/// old PATH.
fn installed() -> Vec<PathBuf> {
    let mut v = vec![];
    for var in ["ProgramFiles", "ProgramW6432"] {
        if let Some(p) = std::env::var_os(var).filter(|v| !v.is_empty()) {
            v.push(PathBuf::from(p).join(r"Git\cmd\git.exe"));
        }
    }
    if let Some(l) = local_app_data() {
        v.push(l.join(r"Programs\Git\cmd\git.exe"));
    }
    v
}

fn lookup() -> Option<PathBuf> {
    if let Some(p) = on_path() {
        return Some(p);
    }
    if !cfg!(windows) {
        return None;
    }
    installed().into_iter().chain(private_dirs().iter().map(|d| private_exe(d))).find(|p| p.is_file())
}

/// The git to run, or None when there is none on this machine (cached; `refresh` after installing).
pub fn find() -> Option<PathBuf> {
    let mut g = CACHE.lock().unwrap_or_else(|e| e.into_inner());
    if g.is_none() {
        *g = Some(lookup());
    }
    g.clone().flatten()
}

/// Program to spawn: the found git, else plain "git" (spawning then fails with "not found").
pub fn path() -> PathBuf {
    find().unwrap_or_else(|| PathBuf::from(exe_name()))
}

pub fn refresh() {
    *CACHE.lock().unwrap_or_else(|e| e.into_inner()) = None;
}

/// A place inside a WSL distro, as Windows sees it (`\\wsl$\Ubuntu\home\me\repo`, `\\wsl.localhost\...`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Wsl {
    pub distro: String,
    /// The same place as Linux spells it (`/home/me/repo`).
    pub path: String,
}

/// Parses `\\wsl$\<distro>\<path>` / `\\wsl.localhost\...` (also the `\\?\UNC\` form `canonicalize` gives).
pub fn parse_wsl(p: &str) -> Option<Wsl> {
    let s = p.replace('/', "\\");
    let rest = s.strip_prefix(r"\\?\UNC\").or_else(|| s.strip_prefix(r"\\"))?;
    let mut it = rest.split('\\');
    let host = it.next()?;
    if !(host.eq_ignore_ascii_case("wsl$") || host.eq_ignore_ascii_case("wsl.localhost")) {
        return None;
    }
    let distro = it.next().filter(|d| !d.is_empty() && !d.starts_with('-'))?;
    Some(Wsl { distro: distro.into(), path: format!("/{}", it.filter(|x| !x.is_empty()).collect::<Vec<_>>().join("/")) })
}

/// `a` as git inside WSL should see it: a path of the same distro (names compare ignoring case, as WSL does) becomes
/// its Linux path, anything else is kept.
pub fn arg_for(wsl: &Option<Wsl>, a: &str) -> String {
    match (wsl, parse_wsl(a)) {
        (Some(w), Some(p)) if p.distro.eq_ignore_ascii_case(&w.distro) => p.path,
        _ => a.into(),
    }
}

/// The argument list for git inside WSL (`wsl` is `None`: unchanged). Only what is really a path is translated:
/// not the value of `-m` (a commit message), and not pathspecs after `--` (names from the repo, which on ext4 may
/// even contain backslashes) except for `diff --no-index`, whose operands are files on disk. A `NUL` value after
/// `-c` (`core.hooksPath=NUL`, the Windows null file) becomes `/dev/null`: Linux git would read `NUL` as a folder
/// inside the work tree, i.e. a hooks folder the repo controls.
pub fn args_for<'a>(wsl: &'a Option<Wsl>, args: &'a [&'a str]) -> impl Iterator<Item = String> + 'a {
    let no_index = args.contains(&"--no-index");
    let (mut text, mut after, mut conf) = (false, false, false);
    args.iter().map(move |&a| {
        let r = if wsl.is_none() || text {
            a.to_string()
        } else if conf && a.ends_with("=NUL") {
            format!("{}/dev/null", &a[..a.len() - 3])
        } else if after && !no_index {
            a.to_string()
        } else {
            arg_for(wsl, a)
        };
        text = a == "-m";
        conf = a == "-c";
        after |= a == "--";
        r
    })
}

/// A path git printed (`rev-parse --show-toplevel`) for work in `dir`, as Windows spells it: inside WSL git answers
/// `/home/me/repo`, which becomes `\\wsl.localhost\<distro>\home\me\repo` (the host spelled like `dir`'s).
pub fn from_git(dir: &Path, out: &str) -> String {
    let bs = '\\';
    let d = dir.to_string_lossy().replace('/', &bs.to_string());
    match (parse_wsl(&d), out.starts_with('/') && !out.starts_with("//")) {
        (Some(w), true) if cfg!(windows) => {
            let rest = d.strip_prefix(r"\\?\UNC\").or_else(|| d.strip_prefix(r"\\")).unwrap_or(&d);
            let host = rest.split(bs).next().unwrap_or("wsl.localhost");
            format!("{bs}{bs}{host}{bs}{}{}", w.distro, out.replace('/', &bs.to_string()))
        }
        _ => out.into(),
    }
}

/// Distros probed for their own git: (distro, has git, when). A success is kept for the session; a failure or timeout
/// only for a minute, so a distro that was still starting is tried again.
static WSL_GIT: Mutex<Vec<(String, bool, std::time::Instant)>> = Mutex::new(Vec::new());

fn wsl_exe() -> PathBuf {
    PathBuf::from(std::env::var_os("SystemRoot").unwrap_or(r"C:\Windows".into())).join(r"System32\wsl.exe")
}

fn wsl_cached(distro: &str) -> Option<bool> {
    let g = WSL_GIT.lock().unwrap_or_else(|e| e.into_inner());
    g.iter().find(|(d, ..)| d == distro).filter(|(_, ok, at)| *ok || at.elapsed() < std::time::Duration::from_secs(60)).map(|(_, ok, _)| *ok)
}

/// One probe at a time: concurrent requests wait for it and then read its answer instead of each starting the distro.
static PROBE: Mutex<()> = Mutex::new(());

fn wsl_has_git(distro: &str) -> bool {
    if let Some(ok) = wsl_cached(distro) {
        return ok;
    }
    let _one = PROBE.lock().unwrap_or_else(|e| e.into_inner());
    if let Some(ok) = wsl_cached(distro) {
        return ok;
    }
    // Deadline-bound and outside the cache lock (the first call starts the distro). `command -v` must name a git of the
    // distro itself: the distro PATH ends with the Windows PATH (`/mnt/c/...`), where a Windows shim `git` may sit.
    let mut c = std::process::Command::new(wsl_exe());
    c.args(["-d", distro, "--exec", "sh", "-c", "command -v git"]).stdin(std::process::Stdio::null()).stdout(std::process::Stdio::piped()).stderr(std::process::Stdio::null());
    crate::sys::no_window(&mut c);
    let ok = match c.spawn() {
        Ok(mut ch) => {
            let out = ch.stdout.take();
            let reader = std::thread::spawn(move || {
                use std::io::Read;
                let mut b = String::new();
                if let Some(mut o) = out {
                    let _ = o.by_ref().take(4096).read_to_string(&mut b);
                }
                b
            });
            let end = std::time::Instant::now() + std::time::Duration::from_secs(30);
            let done = loop {
                match ch.try_wait() {
                    Ok(Some(s)) => break s.success(),
                    Ok(None) if std::time::Instant::now() < end => std::thread::sleep(std::time::Duration::from_millis(50)),
                    _ => {
                        let _ = ch.kill();
                        let _ = ch.wait();
                        break false;
                    }
                }
            };
            let said = reader.join().unwrap_or_default();
            let p = said.trim();
            done && p.starts_with('/') && !p.starts_with("/mnt/")
        }
        Err(_) => false,
    };
    let mut g = WSL_GIT.lock().unwrap_or_else(|e| e.into_inner());
    g.retain(|(d, ..)| d != distro);
    g.push((distro.into(), ok, std::time::Instant::now()));
    ok
}

/// The command that runs git for work in `dir`, with `env` set.
///
/// In a WSL distro it is the distro's own git (`wsl.exe -d <distro> --cd <path> --exec env .. git`), like VS Code's WSL mode:
/// Windows git sees `\\wsl$` files without Linux mode bits and reports every executable as changed. The caller then adds no
/// `-C`/`current_dir` and passes paths through [`arg_for`]. A distro without git gets Windows git with `core.fileMode=false`.
/// Anywhere else it is the usual git and the caller sets the working folder.
pub fn command(dir: &Path, env: &[(&str, &str)]) -> (std::process::Command, Option<Wsl>) {
    let w = parse_wsl(&dir.to_string_lossy()).filter(|_| cfg!(windows));
    let inside = w.as_ref().is_some_and(|w| wsl_has_git(&w.distro));
    let mut c;
    if let (true, Some(w)) = (inside, &w) {
        c = std::process::Command::new(wsl_exe());
        c.args(["-d", &w.distro, "--cd", &w.path, "--exec", "env"]).args(env.iter().map(|(k, v)| format!("{k}={v}"))).arg("git");
    } else {
        c = std::process::Command::new(path());
        c.envs(env.iter().copied());
        if w.is_some() {
            c.args(["-c", "core.fileMode=false"]);
        }
    }
    (c, w.filter(|_| inside))
}

/// Is this git one that Pennib downloaded?
pub fn is_private(p: &Path) -> bool {
    private_dirs().iter().any(|d| p.starts_with(d))
}

/// One line for status output / dialogs.
pub fn describe() -> String {
    match find() {
        Some(p) if is_private(&p) => format!("{} (portable MinGit downloaded by Pennib)", p.display()),
        Some(p) => p.display().to_string(),
        None => "not found".into(),
    }
}

/// Hint printed wherever git is missing.
#[cfg(windows)]
pub const MISSING_HINT: &str = "git is not installed: run `pennib setup git` (downloads portable Git next to pennib.exe, about 50 MB)";
#[cfg(target_os = "macos")]
pub const MISSING_HINT: &str = "git is not installed: run `xcode-select --install` or `brew install git`, then try again";
#[cfg(all(unix, not(target_os = "macos")))]
pub const MISSING_HINT: &str = "git is not installed: install it with your package manager (`sudo apt install git`, `sudo dnf install git`, `sudo pacman -S git`), then try again";

fn asset() -> Option<(&'static str, &'static str, u64)> {
    MINGIT.iter().find(|a| a.0 == std::env::consts::ARCH).map(|a| (a.1, a.2, a.3))
}

/// About how many MB the download is (for prompts).
pub fn download_mb() -> u64 {
    asset().map(|a| a.2 / 1_000_000).unwrap_or(50)
}

/// Where a download goes: next to the exe when that folder is writable, else %LOCALAPPDATA%\Pennib\git.
pub fn install_target() -> Result<PathBuf, String> {
    let next = exe_dir().join(DIR_NAME);
    let probe = exe_dir().join(format!("{DIR_NAME}.probe-{}", std::process::id()));
    if std::fs::write(&probe, b"").is_ok() {
        let _ = std::fs::remove_file(&probe);
        return Ok(next);
    }
    local_app_data().map(|l| l.join("Pennib").join("git")).ok_or_else(|| "the program folder is not writable and %LOCALAPPDATA% is not set".to_string())
}

#[cfg(windows)]
fn sys32(name: &str) -> PathBuf {
    PathBuf::from(std::env::var_os("SystemRoot").or_else(|| std::env::var_os("windir")).unwrap_or_else(|| r"C:\Windows".into())).join("System32").join(name)
}

#[cfg(windows)]
fn run_quiet(cmd: &mut std::process::Command) -> Result<std::process::Output, String> {
    use std::os::windows::process::CommandExt;
    cmd.creation_flags(0x0800_0000).stdin(std::process::Stdio::null());
    cmd.output().map_err(|e| e.to_string())
}

pub fn sha256_file(p: &Path) -> Result<String, String> {
    use sha2::Digest;
    use std::io::Read;
    let mut f = std::fs::File::open(p).map_err(|e| e.to_string())?;
    let mut h = sha2::Sha256::new();
    let mut buf = vec![0u8; 1 << 16];
    loop {
        let n = f.read(&mut buf).map_err(|e| e.to_string())?;
        if n == 0 {
            break;
        }
        h.update(&buf[..n]);
    }
    Ok(h.finalize().iter().map(|b| format!("{b:02x}")).collect())
}

/// `git --version` of a candidate, or the reason it does not run.
pub fn version_of(git: &Path) -> Result<String, String> {
    let mut c = std::process::Command::new(git);
    c.arg("--version").stdin(std::process::Stdio::null());
    crate::sys::no_window(&mut c);
    let o = c.output().map_err(|e| e.to_string())?;
    if !o.status.success() {
        return Err(format!("exit {:?}", o.status.code()));
    }
    Ok(String::from_utf8_lossy(&o.stdout).trim().to_string())
}

/// Download the pinned MinGit, check its SHA-256, unpack it to `install_target()`. Returns git.exe.
#[cfg(windows)]
pub fn download_mingit(say: &dyn Fn(&str)) -> Result<PathBuf, String> {
    let (name, sha, size) = asset().ok_or_else(|| format!("no portable Git build for this CPU ({})", std::env::consts::ARCH))?;
    let target = install_target()?;
    let parent = target.parent().ok_or("bad install folder")?.to_path_buf();
    std::fs::create_dir_all(&parent).map_err(|e| format!("cannot create {}: {e}", parent.display()))?;
    let leaf = target.file_name().map(|s| s.to_string_lossy().into_owned()).unwrap_or_else(|| DIR_NAME.into());
    let zip = parent.join(format!("{leaf}.download.zip"));
    let part = parent.join(format!("{leaf}.part"));
    let cleanup = || {
        let _ = std::fs::remove_file(&zip);
        let _ = std::fs::remove_dir_all(&part);
    };
    cleanup();
    let url = format!("https://github.com/git-for-windows/git/releases/download/{MINGIT_TAG}/{name}");
    say(&format!("Downloading MinGit {MINGIT_VERSION} ({} MB) from github.com ...", size / 1_000_000));
    let curl = sys32("curl.exe");
    let o = run_quiet(std::process::Command::new(&curl).args(["-fsSL", "--proto", "=https", "--tlsv1.2", "--retry", "3", "--connect-timeout", "20", "-o"]).arg(&zip).arg(&url))
        .map_err(|e| format!("cannot run {}: {e}", curl.display()))?;
    if !o.status.success() {
        cleanup();
        let e = String::from_utf8_lossy(&o.stderr).trim().to_string();
        return Err(format!("download failed: {}", if e.is_empty() { format!("curl exit {:?}", o.status.code()) } else { e }));
    }
    say("Checking the SHA-256 ...");
    let got = sha256_file(&zip)?;
    if got != sha {
        cleanup();
        return Err(format!("the download does not match the expected SHA-256 (got {got}); nothing was installed"));
    }
    say(&format!("Unpacking to {} ...", target.display()));
    std::fs::create_dir_all(&part).map_err(|e| format!("cannot create {}: {e}", part.display()))?;
    let o = run_quiet(std::process::Command::new(sys32("tar.exe")).arg("-xf").arg(&zip).arg("-C").arg(&part)).map_err(|e| format!("cannot run tar.exe: {e}"))?;
    if !o.status.success() {
        cleanup();
        return Err(format!("unpacking failed: {}", String::from_utf8_lossy(&o.stderr).trim()));
    }
    let ver = version_of(&private_exe(&part)).map_err(|e| {
        cleanup();
        format!("the unpacked git does not run: {e}")
    })?;
    if target.exists() {
        std::fs::remove_dir_all(&target).map_err(|e| {
            cleanup();
            format!("cannot replace {}: {e}", target.display())
        })?;
    }
    std::fs::rename(&part, &target).map_err(|e| {
        cleanup();
        format!("cannot move the unpacked git into place: {e}")
    })?;
    let _ = std::fs::remove_file(&zip);
    refresh();
    say(&format!("Installed {ver} at {}", target.display()));
    Ok(private_exe(&target))
}

#[cfg(not(windows))]
pub fn download_mingit(_say: &dyn Fn(&str)) -> Result<PathBuf, String> {
    Err(format!("{} (portable Git is downloaded on Windows only)", MISSING_HINT.trim_start_matches("git is not installed: ")))
}

/// Fallback: Git for Windows through winget (system-wide; Windows asks for admin). Returns git.exe.
#[cfg(windows)]
pub fn install_winget(data_dir: &Path, say: &dyn Fn(&str)) -> Result<PathBuf, String> {
    let winget = local_app_data().map(|l| l.join(r"Microsoft\WindowsApps\winget.exe")).filter(|p| p.is_file()).unwrap_or_else(|| PathBuf::from("winget.exe"));
    say("Installing Git for Windows with winget (Windows may ask for admin rights) ...");
    let mut c = std::process::Command::new(&winget);
    c.args(["install", "--id", "Git.Git", "-e", "--source", "winget", "--silent", "--accept-package-agreements", "--accept-source-agreements", "--disable-interactivity"]);
    c.stdin(std::process::Stdio::null());
    let o = c.output().map_err(|e| format!("winget is not available ({e}); install Git from https://git-scm.com/download/win"))?;
    refresh();
    match lookup() {
        Some(g) if !is_private(&g) => {
            let _ = std::fs::create_dir_all(data_dir);
            let _ = std::fs::write(data_dir.join(WINGET_MARKER), "Git for Windows was installed by `pennib setup git --winget`.\nRemove it with: winget uninstall --id Git.Git -e\n");
            say(&format!("Installed: {}", g.display()));
            Ok(g)
        }
        _ => Err(format!("winget did not install git (exit {:?}): {}", o.status.code(), String::from_utf8_lossy(&o.stdout).lines().rev().find(|l| !l.trim().is_empty()).unwrap_or("").trim())),
    }
}

#[cfg(not(windows))]
pub fn install_winget(_data_dir: &Path, _say: &dyn Fn(&str)) -> Result<PathBuf, String> {
    Err("winget is Windows only".into())
}

/// Download MinGit; when that fails, fall back to winget. `winget_first` skips the download.
pub fn install(data_dir: &Path, winget_first: bool, say: &dyn Fn(&str)) -> Result<PathBuf, String> {
    if !winget_first {
        match download_mingit(say) {
            Ok(p) => return Ok(p),
            Err(e) => say(&format!("Portable Git failed: {e}\nFalling back to winget ...")),
        }
    }
    install_winget(data_dir, say)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn wsl_paths_are_recognised() {
        let w = |d: &str, p: &str| Some(Wsl { distro: d.into(), path: p.into() });
        assert_eq!(parse_wsl(r"\\wsl$\Ubuntu\home\me\repo"), w("Ubuntu", "/home/me/repo"));
        assert_eq!(parse_wsl(r"\\wsl.localhost\Ubuntu-22.04\srv\a b"), w("Ubuntu-22.04", "/srv/a b"));
        assert_eq!(parse_wsl(r"\\?\UNC\wsl$\Ubuntu\x"), w("Ubuntu", "/x"));
        assert_eq!(parse_wsl("//WSL$/Ubuntu/"), w("Ubuntu", "/"));
        assert_eq!(parse_wsl(r"\\server\share\x"), None);
        assert_eq!(parse_wsl(r"C:\Users\me"), None);
        assert_eq!(parse_wsl(r"\\wsl$\-bad\x"), None);
        let s = Some(Wsl { distro: "Ubuntu".into(), path: "/r".into() });
        assert_eq!(arg_for(&s, r"\\wsl$\Ubuntu\r\f.txt"), "/r/f.txt");
        assert_eq!(arg_for(&s, r"\\wsl$\Other\r"), r"\\wsl$\Other\r");
        assert_eq!(arg_for(&s, "src/a.rs"), "src/a.rs");
    }

    #[test]
    fn wsl_args_are_made_safe_and_mapped_back() {
        let s = Some(Wsl { distro: "Ubuntu".into(), path: "/r".into() });
        // the Windows null file would be a folder of the work tree (hooks the repo controls) for Linux git
        let hp = ["-c", "core.hooksPath=NUL", "commit", "--", "x=NUL"];
        assert_eq!(args_for(&s, &hp).collect::<Vec<_>>(), ["-c", "core.hooksPath=/dev/null", "commit", "--", "x=NUL"]);
        assert_eq!(args_for(&None, &hp).collect::<Vec<_>>(), hp);
        assert_eq!(arg_for(&s, r"\\wsl$\UBUNTU\r\f.txt"), "/r/f.txt"); // distro names ignore case
        let a = ["commit", "-m", r"\\wsl$\Ubuntu\r\f", r"\\wsl$\Ubuntu\r\g"];
        assert_eq!(args_for(&s, &a).collect::<Vec<_>>(), ["commit", "-m", r"\\wsl$\Ubuntu\r\f", "/r/g"]); // the message stays text
        // pathspecs after `--` are repo file names (ext4 allows backslashes), only `diff --no-index` takes disk paths
        let c = ["checkout", "--", r"\\wsl$\Ubuntu\r\f"];
        assert_eq!(args_for(&s, &c).collect::<Vec<_>>(), c);
        let d = ["diff", "--no-index", "--", "/dev/null", r"\\wsl$\Ubuntu\r\f"];
        assert_eq!(args_for(&s, &d).collect::<Vec<_>>(), ["diff", "--no-index", "--", "/dev/null", "/r/f"]);
        if cfg!(windows) {
            let d = Path::new(r"\\wsl.localhost\Ubuntu\home\me\repo\sub");
            assert_eq!(from_git(d, "/home/me/repo"), r"\\wsl.localhost\Ubuntu\home\me\repo");
            let d = Path::new(r"\\wsl$\Ubuntu\home\me\repo");
            assert_eq!(from_git(d, "/home/me/repo"), r"\\wsl$\Ubuntu\home\me\repo");
            assert_eq!(from_git(d, "//wsl.localhost/Ubuntu/x"), "//wsl.localhost/Ubuntu/x"); // Windows git's own spelling
        }
        assert_eq!(from_git(Path::new("C:/x"), "/y"), "/y");
    }

    #[test]
    fn pinned_assets_are_well_formed() {
        for (_, name, sha, size) in MINGIT {
            assert!(name.starts_with(&format!("MinGit-{MINGIT_VERSION}-")) && name.ends_with(".zip"), "{name}");
            assert!(sha.len() == 64 && sha.chars().all(|c| c.is_ascii_hexdigit() && !c.is_ascii_uppercase()), "{sha}");
            assert!(size > 10_000_000);
        }
        assert!(MINGIT_TAG.starts_with(&format!("v{}", &MINGIT_VERSION[..MINGIT_VERSION.rfind('.').unwrap()])));
    }

    #[test]
    fn sha256_matches_a_known_vector() {
        let p = std::env::temp_dir().join(format!("pennib-sha-{}", std::process::id()));
        std::fs::write(&p, b"abc").unwrap();
        assert_eq!(sha256_file(&p).unwrap(), "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad");
        let _ = std::fs::remove_file(&p);
    }

    #[test]
    fn private_dirs_hold_the_exe_folder_copy_first() {
        let d = private_dirs();
        assert!(d[0].ends_with(DIR_NAME));
        assert!(is_private(&private_exe(&d[0])));
        assert!(!is_private(Path::new(r"C:\Program Files\Git\cmd\git.exe")));
    }
}
