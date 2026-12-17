//! Windows only: put the Merlit icon and a manifest into `merlit.exe`.
//!
//! The icon (resource 1) is the one of the file in Explorer and of the window of `merlit app`.
//! The manifest sets `consoleAllocationPolicy` to `detached`: the console program that an icon
//! starts gets no console window (Windows 11 24H2 and later; a program started from a terminal
//! still shares the terminal's console, so `merlit --help` prints as before). `merlit app` closes
//! the console of its own on older Windows (`merlit_cli::setup::leave_own_console`).

#[cfg(windows)]
const MANIFEST: &str = r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?>
<assembly xmlns="urn:schemas-microsoft-com:asm.v1" manifestVersion="1.0">
  <application xmlns="urn:schemas-microsoft-com:asm.v3">
    <windowsSettings>
      <consoleAllocationPolicy xmlns="http://schemas.microsoft.com/SMI/2024/WindowsSettings">detached</consoleAllocationPolicy>
    </windowsSettings>
  </application>
</assembly>
"#;

fn main() {
    #[cfg(windows)]
    resources();
}

#[cfg(windows)]
fn resources() {
    use std::path::PathBuf;

    if std::env::var("CARGO_CFG_TARGET_OS").as_deref() != Ok("windows") {
        return;
    }
    let out = PathBuf::from(std::env::var_os("OUT_DIR").expect("OUT_DIR"));
    let icon = PathBuf::from(std::env::var_os("CARGO_MANIFEST_DIR").expect("CARGO_MANIFEST_DIR"))
        .join("../app/assets/merlit.ico");
    println!("cargo:rerun-if-changed={}", icon.display());
    println!("cargo:rerun-if-changed=build.rs");
    let manifest = out.join("merlit.manifest");
    std::fs::write(&manifest, MANIFEST).expect("write the manifest");
    // 24 is RT_MANIFEST; the resource compiler reads forward slashes in a path
    let slashed = |p: &PathBuf| p.display().to_string().replace('\\', "/");
    let rc = out.join("merlit.rc");
    std::fs::write(&rc, format!("1 ICON \"{}\"\n1 24 \"{}\"\n", slashed(&icon), slashed(&manifest)))
        .expect("write the resource script");
    embed_resource::compile(&rc, embed_resource::NONE).manifest_required().expect("compile the resources");
}
