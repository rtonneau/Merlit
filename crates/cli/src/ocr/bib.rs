//! The reference list on Crossref (mistral-ocr.py's "bibliography" section): each reference's own
//! DOI first, else a bibliographic search whose title matches and at least two other fields agree;
//! the BibTeX of each hit, a `@misc` entry for the others. Every request goes through the shared
//! Crossref client (`crate::crossref`: pool, backoff, pacing, 30-day cache).

use std::collections::HashSet;
use std::path::Path;
use std::sync::{Arc, Mutex, OnceLock};
use std::time::Duration;

use merlit_core::lite::{Conversion, REFS_LINK};
use regex::Regex;

use super::naming::{find_doi, pyre, title_matches};
use super::Ui;
use crate::crossref::{self, Error, ErrorKind};
use crate::pyjson::Value;

/// The Crossref calls of a conversion (a fake in tests).
pub trait Biblio {
    /// The work record (`message`) of a DOI.
    fn work(&mut self, doi: &str) -> Result<Value, Error>;
    /// The items of a bibliographic search.
    fn search(&mut self, text: &str, rows: u32, select: &str) -> Result<Vec<Value>, Error>;
    /// Crossref's BibTeX of a DOI.
    fn bibtex(&mut self, doi: &str) -> Result<String, Error>;
    /// The client's warnings since the last call (a rejected key, ...), without "WARNING ".
    fn drain_warnings(&mut self) -> Vec<String> {
        Vec::new()
    }
}

/// The real Crossref client of the repository (its cache in `cache/crossref/` of the state folder), built on
/// first use so that a run that asks nothing reads no settings.
pub struct Crossref {
    ctx: crossref::Context,
    client: Option<crossref::Client>,
    warnings: Arc<Mutex<Vec<String>>>,
}

impl Crossref {
    /// `root` the repository (its machine settings and cache); `cache` false for `--no-cache`.
    pub fn new(root: &Path, cache: bool) -> Crossref {
        let ctx = crossref::Context::system(root.to_path_buf(), crate::settings::machine_name(), cache);
        Crossref { ctx, client: None, warnings: Arc::new(Mutex::new(Vec::new())) }
    }

    fn client(&mut self) -> &mut crossref::Client {
        if self.client.is_none() {
            let sink = self.warnings.clone();
            let warn: crossref::Warn = Box::new(move |m: String| {
                let m = m.strip_prefix("WARNING ").map(str::to_string).unwrap_or(m);
                sink.lock().expect("warnings").push(m);
            });
            self.client = Some(self.ctx.client(warn));
        }
        self.client.as_mut().expect("built above")
    }
}

impl Biblio for Crossref {
    fn work(&mut self, doi: &str) -> Result<Value, Error> {
        let cache = self.ctx.cache;
        self.client().work(doi, cache)
    }

    fn search(&mut self, text: &str, rows: u32, select: &str) -> Result<Vec<Value>, Error> {
        let cache = self.ctx.cache;
        self.client().search(text, rows, Some(select), cache)
    }

    fn bibtex(&mut self, doi: &str) -> Result<String, Error> {
        let cache = self.ctx.cache;
        self.client().bibtex(doi, cache)
    }

    fn drain_warnings(&mut self) -> Vec<String> {
        std::mem::take(&mut *self.warnings.lock().expect("warnings"))
    }
}

/// A Crossref answer the code could not use (Python's KeyError, IndexError, TypeError): Crossref is
/// then treated as unreachable.
struct BadData;

enum Failure {
    Crossref(Error),
    Bad,
}

impl From<Error> for Failure {
    fn from(e: Error) -> Failure {
        Failure::Crossref(e)
    }
}

impl From<BadData> for Failure {
    fn from(_: BadData) -> Failure {
        Failure::Bad
    }
}

/// How many of year, volume, first page and first author the reference text confirms.
pub fn evidence(item: &Value, text: &str) -> usize {
    static WORDS: OnceLock<Regex> = OnceLock::new();
    let lowered = text.to_lowercase();
    let words: HashSet<&str> = WORDS.get_or_init(|| pyre(r"\w+")).find_iter(&lowered).map(|m| m.as_str()).collect();
    let year = super::naming::issued_year(item);
    let volume = item.get("volume").filter(|v| v.truthy());
    let page = item.get("page").filter(|v| v.truthy()).map(|p| p.to_string()).unwrap_or_default();
    let page = page.split('-').next().unwrap_or("").to_string();
    let author = item
        .get("author")
        .and_then(Value::as_arr)
        .and_then(|a| a.first())
        .and_then(|a| a.get("family"))
        .filter(|f| f.truthy())
        .map(|f| f.to_string().to_lowercase())
        .unwrap_or_default();
    let checks = [
        year.is_some_and(|y| words.contains(y.to_string().as_str())),
        volume.is_some_and(|v| words.contains(v.to_string().as_str())),
        !page.is_empty() && words.contains(page.as_str()),
        !author.is_empty() && lowered.contains(&author),
    ];
    checks.iter().filter(|c| **c).count()
}

/// Best Crossref match whose title matches and at least two other fields agree.
fn search_doi(biblio: &mut dyn Biblio, text: &str) -> Result<Option<String>, Failure> {
    let items = biblio.search(text, 5, "DOI,title,issued,volume,page,author")?;
    let (mut best, mut best_score) = (None, 1);
    for item in &items {
        let title = match item.get("title").and_then(Value::as_arr).and_then(|t| t.first()) {
            None => continue,
            Some(Value::Str(t)) => t,
            Some(_) => return Err(BadData.into()),
        };
        if !title_matches(title, text) {
            continue;
        }
        let score = evidence(item, text);
        if score > best_score {
            best = Some(item.get("DOI").ok_or(BadData)?.to_string());
            best_score = score;
        }
    }
    Ok(best)
}

/// Crossref's BibTeX of a DOI; None when Crossref does not know it.
fn bibtex_for(biblio: &mut dyn Biblio, doi: &str) -> Result<Option<String>, Failure> {
    match biblio.bibtex(doi) {
        Ok(entry) => Ok(Some(entry)),
        Err(e) if e.kind == ErrorKind::NotFound => Ok(None),
        Err(e) => Err(e.into()),
    }
}

/// (bibtex, doi) for one reference: its own DOI first, then a bibliographic search.
fn lookup(biblio: &mut dyn Biblio, text: &str) -> Result<(Option<String>, Option<String>), Failure> {
    let mut doi = find_doi(text);
    let mut entry = match &doi {
        Some(d) => bibtex_for(biblio, d)?,
        None => None,
    };
    if entry.as_deref().is_none_or(str::is_empty) {
        doi = search_doi(biblio, text)?;
        entry = match &doi {
            Some(d) => bibtex_for(biblio, d)?,
            None => None,
        };
    }
    Ok((entry.filter(|e| !e.is_empty()), doi))
}

/// The entry with a citation key not used yet (Crossref keys can repeat); None when it has no key.
pub fn rekey(entry: &str, used: &mut HashSet<String>) -> Option<String> {
    static HEAD: OnceLock<Regex> = OnceLock::new();
    let caps = HEAD.get_or_init(|| pyre(r"\A\s*@(\w+)\s*\{\s*([^,\s]+)\s*,")).captures(entry)?;
    let key = caps.get(2).expect("group 2");
    let mut suffix = String::new();
    while used.contains(&format!("{}{suffix}", key.as_str())) {
        suffix = match suffix.chars().next() {
            None => "a".to_string(),
            Some(c) => char::from_u32(c as u32 + 1).map(String::from).unwrap_or_default(),
        };
    }
    let unique = format!("{}{suffix}", key.as_str());
    used.insert(unique.clone());
    Some(format!("{}{unique}{}", &entry[..key.start()], &entry[key.end()..]))
}

/// The `@misc` entry of an unresolved reference.
pub fn raw_entry(number: u64, text: &str) -> String {
    let note: String = text.chars().filter(|c| !matches!(c, '{' | '}' | '\\')).collect();
    format!("@misc{{ref{number},\n  note = {{{note}}}\n}}")
}

/// What `resolve` learned: the BibTeX text, the DOIs found (reference number -> DOI) and (resolved, total).
pub struct Resolved {
    pub bib: String,
    pub dois: Vec<(u64, String)>,
    pub counts: (usize, usize),
}

/// Resolve each reference on Crossref; None when skipped (`enabled` false or no reference).
pub fn resolve(
    conv: &Conversion,
    ui: &mut Ui,
    enabled: bool,
    biblio: &mut dyn Biblio,
    pause: Duration,
) -> Option<Resolved> {
    if !enabled || conv.references.is_empty() {
        return None;
    }
    let (mut entries, mut used, mut missing, mut dois) = (Vec::new(), HashSet::new(), Vec::new(), Vec::new());
    let mut online = true;
    let total = conv.references.len();
    ui.status(&format!("Resolving {total} references on Crossref…"));
    for (number, text) in &conv.references {
        let mut entry = None;
        if online {
            match lookup(biblio, text) {
                Ok((found, doi)) => {
                    entry = found.and_then(|e| rekey(&e, &mut used));
                    if entry.is_some() {
                        if let Some(doi) = doi {
                            dois.push((*number, doi));
                        }
                    }
                }
                Err(Failure::Crossref(e)) => match e.status {
                    None | Some(200) => {
                        online = false;
                        ui.warn("Crossref is unreachable or returned bad data; remaining references stay unresolved.");
                    }
                    Some(s) if s == 429 || s >= 500 => {
                        online = false;
                        ui.warn(&format!("Crossref answered HTTP {s}; remaining references stay unresolved."));
                    }
                    Some(_) => {} // a 4xx for this one reference: it stays unresolved
                },
                Err(Failure::Bad) => {
                    online = false;
                    ui.warn("Crossref is unreachable or returned bad data; remaining references stay unresolved.");
                }
            }
            for w in biblio.drain_warnings() {
                ui.warn(&w);
            }
            if !pause.is_zero() {
                std::thread::sleep(pause);
            }
        }
        match entry {
            Some(entry) => entries.push(format!("% [{number}] {text}\n{entry}")),
            None => {
                missing.push(*number);
                entries.push(format!("% [{number}] UNRESOLVED\n{}", raw_entry(*number, text)));
            }
        }
    }
    if !missing.is_empty() {
        let mut shown = missing.iter().take(15).map(u64::to_string).collect::<Vec<_>>().join(", ");
        if missing.len() > 15 {
            shown.push_str(" …");
        }
        ui.warn(&format!("{} of {total} references not resolved on Crossref (kept as @misc): {shown}", missing.len()));
    }
    ui.ok(&format!("Resolved {}/{total} references on Crossref", total - missing.len()));
    Some(Resolved { bib: entries.join("\n\n") + "\n", dois, counts: (total - missing.len(), total) })
}

/// `assets/references.md`: one anchor per entry, with the DOI found on Crossref when the entry
/// does not print it.
pub fn references_markdown(conv: &Conversion, dois: &[(u64, String)], source: &str) -> String {
    let mut lines = vec![
        "# References".to_string(),
        String::new(),
        format!("Source: {source} ({} entries)", conv.references.len()),
        String::new(),
    ];
    for (number, text) in &conv.references {
        let label = if conv.numbered { format!("[{number}]") } else { format!("{number}.") };
        let doi = dois.iter().rev().find(|(n, _)| n == number).map(|(_, d)| d.as_str());
        let link = match doi {
            Some(doi) if !doi.is_empty() && !text.to_lowercase().contains(&doi.to_lowercase()) => {
                format!(" [doi:{doi}](https://doi.org/{doi})")
            }
            _ => String::new(),
        };
        lines.push(format!("<a id=\"ref-{number}\"></a>**{label}** {text}{link}"));
        lines.push(String::new());
    }
    merlit_core::pytext::rstrip(&lines.join("\n")).to_string() + "\n"
}

/// The pointer to the reference list, as the main text writes it.
pub fn refs_link() -> &'static str {
    REFS_LINK
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use std::collections::VecDeque;

    /// Answers from a script; records each call (test_ocr_crossref's FakeClient).
    #[derive(Default)]
    pub(crate) struct FakeBiblio {
        pub works: Vec<(String, Result<Value, Error>)>,
        pub bibtex: VecDeque<Result<String, Error>>,
        pub search: VecDeque<Result<Vec<Value>, Error>>,
        pub calls: Vec<String>,
    }

    impl Biblio for FakeBiblio {
        fn work(&mut self, doi: &str) -> Result<Value, Error> {
            self.calls.push(format!("work {doi}"));
            self.works.iter().find(|(d, _)| d == doi).map(|(_, r)| r.clone()).unwrap_or_else(|| Err(not_found()))
        }
        fn search(&mut self, text: &str, _rows: u32, _select: &str) -> Result<Vec<Value>, Error> {
            self.calls.push(format!("search {text}"));
            self.search.pop_front().unwrap_or(Ok(Vec::new()))
        }
        fn bibtex(&mut self, doi: &str) -> Result<String, Error> {
            self.calls.push(format!("bibtex {doi}"));
            self.bibtex.pop_front().unwrap_or_else(|| Err(not_found()))
        }
    }

    pub(crate) fn not_found() -> Error {
        Error { status: Some(404), kind: ErrorKind::NotFound, message: "not found".into() }
    }

    pub(crate) fn http(status: Option<u16>) -> Error {
        Error {
            status,
            kind: if status == Some(429) { ErrorKind::RateLimited } else { ErrorKind::Other },
            message: "x".into(),
        }
    }

    fn conv(refs: &[&str]) -> Conversion {
        let references = refs.iter().enumerate().map(|(i, t)| (i as u64 + 1, t.to_string())).collect();
        Conversion { references, numbered: true, ..Default::default() }
    }

    fn run(c: &Conversion, fake: &mut FakeBiblio) -> (Option<Resolved>, Vec<String>) {
        let (mut out, mut err) = (Vec::new(), Vec::new());
        let mut ui = Ui::new(&mut out, &mut err);
        let r = resolve(c, &mut ui, true, fake, Duration::ZERO);
        let warnings = ui.warnings.clone();
        (r, warnings)
    }

    // test_ocr_crossref.py: test_a_refusal_stops_the_rest (429, 503 and a network failure)
    #[test]
    fn a_refusal_stops_the_remaining_lookups() {
        for status in [Some(429), Some(503), None] {
            let mut fake = FakeBiblio::default();
            fake.bibtex.push_back(Err(http(status)));
            let c = conv(&["A. B. doi:10.1000/one", "C. D. doi:10.1000/two", "E. F. doi:10.1000/three"]);
            let (r, warnings) = run(&c, &mut fake);
            assert_eq!(fake.calls, vec!["bibtex 10.1000/one"], "{status:?}");
            let r = r.expect("resolved");
            assert_eq!(r.counts, (0, 3));
            assert!(r.bib.contains("% [3] UNRESOLVED\n@misc{ref3,"));
            assert!(
                warnings[0].contains(if status.is_some() { "answered HTTP" } else { "unreachable" }),
                "{warnings:?}"
            );
        }
    }

    // test_ocr_crossref.py: test_a_4xx_on_one_reference_does_not_stop_the_rest
    #[test]
    fn a_4xx_leaves_only_that_reference_unresolved() {
        let mut fake = FakeBiblio::default();
        fake.bibtex.push_back(Err(http(Some(400))));
        fake.bibtex.push_back(Ok("@article{Key2020, title={T}}".into()));
        let c = conv(&["A. doi:10.1000/one", "B. doi:10.1000/two"]);
        let (r, _) = run(&c, &mut fake);
        assert_eq!(fake.calls, vec!["bibtex 10.1000/one", "bibtex 10.1000/two"]);
        let r = r.expect("resolved");
        assert_eq!(r.counts, (1, 2));
        assert_eq!(r.dois, vec![(2, "10.1000/two".to_string())]);
    }

    // test_ocr_crossref.py: test_a_reference_with_a_doi_resolves_through_the_client
    #[test]
    fn a_reference_with_a_doi_resolves_through_the_client() {
        let mut fake = FakeBiblio::default();
        fake.bibtex.push_back(Ok("@article{Smith_2020, title={Water}}".into()));
        let c = conv(&["Smith J. Water radiolysis at high dose rate. J. Rad. 12, 3 (2020). doi:10.1000/abc"]);
        let (r, _) = run(&c, &mut fake);
        let r = r.expect("resolved");
        assert!(r.bib.contains("@article{Smith_2020, title={Water}}"));
        assert_eq!((r.counts, r.dois), ((1, 1), vec![(1, "10.1000/abc".to_string())]));
        assert_eq!(fake.calls, vec!["bibtex 10.1000/abc"]);
    }

    // test_ocr_crossref.py: test_an_unknown_doi_gives_none
    #[test]
    fn an_unknown_doi_gives_none() {
        assert!(matches!(bibtex_for(&mut FakeBiblio::default(), "10.9/nope"), Ok(None)));
    }

    // test_ocr_crossref.py: test_the_default_client_is_the_shared_one_with_the_cache_flag (the shared
    // client is crate::crossref, built once; its pool and keys are tested in tests/crossref.rs)
    #[test]
    fn the_default_client_is_the_shared_one_with_the_cache_flag() {
        let root = std::env::temp_dir();
        assert!(!Crossref::new(&root, false).ctx.cache);
        // built on the first request (never here: building reads the keyring), then kept: see Crossref::client
        let real = Crossref::new(&root, true);
        assert!(real.ctx.cache && real.client.is_none());
    }

    // test_ocr_crossref.py: test_a_reference_without_doi_is_searched_then_fetched
    #[test]
    fn a_reference_without_doi_is_searched_and_needs_evidence() {
        let mut fake = FakeBiblio::default();
        let item = Value::parse(r#"{"DOI": "10.1/x", "title": ["Pulsed electron beams in water radiolysis"], "issued": {"date-parts": [[2019]]}, "volume": "12", "page": "100-110", "author": [{"family": "Smith"}]}"#).unwrap();
        fake.search.push_back(Ok(vec![item]));
        fake.bibtex.push_back(Ok("@article{Smith2019, title={P}}".into()));
        let c = conv(&["Smith J. Pulsed electron beams in water radiolysis. Rad. 12 (2019) 100."]);
        let (r, _) = run(&c, &mut fake);
        assert_eq!(r.expect("resolved").dois, vec![(1, "10.1/x".to_string())]);
    }

    #[test]
    fn keys_are_made_unique_and_misc_entries_cleaned() {
        let mut used = HashSet::new();
        assert_eq!(rekey("@article{Key, x}", &mut used).as_deref(), Some("@article{Key, x}"));
        assert_eq!(rekey("@article{Key, y}", &mut used).as_deref(), Some("@article{Keya, y}"));
        assert_eq!(rekey("@article{Key, z}", &mut used).as_deref(), Some("@article{Keyb, z}"));
        assert_eq!(rekey("no entry", &mut used), None);
        assert_eq!(raw_entry(3, r"A {b} \c"), "@misc{ref3,\n  note = {A b c}\n}");
    }

    #[test]
    fn skipped_when_disabled() {
        let mut fake = FakeBiblio::default();
        let (mut out, mut err) = (Vec::new(), Vec::new());
        let mut ui = Ui::new(&mut out, &mut err);
        assert!(resolve(&conv(&["x doi:10.1/a"]), &mut ui, false, &mut fake, Duration::ZERO).is_none());
        assert!(fake.calls.is_empty());
    }
}
