//! Machine settings: `env/<MACHINE>/settings.toml`, one tracked file per desktop (ADR 0002).
//!
//! MACHINE is the computer name upper-cased (`COMPUTERNAME`, else `HOSTNAME`). The file is read
//! on every request, so an edit (from the Settings view or by hand) applies without a restart.
//! Writing it never commits. The Dashboard server and the `merlit settings` command share
//! this module.

use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

pub const ENV_DIR: &str = "env";
pub const FILE_NAME: &str = "settings.toml";
pub const DEFAULT_INGEST_BUDGET: f64 = 3.0;
pub const DEFAULT_PDFCRAFT: &str = r"C:\Program Files\ArtCraft\PdfCraft\pdfcraft.exe";

#[cfg_attr(feature = "ts", derive(tsify::Tsify))]
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct Settings {
    /// PdfCraft's desktop executable.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub pdfcraft_exe: Option<String>,
    /// digiplot's desktop executable (`merlit figures open`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub digiplot_exe: Option<String>,
    /// The Tasks view's OCR page cap pre-fill.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub default_ocr_cap: Option<u32>,
    /// US dollars an Ingest run's agent may spend per PDF (`merlit ingest run --budget`); absent: 3.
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
    /// `CROSSREF_MAILTO` overrides it (read by the shared Crossref client, `merlit crossref`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub crossref_mailto: Option<String>,
    /// The fixed side-bar entries switched off in Settings: "all", "recent", "uncollected"; absent: all shown.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub side_bar_hidden: Vec<String>,
}

/// A PDF viewer the user added: shown under `name`, started as `exe <pdf>`.
#[cfg_attr(feature = "ts", derive(tsify::Tsify))]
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

/// The names of the side bar's fixed entries, as `side_bar_hidden` holds them.
pub const SIDE_BAR_ENTRIES: [&str; 3] = ["all", "recent", "uncollected"];

impl Settings {
    /// A set string field, trimmed; None when missing or blank.
    fn text(v: &Option<String>) -> Option<&str> {
        v.as_deref().map(str::trim).filter(|s| !s.is_empty())
    }
    pub fn pdfcraft_exe(&self) -> Option<PathBuf> {
        Self::text(&self.pdfcraft_exe).map(PathBuf::from)
    }
    pub fn digiplot_exe(&self) -> Option<PathBuf> {
        Self::text(&self.digiplot_exe).map(PathBuf::from)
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

/// Every key of the file, in file order, unknown keys included; empty when the file does not
/// exist. What `merlit settings` prints.
pub fn load_table(root: &Path, machine: &str) -> Result<toml::Table, String> {
    let p = path(root, machine);
    match std::fs::read_to_string(&p) {
        Ok(text) => text.parse::<toml::Table>().map_err(|e| format!("cannot read {}: {e}", p.display())),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(toml::Table::new()),
        Err(e) => Err(format!("cannot read {}: {e}", p.display())),
    }
}

/// A key the file may still hold, ignored since the PDFs moved into the Data root (ADR 0016), and its warning.
pub const RETIRED_KEY: (&str, &str) = ("pdf_store", "pdf_store is no longer used: PDFs live in the Data root");

/// The text `merlit settings` prints: the file's path, then one `  key = value` line per key,
/// then the warning of a leftover retired key.
pub fn report(root: &Path, machine: &str) -> Result<String, String> {
    let table = load_table(root, machine)?;
    let mut out = format!("{}\n", path(root, machine).display());
    for (k, v) in &table {
        out.push_str(&format!("  {k} = {v}\n"));
    }
    if table.contains_key(RETIRED_KEY.0) {
        out.push_str(&format!("warning: {}\n", RETIRED_KEY.1));
    }
    Ok(out)
}

/// Write the settings (blank strings dropped), through a temporary file and a rename.
pub fn save(root: &Path, machine: &str, s: &Settings) -> Result<(), String> {
    let clean = Settings {
        pdfcraft_exe: Settings::text(&s.pdfcraft_exe).map(String::from),
        digiplot_exe: Settings::text(&s.digiplot_exe).map(String::from),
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
        side_bar_hidden: s.side_bar_hidden.clone(),
    };
    let p = path(root, machine);
    let dir = p.parent().expect("settings path has a parent");
    std::fs::create_dir_all(dir).map_err(|e| format!("cannot create {}: {e}", dir.display()))?;
    let body = toml::to_string(&clean).map_err(|e| e.to_string())?;
    let text = format!("# Machine settings of {machine} (ADR 0002). Edited by the dashboard's Settings view.\n{body}");
    let tmp = dir.join(format!(".{FILE_NAME}.tmp"));
    std::fs::write(&tmp, text).map_err(|e| format!("cannot write {}: {e}", tmp.display()))?;
    std::fs::rename(&tmp, &p).map_err(|e| format!("cannot write {}: {e}", p.display()))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn tmp(name: &str) -> PathBuf {
        let d = std::env::temp_dir().join(format!("merlit-cli-settings-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        std::fs::create_dir_all(&d).unwrap();
        d
    }

    // scenario: data-root/Missing file means defaults
    #[test]
    fn missing_file_is_empty_and_save_round_trips() {
        let root = tmp("roundtrip");
        assert_eq!(load(&root, "PC").unwrap(), Settings::default());
        let s = Settings {
            pdfcraft_exe: Some("  ".into()),
            digiplot_exe: Some(r" C:\D\digiplot.exe ".into()),
            default_ocr_cap: Some(5),
            ingest_budget_usd: Some(2.5),
            theme: Some("dark".into()),
            viewers: vec![Viewer { name: " Acrobat ".into(), exe: r"C:\A\acro.exe".into() }],
            last_viewer: Some("Acrobat".into()),
            crossref_mailto: Some(" me+lit@example.org ".into()),
            side_bar_hidden: vec!["recent".into()],
        };
        save(&root, "PC", &s).unwrap();
        let back = load(&root, "PC").unwrap();
        assert_eq!(back.pdfcraft_exe, None);
        assert_eq!(back.digiplot_exe(), Some(PathBuf::from(r"C:\D\digiplot.exe")));
        assert_eq!(back.default_ocr_cap, Some(5));
        assert_eq!(back.ingest_budget_usd, Some(2.5));
        assert_eq!(back.ingest_budget(), 2.5);
        assert_eq!(Settings::default().ingest_budget(), DEFAULT_INGEST_BUDGET);
        assert_eq!(back.theme(), Some("dark"));
        assert_eq!(back.viewers, vec![Viewer { name: "Acrobat".into(), exe: r"C:\A\acro.exe".into() }]);
        assert_eq!(back.last_viewer(), Some("Acrobat"));
        assert_eq!(back.crossref_mailto.as_deref(), Some("me+lit@example.org"));
        assert_eq!(back.side_bar_hidden, vec!["recent".to_string()]);
        assert!(root.join("env/PC/settings.toml").is_file());
        let _ = std::fs::remove_dir_all(&root);
    }

    // scenario: data-root/Unreadable file is an error
    #[test]
    fn bad_toml_is_an_error() {
        let root = tmp("bad");
        std::fs::create_dir_all(root.join("env/PC")).unwrap();
        std::fs::write(root.join("env/PC/settings.toml"), "theme = [").unwrap();
        assert!(load(&root, "PC").is_err());
        assert!(load_table(&root, "PC").is_err());
        assert!(report(&root, "PC").unwrap_err().contains("cannot read"));
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn report_prints_the_path_then_every_key_in_file_order() {
        let root = tmp("report");
        assert_eq!(report(&root, "PC").unwrap(), format!("{}\n", path(&root, "PC").display()));
        std::fs::create_dir_all(root.join("env/PC")).unwrap();
        std::fs::write(
            root.join("env/PC/settings.toml"),
            format!("{} = 'D:/Store'\ndefault_ocr_cap = 0\nfuture_key = true\n", RETIRED_KEY.0),
        )
        .unwrap();
        let text = report(&root, "PC").unwrap();
        let lines: Vec<&str> = text.lines().collect();
        assert_eq!(
            &lines[1..],
            [
                &format!("  {} = \"D:/Store\"", RETIRED_KEY.0),
                "  default_ocr_cap = 0",
                "  future_key = true",
                &format!("warning: {}", RETIRED_KEY.1)
            ]
        );
        // the leftover key is ignored by `load`
        assert_eq!(load(&root, "PC").unwrap().default_ocr_cap, Some(0));
        let _ = std::fs::remove_dir_all(&root);
    }
}
