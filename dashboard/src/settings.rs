//! Machine settings: `env/<MACHINE>/settings.toml`, one tracked file per desktop (ADR 0002).
//!
//! MACHINE is the computer name upper-cased (`COMPUTERNAME`, else `HOSTNAME`), the same rule
//! as `tools/base/settings.py`. The file is read on every request, so an edit (from the
//! Settings view or by hand) applies without a restart. Writing it never commits.

use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

pub const ENV_DIR: &str = "env";
pub const FILE_NAME: &str = "settings.toml";
pub const DEFAULT_INGEST_BUDGET: f64 = 3.0;
pub const DEFAULT_PDFCRAFT: &str = r"C:\Program Files\ArtCraft\PdfCraft\pdfcraft.exe";

#[cfg_attr(test, derive(tsify::Tsify))]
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
    /// US dollars an Ingest run's agent may spend per PDF (`ingest.py run --budget`); absent: 3.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub ingest_budget_usd: Option<f64>,
    /// The Dashboard colour theme: "system" | "light" | "dark"; absent means "system".
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub theme: Option<String>,
    /// Extra PDF viewers for the paper view's "Open with" menu, besides PdfCraft and the system default.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub viewers: Vec<Viewer>,
    /// The "Open with" entry used last: "pdfcraft", "system" or a viewer's name.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub last_viewer: Option<String>,
    /// The Contact e-mail sent to Crossref as `mailto` for its free Polite pool (ADR 0006); not a secret.
    /// `CROSSREF_MAILTO` overrides it (read by tools/base/crossref.py).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub crossref_mailto: Option<String>,
}

/// A PDF viewer the user added: shown under `name`, started as `exe <pdf>`.
#[cfg_attr(test, derive(tsify::Tsify))]
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct Viewer {
    pub name: String,
    pub exe: String,
}

/// The built-in "Open with" entries; a user viewer may not take these names.
pub const PDFCRAFT: &str = "pdfcraft";
pub const SYSTEM: &str = "system";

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
    pub fn ingest_budget(&self) -> f64 {
        self.ingest_budget_usd.filter(|b| *b > 0.0).unwrap_or(DEFAULT_INGEST_BUDGET)
    }
    pub fn last_viewer(&self) -> Option<&str> {
        Self::text(&self.last_viewer)
    }
    pub fn crossref_mailto(&self) -> Option<&str> {
        Self::text(&self.crossref_mailto)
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
    let mut names = std::collections::HashSet::new();
    for v in &s.viewers {
        let name = v.name.trim();
        if name.is_empty() {
            out.push(("viewers", "a viewer has no name".to_string()));
        } else if name.eq_ignore_ascii_case(PDFCRAFT) || name.eq_ignore_ascii_case(SYSTEM) {
            out.push(("viewers", format!("{name} is a built-in entry; pick another name")));
        } else if !names.insert(name.to_lowercase()) {
            out.push(("viewers", format!("two viewers are named {name}")));
        } else if !Path::new(v.exe.trim()).is_file() {
            out.push(("viewers", format!("{name}: {} is not a file", v.exe.trim())));
        }
    }
    if let Some(b) = s.ingest_budget_usd {
        if !(b > 0.0 && b <= 100.0) {
            out.push(("ingest_budget_usd", format!("{b} is not between 0 and 100 USD")));
        }
    }
    if let Some(theme) = s.theme() {
        if !THEMES.contains(&theme) {
            out.push(("theme", format!("{theme} is not one of system, light, dark")));
        }
    }
    if let Some(mailto) = s.crossref_mailto() {
        if crate::authors::check_email(mailto).is_err() {
            out.push(("crossref_mailto", format!("{mailto} is not an e-mail address of the form local@domain.tld")));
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
        ingest_budget_usd: s.ingest_budget_usd,
        theme: Settings::text(&s.theme).map(String::from),
        viewers: s
            .viewers
            .iter()
            .map(|v| Viewer { name: v.name.trim().into(), exe: v.exe.trim().into() })
            .filter(|v| !v.name.is_empty() || !v.exe.is_empty())
            .collect(),
        last_viewer: Settings::text(&s.last_viewer).map(String::from),
        crossref_mailto: Settings::text(&s.crossref_mailto).map(String::from),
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
            ingest_budget_usd: Some(2.5),
            theme: Some("dark".into()),
            viewers: vec![Viewer { name: " Acrobat ".into(), exe: r"C:\A\acro.exe".into() }],
            last_viewer: Some("Acrobat".into()),
            crossref_mailto: Some(" me+lit@example.org ".into()),
        };
        save(&root, "PC", &s).unwrap();
        let back = load(&root, "PC").unwrap();
        assert_eq!(back.pdf_store.as_deref(), Some(r"E:\Store with 'quote' é"));
        assert_eq!(back.pdfcraft_exe, None);
        assert_eq!(back.default_ocr_cap, Some(5));
        assert_eq!(back.ingest_budget_usd, Some(2.5));
        assert_eq!(back.ingest_budget(), 2.5);
        assert_eq!(Settings::default().ingest_budget(), DEFAULT_INGEST_BUDGET);
        let bad = Settings { ingest_budget_usd: Some(0.0), ..Default::default() };
        assert!(validate(&bad).iter().any(|(k, _)| *k == "ingest_budget_usd"));
        assert_eq!(back.theme(), Some("dark"));
        assert_eq!(back.viewers, vec![Viewer { name: "Acrobat".into(), exe: r"C:\A\acro.exe".into() }]);
        assert_eq!(back.last_viewer(), Some("Acrobat"));
        assert_eq!(back.crossref_mailto.as_deref(), Some("me+lit@example.org"));
        assert!(root.join("env/PC/settings.toml").is_file());
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn crossref_mailto_is_optional_and_must_be_an_address() {
        let mut s = Settings::default();
        assert!(!toml::to_string(&s).unwrap().contains("crossref_mailto"));
        for ok in ["me@example.org", "a+b@x.co.uk", "  "] {
            s.crossref_mailto = Some(ok.into());
            assert!(validate(&s).is_empty(), "{ok}");
        }
        for bad in ["me", "me@example", "me@.org", "a b@x.org", "a@b@x.org"] {
            s.crossref_mailto = Some(bad.into());
            assert_eq!(validate(&s)[0].0, "crossref_mailto", "{bad}");
        }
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
    fn viewers_need_a_free_name_and_a_file() {
        let root = tmp("viewers");
        let exe = root.join("v.exe");
        std::fs::write(&exe, b"").unwrap();
        let v = |n: &str, e: &Path| Viewer { name: n.into(), exe: e.display().to_string() };
        let mut s = Settings { viewers: vec![v("Acrobat", &exe)], ..Default::default() };
        assert!(validate(&s).is_empty());
        let no = root.join("no.exe");
        for bad in [vec![v("", &exe)], vec![v("System", &exe)], vec![v("A", &exe), v("a", &exe)], vec![v("A", &no)]] {
            s.viewers = bad;
            assert_eq!(validate(&s)[0].0, "viewers");
        }
        let _ = std::fs::remove_dir_all(&root);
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
