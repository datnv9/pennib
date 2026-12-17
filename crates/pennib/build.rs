use std::env;
#[cfg(windows)]
use std::{path::PathBuf, process::Command};

fn main() {
    // The target OS (not cfg!, which describes the build host) decides: only Windows targets get a resource and the shell dll.
    if env::var("CARGO_CFG_TARGET_OS").as_deref() == Ok("windows") {
        windows_only();
    }
}

#[cfg(windows)]
fn windows_only() {
    println!("cargo:rerun-if-changed=pennib.rc");
    println!("cargo:rerun-if-changed=../../assets/icon/app.ico");
    let v = env::var("CARGO_PKG_VERSION").unwrap();
    let n: Vec<&str> = v.split(|c: char| !c.is_ascii_digit()).filter(|s| !s.is_empty()).collect();
    let num = format!("PN_VER_NUM={},{},{},0", n.first().unwrap_or(&"0"), n.get(1).unwrap_or(&"0"), n.get(2).unwrap_or(&"0"));
    let txt = format!("PN_VER_STR=\"{v}\"");
    println!("cargo:rerun-if-env-changed=CARGO_PKG_VERSION");
    embed_resource::compile("pennib.rc", [num.as_str(), txt.as_str()]).manifest_required().unwrap();
    build_shell_dll();
}

#[cfg(not(windows))]
fn windows_only() {}

#[cfg(windows)]
/// Build crates/pennib-shell (release, tiny) into OUT_DIR so pennib.exe can embed the bytes (include_bytes!) and extract them
/// only when the Windows 11 menu is installed. Nested cargo with its own target dir (no lock clash).
fn build_shell_dll() {
    for p in ["../pennib-shell/src", "../pennib-shell/Cargo.toml", "../../Cargo.toml", "../../Cargo.lock", "src/branding.rs"] { println!("cargo:rerun-if-changed={p}"); }
    let out = PathBuf::from(env::var_os("OUT_DIR").unwrap());
    let tdir = out.join("shell-target");
    let st = Command::new(env::var_os("CARGO").unwrap_or_else(|| "cargo".into()))
        .args(["build", "--release", "--locked", "--offline", "--manifest-path", "../pennib-shell/Cargo.toml", "--target-dir"]).arg(&tdir)
        .env_remove("CARGO_TARGET_DIR").env_remove("RUSTC_WORKSPACE_WRAPPER")
        .env("CARGO_PROFILE_RELEASE_OPT_LEVEL", "z").env("CARGO_PROFILE_RELEASE_LTO", "true")
        .status().expect("run cargo for pennib-shell");
    assert!(st.success(), "building pennib-shell failed");
    std::fs::copy(tdir.join("release").join("pennib_shell.dll"), out.join("pennib_shell.dll")).expect("copy pennib_shell.dll");
    std::fs::copy(tdir.join("release").join("pennib_menu.exe"), out.join("pennib_menu.exe")).expect("copy pennib_menu.exe");
}
