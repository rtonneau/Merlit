//! The icon of the app, made by `merlit setup` for the copy that runs it: a `Merlit.lnk` in the user's
//! Start menu on Windows, `Merlit.app` in `~/Applications` on macOS. Both start `merlit app`. Nothing
//! needs rights beyond the user's own, and a second run replaces the first: one icon, pointing at the
//! copy that ran last. Spec `installation` (Merlit has an app icon).
//!
//! The folder that holds the icon is `MERLIT_ICON_DIR` when set (tests, `.cargo/config.toml`), so that
//! no test writes the real Start menu or `~/Applications`.

use std::path::{Path, PathBuf};

/// The folder of the icon, instead of the Start menu or `~/Applications`.
pub const ICON_DIR_ENV: &str = "MERLIT_ICON_DIR";

/// What the icon is called, without its extension.
const NAME: &str = "Merlit";

/// Make the icon of the running copy. Returns where it is, or None when nothing is to be made: the
/// copy is the MSI's (the MSI has its own entry), or the system has no app window (Linux).
pub fn create() -> Result<Option<PathBuf>, String> {
    let exe = std::env::current_exe().map_err(|e| format!("cannot find this copy of merlit: {e}"))?;
    let Some(dir) = icon_dir() else { return Ok(None) };
    #[cfg(windows)]
    if std::env::var_os(ICON_DIR_ENV).is_none() && msi_folder().is_some_and(|folder| is_msi_copy(&exe, &folder)) {
        return Ok(None);
    }
    std::fs::create_dir_all(&dir).map_err(|e| format!("cannot make {}: {e}", dir.display()))?;
    make(&dir, &exe).map(Some)
}

fn icon_dir() -> Option<PathBuf> {
    if let Some(dir) = std::env::var_os(ICON_DIR_ENV).filter(|v| !v.is_empty()) {
        return Some(dir.into());
    }
    #[cfg(windows)]
    return std::env::var_os("APPDATA").map(|a| PathBuf::from(a).join(r"Microsoft\Windows\Start Menu\Programs"));
    #[cfg(target_os = "macos")]
    return std::env::var_os("HOME").map(|h| PathBuf::from(h).join("Applications"));
    #[cfg(not(any(windows, target_os = "macos")))]
    None
}

/// The folder the MSI installed in, which it keeps in the registry while it is installed
/// (`InstallDir`, crates/merlit/wix/main.wxs); None when it is not.
#[cfg(windows)]
fn msi_folder() -> Option<PathBuf> {
    use std::os::windows::ffi::OsStringExt;
    use windows::core::w;
    use windows::Win32::System::Registry::{RegGetValueW, HKEY_LOCAL_MACHINE, RRF_RT_REG_SZ, RRF_SUBKEY_WOW6464KEY};

    let mut text = vec![0u16; 32 * 1024]; // the longest path of Windows
    let mut bytes = (text.len() * 2) as u32;
    // SAFETY: `bytes` is the size of `text`, and both outlive the call.
    let read = unsafe {
        RegGetValueW(
            HKEY_LOCAL_MACHINE,
            w!(r"SOFTWARE\Merlit"),
            w!("InstallDir"),
            RRF_RT_REG_SZ | RRF_SUBKEY_WOW6464KEY,
            None,
            Some(text.as_mut_ptr().cast()),
            Some(&mut bytes),
        )
    };
    read.ok().ok()?;
    let end = text.iter().position(|&c| c == 0)?;
    Some(std::ffi::OsString::from_wide(&text[..end]).into())
}

/// Is `exe` the copy the MSI put in `folder`? That one has the Start menu entry of the MSI.
#[cfg(windows)]
fn is_msi_copy(exe: &Path, folder: &Path) -> bool {
    // Windows paths do not differ by case
    let lower = |p: &Path| PathBuf::from(p.to_string_lossy().to_lowercase());
    lower(exe) == lower(&folder.join(r"bin\merlit.exe"))
}

#[cfg(windows)]
fn make(dir: &Path, exe: &Path) -> Result<PathBuf, String> {
    use windows::core::{w, Interface, HSTRING};
    use windows::Win32::System::Com::{
        CoCreateInstance, CoInitializeEx, CoUninitialize, IPersistFile, CLSCTX_INPROC_SERVER, COINIT_APARTMENTTHREADED,
    };
    use windows::Win32::UI::Shell::{IShellLinkW, ShellLink};

    let link_path = dir.join(format!("{NAME}.lnk"));
    // SAFETY: plain COM calls on this thread; every pointer is an HSTRING or a literal that outlives its call.
    let result = unsafe {
        let init = CoInitializeEx(None, COINIT_APARTMENTTHREADED);
        let result = (|| -> windows::core::Result<()> {
            let link: IShellLinkW = CoCreateInstance(&ShellLink, None, CLSCTX_INPROC_SERVER)?;
            link.SetPath(&HSTRING::from(exe.as_os_str()))?;
            link.SetArguments(w!("app"))?;
            // the icon of merlit.exe (crates/merlit/build.rs)
            link.SetIconLocation(&HSTRING::from(exe.as_os_str()), 0)?;
            link.SetDescription(w!("Merlit"))?;
            // overwrites the file of an earlier setup
            link.cast::<IPersistFile>()?.Save(&HSTRING::from(link_path.as_os_str()), true)
        })();
        if init.is_ok() {
            CoUninitialize();
        }
        result
    };
    result.map(|()| link_path.clone()).map_err(|e| format!("cannot write {}: {e}", link_path.display()))
}

#[cfg(not(windows))]
fn make(dir: &Path, exe: &Path) -> Result<PathBuf, String> {
    let app = dir.join(format!("{NAME}.app"));
    // a bundle of an earlier setup, which may point at another copy
    if app.exists() {
        std::fs::remove_dir_all(&app).map_err(|e| format!("cannot replace {}: {e}", app.display()))?;
    }
    write_entries(&app, &bundle(exe, env!("CARGO_PKG_VERSION")))
        .map_err(|e| format!("cannot write {}: {e}", app.display()))?;
    Ok(app)
}

/// One thing of the bundle, as a path under `Merlit.app`.
#[cfg(any(not(windows), test))]
#[derive(Debug, PartialEq)]
enum Entry {
    File { path: &'static str, data: Vec<u8>, executable: bool },
    Link { path: &'static str, target: PathBuf },
}

/// The binary the launcher starts: a link to this copy, so the process runs from inside the bundle
/// (the Dock and the menu bar then name it Merlit, with the icon) and a path with spaces or quotes
/// is never put through a shell.
#[cfg(any(not(windows), test))]
const BINARY_LINK: &str = "Contents/MacOS/merlit-bin";

/// The files of `Merlit.app` that starts `exe`, which is the same on every system (tested everywhere).
#[cfg(any(not(windows), test))]
fn bundle(exe: &Path, version: &str) -> Vec<Entry> {
    let plist = format!(
        r#"<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd">
<plist version="1.0">
<dict>
  <key>CFBundleName</key><string>Merlit</string>
  <key>CFBundleDisplayName</key><string>Merlit</string>
  <key>CFBundleIdentifier</key><string>io.github.rtonneau.merlit</string>
  <key>CFBundleExecutable</key><string>Merlit</string>
  <key>CFBundleIconFile</key><string>merlit</string>
  <key>CFBundlePackageType</key><string>APPL</string>
  <key>CFBundleShortVersionString</key><string>{version}</string>
  <key>CFBundleVersion</key><string>{version}</string>
  <key>NSHighResolutionCapable</key><true/>
</dict>
</plist>
"#
    );
    vec![
        Entry::File { path: "Contents/Info.plist", data: plist.into_bytes(), executable: false },
        Entry::File { path: "Contents/MacOS/Merlit", data: LAUNCHER.as_bytes().to_vec(), executable: true },
        Entry::Link { path: BINARY_LINK, target: exe.to_path_buf() },
        Entry::File {
            path: "Contents/Resources/merlit.icns",
            data: include_bytes!("../../app/assets/merlit.icns").to_vec(),
            executable: false,
        },
    ]
}

/// What the Finder runs. The binary is started by the user's login shell, so that what the shell's
/// profile adds to `PATH` (`claude`) is there, and it replaces the script (`exec`), so the process the
/// Finder started is the app. The shell is told the binary's path in a variable, not in its command
/// text: any shell (zsh, bash, fish) reads that, whatever the path holds. Nothing it prints is shown,
/// and it has no input to wait on.
/// shortcut: a login shell that takes no `-l -c` (csh, tcsh) fails to start the app; upgrade when one is reported.
#[cfg(any(not(windows), test))]
const LAUNCHER: &str = r#"#!/bin/sh
here=$(cd "$(dirname "$0")" && pwd) || exit 1
MERLIT_BIN="$here/merlit-bin"
export MERLIT_BIN
exec "${SHELL:-/bin/sh}" -l -c 'exec "$MERLIT_BIN" app' </dev/null >/dev/null 2>&1
"#;

#[cfg(unix)]
fn write_entries(root: &Path, entries: &[Entry]) -> std::io::Result<()> {
    use std::os::unix::fs::{symlink, PermissionsExt};
    for entry in entries {
        let path = match entry {
            Entry::File { path, .. } | Entry::Link { path, .. } => root.join(path),
        };
        std::fs::create_dir_all(path.parent().expect("a bundle path has a folder"))?;
        match entry {
            Entry::File { data, executable, .. } => {
                std::fs::write(&path, data)?;
                if *executable {
                    std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o755))?;
                }
            }
            Entry::Link { target, .. } => symlink(target, &path)?,
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_bundle_starts_the_copy_whatever_its_path_holds() {
        let exe = PathBuf::from("/Users/a b/it's \"here\"/merlit");
        let entries = bundle(&exe, "1.2.3");
        assert!(
            entries.contains(&Entry::Link { path: BINARY_LINK, target: exe }),
            "the binary is a link, not text in a script"
        );
        let text = |p: &str| {
            entries.iter().find_map(|e| match e {
                Entry::File { path, data, .. } if *path == p => Some(String::from_utf8(data.clone()).unwrap()),
                _ => None,
            })
        };
        let plist = text("Contents/Info.plist").unwrap();
        assert!(
            plist.contains("<string>Merlit</string>") && plist.contains("1.2.3") && plist.contains("merlit</string>")
        );
        let script = text("Contents/MacOS/Merlit").unwrap();
        assert!(
            script.starts_with("#!/bin/sh\n")
                && script.contains("exec ")
                && script.contains("-l -c")
                && script.contains("/dev/null")
        );
        assert!(!script.contains("a b"), "no path in the script");
    }

    #[cfg(windows)]
    #[test]
    fn only_the_copy_in_the_folder_of_the_msi_is_the_msis() {
        let msi = |exe: &str, folder: &str| is_msi_copy(Path::new(exe), Path::new(folder));
        assert!(msi(r"c:\my tools\MERLIT\bin\merlit.exe", r"C:\My Tools\merlit\"));
        assert!(msi(r"C:\My Tools\merlit\bin\merlit.exe", r"C:\My Tools\merlit"));
        assert!(!msi(r"C:\My Tools\merlit 2\bin\merlit.exe", r"C:\My Tools\merlit\"));
        assert!(
            !msi(r"C:\Users\x\.cargo\bin\merlit.exe", r"C:\"),
            "a copy of another install below the folder of the MSI"
        );
        assert!(!msi(r"C:\Users\x\.cargo\bin\merlit.exe", ""));
    }

    #[cfg(unix)]
    #[test]
    fn the_bundle_is_written_and_replaced() {
        use std::os::unix::fs::PermissionsExt;
        let dir = std::env::temp_dir().join(format!("merlit-icon-unit-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let app = dir.join("Merlit.app");
        for exe in ["/first", "/second"] {
            let _ = std::fs::remove_dir_all(&app);
            write_entries(&app, &bundle(Path::new(exe), "1")).unwrap();
        }
        assert_eq!(std::fs::read_link(app.join(BINARY_LINK)).unwrap(), Path::new("/second"));
        assert_eq!(std::fs::metadata(app.join("Contents/MacOS/Merlit")).unwrap().permissions().mode() & 0o111, 0o111);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[cfg(windows)]
    #[test]
    fn the_link_is_written_again_for_the_same_name() {
        let dir = std::env::temp_dir().join(format!("merlit-icon-unit-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        for exe in ["C:\\first\\merlit.exe", "C:\\second\\merlit.exe"] {
            make(&dir, Path::new(exe)).unwrap();
        }
        let names: Vec<_> = std::fs::read_dir(&dir).unwrap().map(|e| e.unwrap().file_name()).collect();
        assert_eq!(names, ["Merlit.lnk"]);
        let _ = std::fs::remove_dir_all(&dir);
    }
}
