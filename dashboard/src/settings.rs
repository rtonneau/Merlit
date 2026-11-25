//! Machine settings: `env/<MACHINE>/settings.toml`, one tracked file per desktop (ADR 0002).
//!
//! MACHINE is the computer name upper-cased (`COMPUTERNAME`, else `HOSTNAME`), the same rule
//! as `tools/base/settings.py`. The file is read on every request, so an edit (from the
//! Settings view or by hand) applies without a restart. Writing it never commits.

use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

pub const ENV_DIR: &str = "env";
pub const FILE_NAME: &str = "settings.toml";
pub const DEFAULT_PDFCRAFT: &str = r"C:\Program Files\ArtCraft\PdfCraft\pdfcraft.exe";

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct Settings {
    /// The PDF store root.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub pdf_store: Option<String>,
    /// PdfCraft's desktop executable.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub pdfcraft_exe: Option<String>,
    /// The Tasks view's OCR page cap pre-fill.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub default_ocr_cap: Option<u32>,
    /// The Dashboard colour theme: "system" | "light" | "dark"; absent means "system".
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub theme: Option<String>,
}

/// The accepted values of `theme`.
pub const THEMES: [&str; 3] = ["system", "light", "dark"];

impl Settings {
    /// A set string field, trimmed; None when missing or blank.
    fn text(v: &Option<String>) -> Option<&str> {
        v.as_deref().map(str::trim).filter(|s| !s.is_empty())
    }
    pub fn pdf_store(&self) -> Option<PathBuf> {
        Self::text(&self.pdf_store).map(PathBuf::from)
    }
    pub fn pdfcraft_exe(&self) -> Option<PathBuf> {
        Self::text(&self.pdfcraft_exe).map(PathBuf::from)
    }
    pub fn theme(&self) -> Option<&str> {
        Self::text(&self.theme)
    }
}

pub fn machine_name() -> String {
    std::env::var("COMPUTERNAME")
        .or_else(|_| std::env::var("HOSTNAME"))
        .ok()
        .map(|s| s.trim().to_uppercase())
        .filter(|s| !s.is_empty())
        .unwrap_or_else(|| "UNKNOWN".into())
}

pub fn path(root: &Path, machine: &str) -> PathBuf {
    root.join(ENV_DIR).join(machine).join(FILE_NAME)
}

/// The settings; all fields None when the file does not exist.
pub fn load(root: &Path, machine: &str) -> Result<Settings, String> {
    let p = path(root, machine);
    match std::fs::read_to_string(&p) {
        Ok(text) => toml::from_str(&text).map_err(|e| format!("cannot read {}: {e}", p.display())),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(Settings::default()),
        Err(e) => Err(format!("cannot read {}: {e}", p.display())),
    }
}

/// Problems with the values, as (field, message); empty when all set values are usable.
pub fn validate(s: &Settings) -> Vec<(&'static str, String)> {
    let mut out = Vec::new();
    if let Some(store) = s.pdf_store() {
        if !store.is_dir() {
            out.push(("pdf_store", format!("{} is not a folder", store.display())));
        } else if !store.join("papers").is_dir() {
            out.push(("pdf_store", format!("{} has no papers/ folder", store.display())));
        }
    }
    if let Some(exe) = s.pdfcraft_exe() {
        if !exe.is_file() {
            out.push(("pdfcraft_exe", format!("{} is not a file", exe.display())));
        }
    }
    if let Some(theme) = s.theme() {
        if !THEMES.contains(&theme) {
            out.push(("theme", format!("{theme} is not one of system, light, dark")));
        }
    }
    out
}

/// Write the settings (blank strings dropped), through a temporary file and a rename.
pub fn save(root: &Path, machine: &str, s: &Settings) -> Result<(), String> {
    let clean = Settings {
        pdf_store: Settings::text(&s.pdf_store).map(String::from),
        pdfcraft_exe: Settings::text(&s.pdfcraft_exe).map(String::from),
        default_ocr_cap: s.default_ocr_cap,
        theme: Settings::text(&s.theme).map(String::from),
    };
    let p = path(root, machine);
    let dir = p.parent().expect("settings path has a parent");
    std::fs::create_dir_all(dir).map_err(|e| format!("cannot create {}: {e}", dir.display()))?;
    let body = toml::to_string(&clean).map_err(|e| e.to_string())?;
    let text = format!(
        "# Machine settings of {machine} (ADR 0002). Edited by the dashboard's Settings view.\n{body}"
    );
    let tmp = dir.join(format!(".{FILE_NAME}.tmp"));
    std::fs::write(&tmp, text).map_err(|e| format!("cannot write {}: {e}", tmp.display()))?;
    std::fs::rename(&tmp, &p).map_err(|e| format!("cannot write {}: {e}", p.display()))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn tmp(name: &str) -> PathBuf {
        let d = std::env::temp_dir().join(format!("literarthur-settings-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        std::fs::create_dir_all(&d).unwrap();
        d
    }

    #[test]
    fn missing_file_is_empty_and_save_round_trips() {
        let root = tmp("roundtrip");
        assert_eq!(load(&root, "PC").unwrap(), Settings::default());
        let s = Settings {
            pdf_store: Some(r"E:\Store with 'quote' é".into()),
            pdfcraft_exe: Some("  ".into()),
            default_ocr_cap: Some(5),
            theme: Some("dark".into()),
        };
        save(&root, "PC", &s).unwrap();
        let back = load(&root, "PC").unwrap();
        assert_eq!(back.pdf_store.as_deref(), Some(r"E:\Store with 'quote' é"));
        assert_eq!(back.pdfcraft_exe, None);
        assert_eq!(back.default_ocr_cap, Some(5));
        assert_eq!(back.theme(), Some("dark"));
        assert!(root.join("env/PC/settings.toml").is_file());
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn validation_names_the_bad_field() {
        let root = tmp("validate");
        let s = Settings { pdf_store: Some(root.display().to_string()), ..Default::default() };
        assert_eq!(validate(&s)[0].0, "pdf_store");
        std::fs::create_dir_all(root.join("papers")).unwrap();
        assert!(validate(&s).is_empty());
        let s = Settings { pdfcraft_exe: Some(root.join("nope.exe").display().to_string()), ..Default::default() };
        assert_eq!(validate(&s)[0].0, "pdfcraft_exe");
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn theme_is_optional_and_must_be_known() {
        let mut s = Settings::default();
        assert!(validate(&s).is_empty());
        assert!(!toml::to_string(&s).unwrap().contains("theme"));
        for ok in THEMES {
            s.theme = Some(ok.into());
            assert!(validate(&s).is_empty(), "{ok}");
        }
        s.theme = Some("blue".into());
        assert_eq!(validate(&s)[0].0, "theme");
        s.theme = Some("  ".into());
        assert!(validate(&s).is_empty());
    }

    #[test]
    fn bad_toml_is_an_error() {
        let root = tmp("bad");
        std::fs::create_dir_all(root.join("env/PC")).unwrap();
        std::fs::write(root.join("env/PC/settings.toml"), "pdf_store = [").unwrap();
        assert!(load(&root, "PC").is_err());
        let _ = std::fs::remove_dir_all(&root);
    }
}
