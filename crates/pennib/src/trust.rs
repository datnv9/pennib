//! Remembered git trust: canonical repository roots the user chose "Always trust" for, one per line in
//! `<data dir>/trusted-repos.txt`. Only an explicit choice writes here; a path is matched exactly (a parent or
//! sibling folder is not trusted by it). Session-only trust ("Trust this time") never touches the file.
use std::path::{Path, PathBuf};

fn file() -> PathBuf { crate::sys::data_dir().join("trusted-repos.txt") }

/// Stable key for a repository root: canonical, forward slashes, no `\?\` prefix, lower case on Windows.
pub fn key(p: &Path) -> String {
    let c = std::fs::canonicalize(p).unwrap_or_else(|_| p.to_path_buf());
    let s = c.to_string_lossy().replace('\\', "/");
    let s = s.strip_prefix("//?/").unwrap_or(&s).trim_end_matches('/').to_string();
    if cfg!(windows) { s.to_lowercase() } else { s }
}

fn read() -> Vec<String> {
    std::fs::read_to_string(file()).map(|t| t.lines().map(str::trim).filter(|l| !l.is_empty()).map(str::to_string).collect()).unwrap_or_default()
}

fn write(lines: &[String]) -> std::io::Result<()> {
    let f = file();
    if let Some(d) = f.parent() { std::fs::create_dir_all(d)?; }
    let tmp = f.with_extension("txt.tmp");
    std::fs::write(&tmp, lines.join("\n") + "\n")?;
    std::fs::rename(&tmp, &f)
}

pub fn is_trusted(repo: &Path) -> bool { let k = key(repo); read().iter().any(|l| *l == k) }

pub fn add(repo: &Path) -> std::io::Result<()> {
    let k = key(repo);
    let mut v = read();
    if v.contains(&k) { return Ok(()); }
    v.push(k);
    write(&v)
}

pub fn remove(repo: &Path) -> std::io::Result<()> {
    let k = key(repo);
    let v: Vec<String> = read().into_iter().filter(|l| *l != k).collect();
    if v.is_empty() { match std::fs::remove_file(file()) { Err(e) if e.kind() != std::io::ErrorKind::NotFound => Err(e), _ => Ok(()) } } else { write(&v) }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn key_is_slash_normalised_and_trimmed() {
        let k = key(Path::new("C:\\Some\\Repo\\"));
        assert!(!k.contains('\\') && !k.ends_with('/'), "{k}");
        if cfg!(windows) { assert_eq!(k, k.to_lowercase()); }
    }
}
