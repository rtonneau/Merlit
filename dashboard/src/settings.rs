//! Machine settings, server side. Reading, writing and the `Settings` type are the CLI crate's
//! `literarthur_cli::settings` (`env/<MACHINE>/settings.toml`, ADR 0002), shared with the
//! `literarthur settings` command; what is here is the validation the Settings view needs. The
//! file is read on every request, so an edit (from the Settings view or by hand) applies without a
//! restart. Writing it never commits.

use std::path::Path;

pub use literarthur_cli::settings::{
    load, machine_name, save, Settings, DEFAULT_INGEST_BUDGET, DEFAULT_PDFCRAFT, ENV_DIR, FILE_NAME, PDFCRAFT,
    SYSTEM, THEMES,
};
// Only the tests build a `Viewer` or ask where the file is.
#[cfg(test)]
pub use literarthur_cli::settings::{path, Viewer};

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

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::PathBuf;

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
