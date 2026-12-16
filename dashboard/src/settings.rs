//! Machine settings, server side. Reading, writing and the `Settings` type are the CLI crate's
//! `merlit_cli::settings` (`env/<MACHINE>/settings.toml`, ADR 0002), shared with the
//! `merlit settings` command; what is here is the validation the Settings view needs. The
//! file is read on every request, so an edit (from the Settings view or by hand) applies without a
//! restart. Writing it never commits.

use std::path::Path;

pub use merlit_cli::settings::{
    load, machine_name, save, Settings, DEFAULT_INGEST_BUDGET, DEFAULT_PDFCRAFT, ENV_DIR, FILE_NAME, PDFCRAFT,
    SIDE_BAR_ENTRIES, SYSTEM, THEMES,
};
// Only the tests build a `Viewer` or ask where the file is.
#[cfg(test)]
pub use merlit_cli::settings::{path, Viewer};

/// Problems with the values, as (field, message); empty when all set values are usable.
pub fn validate(s: &Settings) -> Vec<(&'static str, String)> {
    let mut out = Vec::new();
    if let Some(exe) = s.pdfcraft_exe() {
        if !exe.is_file() {
            out.push(("pdfcraft_exe", format!("{} is not a file", exe.display())));
        }
    }
    if let Some(exe) = s.digiplot_exe() {
        if !exe.is_file() {
            out.push(("digiplot_exe", format!("{} is not a file", exe.display())));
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
    for entry in &s.side_bar_hidden {
        if !SIDE_BAR_ENTRIES.contains(&entry.as_str()) {
            out.push(("side_bar_hidden", format!("{entry} is not a side bar entry: all, recent or uncollected")));
        }
    }
    if let Some(mailto) = s.crossref_mailto() {
        if crate::authors::check_email(mailto).is_err() {
            out.push(("crossref_mailto", format!("{mailto} is not an e-mail address of the form local@domain.tld")));
        }
    }
    out
}

// ---- External services (Settings view): API keys, Crossref, OpenAlex (`merlit_cli`) ----

/// A transport for one request handler. The reqwest client is built and dropped in the blocking
/// thread that uses it (a blocking client must not be dropped inside the async runtime).
pub type NetFactory = fn() -> std::sync::Arc<dyn merlit_cli::net::Transport>;

/// The API keys the server reads and writes: the OS keyring and the process environment.
#[cfg(not(test))]
pub fn keys(_root: &Path) -> merlit_cli::apikeys::Keys {
    merlit_cli::apikeys::Keys::system()
}

/// In tests: a keyring file under the root and no environment, so no test touches the real keyring
/// or reads the developer's keys.
#[cfg(test)]
pub fn keys(root: &Path) -> merlit_cli::apikeys::Keys {
    let vault = merlit_cli::apikeys::FileVault::new(root.join(".scratch").join("test-keyring.json"));
    merlit_cli::apikeys::Keys::new(std::sync::Arc::new(vault), std::sync::Arc::new(|_| None))
}

#[cfg(not(test))]
fn https() -> std::sync::Arc<dyn merlit_cli::net::Transport> {
    std::sync::Arc::new(merlit_cli::net::Https::new())
}

/// The network of this build: HTTPS, or in tests canned answers (never the network).
#[cfg(not(test))]
pub const NET: NetFactory = https;
#[cfg(test)]
pub const NET: NetFactory = test_net::factory;

#[cfg(test)]
pub mod test_net {
    use merlit_cli::net::{Request, Response, Transport};
    use std::sync::Arc;

    /// Crossref's `/works?rows=0` answers from the pool the request asks for (plus with the key
    /// header, polite with a mailto, else public); OpenAlex answers a key with its budget and an
    /// unauthenticated request with the shared one. The work of the fixture's DOI
    /// `10.0000/fixture.2099.001` (author Alice Testauthor) is on both services; any other DOI is
    /// a 404.
    pub struct Canned;

    pub fn factory() -> Arc<dyn Transport> {
        Arc::new(Canned)
    }

    impl Transport for Canned {
        fn get(&self, request: &Request, _timeout: std::time::Duration) -> Result<Response, String> {
            let header = |k: &str, v: &str| (k.to_string(), v.to_string());
            let url = &request.url;
            let ok = |headers: Vec<(String, String)>, body: &str| Response { status: 200, reason: "OK".into(), headers, body: body.into() };
            if url.starts_with("https://api.crossref.org/works?rows=0") {
                let pool = if request.headers.iter().any(|(k, _)| k.eq_ignore_ascii_case("crossref-api-key")) {
                    "plus"
                } else if url.contains("mailto=") {
                    "polite-list"
                } else {
                    "public-list"
                };
                return Ok(ok(vec![header("x-api-pool", pool)], "{}"));
            }
            if url.starts_with("https://api.openalex.org/rate-limit?api_key=") {
                let body = r#"{"rate_limit": {"daily_budget_usd": 1, "daily_remaining_usd": 0.5, "resets_at": "2026-12-07T00:00:00Z"}}"#;
                return Ok(ok(vec![], body));
            }
            let not_found = || Response { status: 404, reason: "Not Found".into(), headers: vec![], body: "{}".into() };
            if let Some(doi) = url.strip_prefix("https://api.openalex.org/works/doi:") {
                if !doi.starts_with("10.0000/fixture.2099.001") {
                    return Ok(not_found());
                }
                let body = r#"{"authorships": [{"author": {"display_name": "Alice Testauthor", "orcid": "https://orcid.org/0000-0002-1825-0097"},
                    "institutions": [{"display_name": "Univ.  Test", "country_code": "FR"}]}]}"#;
                return Ok(ok(vec![], body));
            }
            // the References view: a work to add, a search, and a Crossref that cannot be reached
            if url.starts_with("https://api.crossref.org/works/10.1234/listed.2020") {
                let body = r#"{"message": {"DOI": "10.1234/listed.2020", "type": "journal-article", "title": ["A listed work"], "container-title": ["J. Listed"],
                    "author": [{"family": "Listed", "given": "Jane Quinn"}], "issued": {"date-parts": [[2020]]}, "volume": "3", "page": "1-9", "publisher": "P"}}"#;
                return Ok(ok(vec![], body));
            }
            if url.starts_with("https://api.crossref.org/works/10.9999/down") {
                return Err("connection refused".into());
            }
            if url.starts_with("https://api.crossref.org/works?query.bibliographic=") {
                let body = r#"{"message": {"items": [{"DOI": "10.1234/listed.2020", "title": ["A listed work"], "issued": {"date-parts": [[2020]]},
                    "author": [{"family": "Listed", "given": "Jane Quinn", "sequence": "first"}], "container-title": ["J. Listed"]}, {"title": ["No DOI"]}]}}"#;
                return Ok(ok(vec![], body));
            }
            if let Some(doi) = url.strip_prefix("https://api.crossref.org/works/10.") {
                if !doi.starts_with("0000/fixture.2099.001") {
                    return Ok(not_found());
                }
                let body = r#"{"message": {"author": [{"family": "Testauthor", "given": "Alice", "ORCID": "http://orcid.org/0000-0002-1825-0097"}]}}"#;
                return Ok(ok(vec![], body));
            }
            if url.starts_with("https://api.openalex.org/works?") {
                return Ok(ok(vec![header("X-RateLimit-Limit-USD", "0.1"), header("X-RateLimit-Remaining-USD", "0.05")], "{}"));
            }
            Err(format!("no canned answer for {url}"))
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::PathBuf;

    fn tmp(name: &str) -> PathBuf {
        let d = std::env::temp_dir().join(format!("merlit-settings-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        std::fs::create_dir_all(&d).unwrap();
        d
    }

    // scenario: dashboard/Bad setting is refused
    #[test]
    fn missing_file_is_empty_and_save_round_trips() {
        let root = tmp("roundtrip");
        assert_eq!(load(&root, "PC").unwrap(), Settings::default());
        let s = Settings {
            pdfcraft_exe: Some("  ".into()),
            digiplot_exe: Some("  ".into()),
            default_ocr_cap: Some(5),
            ingest_budget_usd: Some(2.5),
            theme: Some("dark".into()),
            viewers: vec![Viewer { name: " Acrobat ".into(), exe: r"C:\A\acro.exe".into() }],
            last_viewer: Some("Acrobat".into()),
            crossref_mailto: Some(" me+lit@example.org ".into()),
            side_bar_hidden: vec!["uncollected".into()],
        };
        save(&root, "PC", &s).unwrap();
        let back = load(&root, "PC").unwrap();
        assert_eq!(back.pdfcraft_exe, None);
        assert_eq!(back.digiplot_exe, None);
        assert_eq!(back.side_bar_hidden, vec!["uncollected".to_string()]);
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

    // scenario: dashboard/Bad setting is refused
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

    // scenario: dashboard/Bad setting is refused
    #[test]
    fn validation_names_the_bad_field() {
        let root = tmp("validate");
        assert!(validate(&Settings::default()).is_empty());
        let s = Settings { pdfcraft_exe: Some(root.join("nope.exe").display().to_string()), ..Default::default() };
        assert_eq!(validate(&s)[0].0, "pdfcraft_exe");
        let s = Settings { digiplot_exe: Some(root.join("nope.exe").display().to_string()), ..Default::default() };
        assert_eq!(validate(&s)[0].0, "digiplot_exe");
        let _ = std::fs::remove_dir_all(&root);
    }

    // scenario: dashboard/Bad setting is refused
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

    // scenario: dashboard/Fixed entries can be hidden
    #[test]
    fn side_bar_hides_only_the_fixed_entries_it_names() {
        let mut s = Settings::default();
        assert!(validate(&s).is_empty());
        assert!(!toml::to_string(&s).unwrap().contains("side_bar_hidden"));
        s.side_bar_hidden = SIDE_BAR_ENTRIES.iter().map(|e| e.to_string()).collect();
        assert!(validate(&s).is_empty());
        s.side_bar_hidden = vec!["recent".into(), "Recent".into()];
        assert_eq!(validate(&s)[0].0, "side_bar_hidden");
    }

    // scenario: dashboard/Bad setting is refused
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
        std::fs::write(root.join("env/PC/settings.toml"), "theme = [").unwrap();
        assert!(load(&root, "PC").is_err());
        let _ = std::fs::remove_dir_all(&root);
    }
}
