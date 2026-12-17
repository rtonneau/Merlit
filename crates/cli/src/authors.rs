//! `merlit authors fetch|dump|validate`: authors.toml, the author details of the base
//! (ADR 0004; the file's reader, rules and writer are the core's, `merlit_core::authors`).
//! Ports `tools/base/authors.py`: the same proposals, output and exit codes.
//!
//! - `validate` checks authors.toml (the rules of the core's `validate`): an `ERROR <message>` line
//!   per problem and `<n> author(s), <m> error(s)`; exit 1 on an error.
//! - `dump` rewrites authors.toml in its canonical layout (the bytes the Dashboard writes).
//! - `fetch [--author NAME] [--json] [--no-cache]` proposes ORCIDs, affiliations and full names
//!   from OpenAlex and Crossref; it never writes a file. See [`fetch_details`].
//!
//! `fetch` asks OpenAlex and Crossref about each card DOI, sending only the DOI, a User-Agent, the
//! OpenAlex API key and the Crossref access. The OpenAlex key (`merlit apikeys`, name
//! `openalex`) is optional and sent as the `api_key` query parameter; without it a warning goes to
//! standard error and OpenAlex is asked unauthenticated. Crossref is asked through the shared
//! client (`crate::crossref`: Metadata Plus with the Crossref API key, else the Polite pool with a
//! Contact e-mail, else Public, in which case one note suggesting a Contact e-mail goes to standard
//! error; answers cached 30 days unless `--no-cache`). No key or Contact e-mail appears in the
//! output: error messages are redacted.

use std::collections::BTreeMap;
use std::io::Write;
use std::path::Path;
use std::sync::{Arc, Mutex};

use merlit_core::authors::{self, bare_orcid, card_surname, fold, normalise, Entry};
use merlit_core::frontmatter::{py_get, Value as FmValue};
use merlit_core::pytext::{self, casefold, repr_str};

use crate::crossref::{self, ErrorKind, Mode};
use crate::net::{self, Request, Transport};
use crate::openalex::{TIMEOUT, USER_AGENT};
use crate::pyjson::Value;

pub const OPENALEX_WARNING: &str = "WARNING no OpenAlex API key: requests go unauthenticated (set one with \
`merlit apikeys set openalex` or in the Dashboard Settings view)";
pub const CROSSREF_PUBLIC_NOTE: &str =
    "NOTE Crossref is asked through its Public pool: set a Contact e-mail for the free Polite \
pool, no account needed (Dashboard Settings, External services; or `crossref_mailto` in the machine settings, or the \
CROSSREF_MAILTO environment variable)";

/// authors.py `load`: the entries of `root/authors.toml` (none when it is missing), keeping the
/// entries with no field when `keep_empty`; Err is `<path>: <reason>`.
pub fn read_details(root: &Path, keep_empty: bool) -> Result<BTreeMap<String, Entry>, String> {
    let path = root.join(authors::FILE);
    if !path.is_file() {
        return Ok(BTreeMap::new());
    }
    let parsed = std::fs::read(&path)
        .map_err(|e| e.to_string())
        .and_then(|b| String::from_utf8(b).map_err(|e| format!("not valid TOML ({e})")))
        .and_then(|t| if keep_empty { authors::parse_all(&t) } else { authors::parse(&t) });
    parsed.map_err(|e| format!("{}: {e}", path.display()))
}

// ---- validate, dump ----

/// `authors validate`: authors.py's validation run (every name of the file counts as used).
pub fn run_validate(root: &Path, out: &mut dyn Write) -> u8 {
    let details = match read_details(root, true) {
        Ok(d) => d,
        Err(e) => {
            let _ = writeln!(out, "ERROR {e}");
            return 1;
        }
    };
    let (errors, _) = authors::validate(&details, &|n| details.contains_key(n));
    for e in &errors {
        let _ = writeln!(out, "ERROR {e}");
    }
    let _ = writeln!(out, "{} author(s), {} error(s)", details.len(), errors.len());
    u8::from(!errors.is_empty())
}

/// `authors dump`: rewrite authors.toml in its canonical layout (entries by name, fields in order,
/// empty ones left out). A malformed file is left alone (`ERROR ...`, exit 1); a missing one is
/// not created.
pub fn run_dump(root: &Path, out: &mut dyn Write) -> u8 {
    let path = root.join(authors::FILE);
    if !path.is_file() {
        let _ = writeln!(out, "no {}: nothing to write", authors::FILE);
        return 0;
    }
    let details = match read_details(root, false) {
        Ok(d) => d,
        Err(e) => {
            let _ = writeln!(out, "ERROR {e}");
            return 1;
        }
    };
    let text = authors::dump(&details);
    let unchanged = std::fs::read(&path).is_ok_and(|b| b == text.as_bytes());
    if !unchanged {
        if let Err(e) = std::fs::write(&path, &text) {
            let _ = writeln!(out, "ERROR cannot write {}: {e}", path.display());
            return 1;
        }
    }
    let _ = writeln!(
        out,
        "{} {} ({} author(s))",
        if unchanged { "unchanged" } else { "wrote" },
        authors::FILE,
        details.len()
    );
    0
}

// ---- fetch: proposals from OpenAlex and Crossref ----

/// One author of an API work: `text` is what the card's surname is matched against (OpenAlex's
/// display name, Crossref's family name).
#[derive(Debug, Clone, Default)]
struct ApiAuthor {
    text: String,
    family: String,
    given: String,
    orcid: Option<String>,
    affiliation: String,
}

/// Python's `str(x or "")` of a JSON value.
fn text_of(v: Option<&Value>) -> String {
    match v {
        Some(v) if v.truthy() => v.to_string(),
        _ => String::new(),
    }
}

/// The items of a JSON list (`x or []`); none for anything else.
fn items(v: Option<&Value>) -> &[Value] {
    match v {
        Some(Value::Arr(a)) => a,
        _ => &[],
    }
}

/// authors.py `_openalex_authors`: the authorships of an OpenAlex work; the affiliation is its
/// institutions as `Institution, CC` joined with `; `, else its raw affiliation strings.
fn openalex_authors(doc: Option<&Value>) -> Vec<ApiAuthor> {
    let mut out = vec![];
    for a in items(doc.and_then(|d| d.get("authorships"))) {
        let author = a.get("author");
        let mut found: Vec<String> = vec![];
        for inst in items(a.get("institutions")) {
            let label = normalise(&text_of(inst.get("display_name")));
            if !label.is_empty() {
                let cc = pytext::strip(&text_of(inst.get("country_code"))).to_string();
                let item = if cc.is_empty() { label } else { format!("{label}, {cc}") };
                if !found.contains(&item) {
                    found.push(item);
                }
            }
        }
        if found.is_empty() {
            for raw in items(a.get("raw_affiliation_strings")) {
                let raw = normalise(&raw.to_string());
                if !raw.is_empty() && !found.contains(&raw) {
                    found.push(raw);
                }
            }
        }
        out.push(ApiAuthor {
            text: text_of(author.and_then(|x| x.get("display_name"))),
            orcid: author.and_then(|x| x.get("orcid")).and_then(Value::as_str).and_then(bare_orcid),
            affiliation: found.join("; "),
            ..ApiAuthor::default()
        });
    }
    out
}

/// authors.py `_crossref_authors`: the authors of a Crossref work record (its `message`).
fn crossref_authors(message: Option<&Value>) -> Vec<ApiAuthor> {
    let mut out = vec![];
    for a in items(message.and_then(|m| m.get("author"))) {
        let mut names: Vec<String> = vec![];
        for aff in items(a.get("affiliation")) {
            let name = normalise(&aff.get("name").map(Value::to_string).unwrap_or_default());
            if !name.is_empty() && !names.contains(&name) {
                names.push(name);
            }
        }
        let family = text_of(a.get("family"));
        out.push(ApiAuthor {
            text: family.clone(),
            family,
            given: text_of(a.get("given")),
            orcid: a.get("ORCID").and_then(Value::as_str).and_then(bare_orcid),
            affiliation: names.join("; "),
        });
    }
    out
}

/// True when the API author text (a family name, or a whole display name) ends with the card's
/// surname (both folded: diacritics, case, spaces and punctuation ignored).
fn surname_matches(card_name: &str, api_text: &str) -> bool {
    let wanted = fold(&card_surname(card_name));
    !wanted.is_empty() && fold(api_text).ends_with(&wanted)
}

/// authors.py `match_authors`: for each card author, the API author at the same position when
/// the surname agrees, else the one API author whose surname matches; None otherwise.
pub fn match_authors(card_names: &[String], api_texts: &[String]) -> Vec<Option<usize>> {
    card_names
        .iter()
        .enumerate()
        .map(|(i, name)| {
            if api_texts.get(i).is_some_and(|t| surname_matches(name, t)) {
                return Some(i);
            }
            let found: Vec<usize> = (0..api_texts.len()).filter(|&j| surname_matches(name, &api_texts[j])).collect();
            (found.len() == 1).then(|| found[0])
        })
        .collect()
}

/// authors.py `_full_name`: `Family, Given` from Crossref (unless its text is garbled), else the
/// OpenAlex display name split at the card's surname; with its source.
fn full_name(card_name: &str, cr: Option<&ApiAuthor>, oa: Option<&ApiAuthor>) -> Option<(String, &'static str)> {
    if let Some(c) = cr {
        if !c.family.is_empty() && !c.given.is_empty() && !format!("{}{}", c.family, c.given).contains('\u{fffd}') {
            return Some((format!("{}, {}", c.family, c.given), "crossref"));
        }
    }
    let o = oa.filter(|o| !o.text.is_empty())?;
    let text: Vec<char> = normalise(&o.text).chars().collect();
    let sur = card_surname(card_name);
    let n = sur.chars().count();
    let whole: String = text.iter().collect();
    if text.len() > n && casefold(&whole).ends_with(&casefold(&sur)) {
        let cut = text.len() - n;
        let given = pytext::strip(&text[..cut].iter().collect::<String>()).to_string();
        if !given.is_empty() {
            return Some((format!("{}, {given}", text[cut..].iter().collect::<String>()), "openalex"));
        }
    }
    None
}

/// authors.py `_year`: the digits of the card's year as a number (0 when none).
fn year(fm: &merlit_core::frontmatter::Frontmatter) -> u128 {
    let digits: String = py_get(fm, "year").chars().filter(char::is_ascii_digit).collect();
    if digits.is_empty() {
        0
    } else {
        digits.parse().unwrap_or(u128::MAX)
    }
}

/// authors.py `_clean_doi`: the DOI without a `https://doi.org/` or `doi:` prefix; "" for a value
/// that is only a comment.
fn clean_doi(fm: &merlit_core::frontmatter::Frontmatter) -> String {
    let raw = match fm.get("doi") {
        Some(v) if v.truthy() => v.py_str(),
        _ => String::new(),
    };
    let s = pytext::strip(&raw);
    let prefixes = ["https://dx.doi.org/", "http://dx.doi.org/", "https://doi.org/", "http://doi.org/", "doi:"];
    let doi = prefixes
        .iter()
        .find(|p| s.get(..p.len()).is_some_and(|head| head.eq_ignore_ascii_case(p)))
        .map_or(s, |p| &s[p.len()..]);
    if doi.starts_with('#') {
        String::new()
    } else {
        doi.to_string()
    }
}

/// `text` with every secret (longest first) replaced by `***`.
fn redact(text: &str, secrets: &[String]) -> String {
    let mut values: Vec<&String> = secrets.iter().filter(|v| !v.is_empty()).collect();
    values.sort_by_key(|v| std::cmp::Reverse(v.len()));
    values.iter().fold(text.to_string(), |t, v| t.replace(v.as_str(), crate::apikeys::MASK))
}

/// What a fetch reaches: OpenAlex (a transport, its API root, the key or "") and the Crossref client.
pub struct Services<'a> {
    pub openalex: &'a dyn Transport,
    pub openalex_root: &'a str,
    pub openalex_key: &'a str,
    pub crossref: &'a mut crossref::Client,
}

impl Services<'_> {
    /// The OpenAlex work of a DOI; Err is the message authors.py gave its exception
    /// (`HTTPError: HTTP Error 404: Not Found`, ...).
    fn openalex_work(&self, doi: &str) -> Result<Value, String> {
        let mut url = format!("{}/works/doi:{}", self.openalex_root, net::quote(doi, "/()"));
        if !self.openalex_key.is_empty() {
            url.push_str(&format!("?api_key={}", net::quote(self.openalex_key, "")));
        }
        let request = Request {
            url,
            headers: vec![("User-Agent".into(), USER_AGENT.into()), ("Accept".into(), "application/json".into())],
        };
        let response = self.openalex.get(&request, TIMEOUT).map_err(|e| format!("URLError: <urlopen error {e}>"))?;
        if !response.ok() {
            return Err(format!("HTTPError: HTTP Error {}: {}", response.status, response.reason));
        }
        String::from_utf8(response.body)
            .map_err(|e| e.to_string())
            .and_then(|t| Value::parse(&t))
            .map_err(|e| format!("JSONDecodeError: {e}"))
    }
}

/// One proposal: a value for a field of an author's entry.
#[derive(Debug, Clone, PartialEq)]
pub struct Proposal {
    pub name: String,
    pub field: &'static str,
    pub current: Option<String>,
    pub proposed: String,
    pub source: &'static str,
    pub paper: String,
}

/// One ORCID of a conflict, with the papers that give it.
#[derive(Debug, Clone, PartialEq)]
pub struct OrcidSlot {
    pub orcid: String,
    pub source: &'static str,
    pub papers: Vec<String>,
}

/// What a fetch proposes; it writes nothing.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Fetched {
    pub proposals: Vec<Proposal>,
    /// (name, its different ORCIDs sorted by ORCID).
    pub conflicts: Vec<(String, Vec<OrcidSlot>)>,
    /// (doi, message), one per failed request.
    pub errors: Vec<(String, String)>,
}

impl Fetched {
    /// `{"proposals", "conflicts", "errors"}` as authors.py returned it.
    pub fn to_value(&self) -> Value {
        let opt = |v: &Option<String>| v.as_deref().map_or(Value::Null, Value::str);
        let proposals = self
            .proposals
            .iter()
            .map(|p| {
                Value::obj([
                    ("name", Value::str(&p.name)),
                    ("field", Value::str(p.field)),
                    ("current", opt(&p.current)),
                    ("proposed", Value::str(&p.proposed)),
                    ("source", Value::str(p.source)),
                    ("paper", Value::str(&p.paper)),
                ])
            })
            .collect();
        let conflicts = self
            .conflicts
            .iter()
            .map(|(name, slots)| {
                let orcids = slots
                    .iter()
                    .map(|s| {
                        Value::obj([
                            ("orcid", Value::str(&s.orcid)),
                            ("source", Value::str(s.source)),
                            ("papers", Value::Arr(s.papers.iter().map(Value::str).collect())),
                        ])
                    })
                    .collect();
                Value::obj([("name", Value::str(name)), ("orcids", Value::Arr(orcids))])
            })
            .collect();
        let errors = self
            .errors
            .iter()
            .map(|(doi, m)| Value::obj([("doi", Value::str(doi)), ("message", Value::str(m))]))
            .collect();
        Value::obj([
            ("proposals", Value::Arr(proposals)),
            ("conflicts", Value::Arr(conflicts)),
            ("errors", Value::Arr(errors)),
        ])
    }

    /// authors.py `fetch_text`: one line per proposal, conflict and error, then the counts.
    pub fn text(&self) -> String {
        let repr = |v: &Option<String>| v.as_deref().map_or("None".to_string(), repr_str);
        let mut lines = vec![];
        for p in &self.proposals {
            lines.push(format!(
                "{}: {} {} -> {} ({}, {})",
                p.name,
                p.field,
                repr(&p.current),
                repr_str(&p.proposed),
                p.source,
                p.paper
            ));
        }
        for (name, slots) in &self.conflicts {
            let parts: Vec<String> =
                slots.iter().map(|s| format!("{} ({}: {})", s.orcid, s.source, s.papers.join(", "))).collect();
            lines.push(format!("{name}: CONFLICT {}", parts.join("; ")));
        }
        for (doi, m) in &self.errors {
            lines.push(format!("ERROR {doi}: {m}"));
        }
        lines.push(format!(
            "{} proposal(s), {} conflict(s), {} error(s)",
            self.proposals.len(),
            self.conflicts.len(),
            self.errors.len()
        ));
        lines.join("\n")
    }
}

/// What one paper says about one card author.
struct Observation {
    key: String,
    year: u128,
    oa: Option<ApiAuthor>,
    cr: Option<ApiAuthor>,
    full: Option<(String, &'static str)>,
}

/// authors.py `fetch_details`: proposals for authors.toml from OpenAlex and Crossref; writes
/// nothing. Err (`<path>: <reason>`) when authors.toml or a card cannot be read.
///
/// `author`: only this card name (whitespace collapsed). A card with no DOI is skipped. Card
/// authors are matched to API authors by position (checked by folded surname), else by a unique
/// surname match; unmatched ones are skipped. Proposals: the ORCID (Crossref's wins over
/// OpenAlex's on a paper), the affiliation (from the most recent paper that gives one, OpenAlex's
/// first) and the full name (only when authors.toml has none); a value equal to the current one is
/// not proposed; never an e-mail. Different ORCIDs for one name on different papers are a
/// conflict, and that name gets no ORCID proposal. A failed request is listed in `errors` and the
/// run goes on.
pub fn fetch_details(root: &Path, author: Option<&str>, services: &mut Services<'_>) -> Result<Fetched, String> {
    let details = read_details(root, false)?;
    let mut bib_full: BTreeMap<String, String> = BTreeMap::new();
    for (_, _, row) in authors::card_authors(&crate::source::DiskSource::new(root)) {
        for (name, full) in row {
            if let Some(full) = full {
                bib_full.entry(name).or_insert(full);
            }
        }
    }
    let wanted = author.filter(|a| !a.is_empty()).map(normalise);
    let oa_key = services.openalex_key.to_string();
    let secrets = [oa_key.clone(), net::quote(&oa_key, "")];
    let mut errors: Vec<(String, String)> = vec![];
    let mut seen: BTreeMap<String, Vec<Observation>> = BTreeMap::new();
    for card in crate::build::load_cards(root)? {
        let fm = &card.fm;
        let names: Vec<String> = match fm.get("authors") {
            Some(FmValue::List(items)) => items.iter().map(|n| normalise(n)).collect(),
            Some(v) if v.truthy() => continue,
            _ => vec![],
        };
        let doi = clean_doi(fm);
        if doi.is_empty() {
            continue;
        }
        if wanted.as_ref().is_some_and(|w| !names.contains(w)) {
            continue;
        }
        let oa_doc = match services.openalex_work(&doi) {
            Ok(d) => Some(d),
            Err(e) => {
                errors.push((doi.clone(), redact(&format!("OpenAlex: {e}"), &secrets)));
                None
            }
        };
        let cr_doc = match services.crossref.work(&doi, true) {
            Ok(m) => Some(m),
            Err(e) => {
                let kind = match e.kind {
                    ErrorKind::NotFound => "NotFound",
                    ErrorKind::RateLimited => "RateLimited",
                    ErrorKind::Other => "CrossrefError",
                };
                let message = services.crossref.redact(&format!("Crossref: {kind}: {}", e.message));
                errors.push((doi.clone(), redact(&message, &secrets)));
                None
            }
        };
        let oa = openalex_authors(oa_doc.as_ref());
        let cr = crossref_authors(cr_doc.as_ref());
        let oa_map = match_authors(&names, &oa.iter().map(|a| a.text.clone()).collect::<Vec<_>>());
        let cr_map = match_authors(&names, &cr.iter().map(|a| a.text.clone()).collect::<Vec<_>>());
        for (i, name) in names.iter().enumerate() {
            if wanted.as_ref().is_some_and(|w| w != name) {
                continue;
            }
            let o = oa_map[i].map(|j| oa[j].clone());
            let c = cr_map[i].map(|j| cr[j].clone());
            if o.is_some() || c.is_some() {
                let full = full_name(name, c.as_ref(), o.as_ref());
                seen.entry(name.clone()).or_default().push(Observation {
                    key: card.key(),
                    year: year(fm),
                    oa: o,
                    cr: c,
                    full,
                });
            }
        }
    }
    let mut out = Fetched { errors, ..Fetched::default() };
    for (name, mut obs) in seen {
        // most recent first (a stable sort: equal ones keep their order, as Python's reverse=True)
        obs.sort_by(|a, b| (b.year, &b.key).cmp(&(a.year, &a.key)));
        let entry = details.get(&name).cloned().unwrap_or_default();
        let current = |v: &str| (!v.is_empty()).then(|| v.to_string());
        // ORCID: on each paper Crossref's wins; different ORCIDs on different papers are a conflict.
        let mut slots: Vec<OrcidSlot> = vec![];
        for o in &obs {
            let (orcid, source) =
                match (o.cr.as_ref().and_then(|c| c.orcid.clone()), o.oa.as_ref().and_then(|a| a.orcid.clone())) {
                    (Some(c), _) => (c, "crossref"),
                    (None, Some(a)) => (a, "openalex"),
                    _ => continue,
                };
            let at = match slots.iter().position(|s| s.orcid == orcid) {
                Some(at) => at,
                None => {
                    slots.push(OrcidSlot { orcid, source, papers: vec![] });
                    slots.len() - 1
                }
            };
            slots[at].papers.push(o.key.clone());
            if source == "crossref" {
                slots[at].source = "crossref";
            }
        }
        if slots.len() > 1 {
            slots.sort_by(|a, b| a.orcid.cmp(&b.orcid));
            out.conflicts.push((name.clone(), slots));
        } else if let Some(slot) = slots.into_iter().next() {
            if slot.orcid != entry.orcid {
                out.proposals.push(Proposal {
                    name: name.clone(),
                    field: "orcid",
                    current: current(&entry.orcid),
                    proposed: slot.orcid,
                    source: slot.source,
                    paper: slot.papers[0].clone(),
                });
            }
        }
        // Affiliation: the most recent paper that gives one.
        for o in &obs {
            let (text, source) = match (&o.oa, &o.cr) {
                (Some(a), _) if !a.affiliation.is_empty() => (a.affiliation.clone(), "openalex"),
                (_, Some(c)) if !c.affiliation.is_empty() => (c.affiliation.clone(), "crossref"),
                _ => continue,
            };
            if text != entry.affiliation {
                out.proposals.push(Proposal {
                    name: name.clone(),
                    field: "affiliation",
                    current: current(&entry.affiliation),
                    proposed: text,
                    source,
                    paper: o.key.clone(),
                });
            }
            break;
        }
        // Full name: only when authors.toml has none (and the bib does not already give this one).
        if entry.full_name.is_empty() {
            if let Some(o) = obs.iter().find(|o| o.full.is_some()) {
                let (text, source) = o.full.clone().expect("found");
                let bib = bib_full.get(&name).cloned();
                if Some(&text) != bib.as_ref() {
                    out.proposals.push(Proposal {
                        name: name.clone(),
                        field: "full_name",
                        current: bib,
                        proposed: text,
                        source,
                        paper: o.key.clone(),
                    });
                }
            }
        }
    }
    Ok(out)
}

/// `authors fetch`: warnings and notes on `err`, the proposals on `out` (JSON with `json`); exit 0,
/// or 1 (`ERROR ...` on `out`) when authors.toml or a card cannot be read. `ctx` gives the keys, the
/// network and the Crossref access (its `cache` is `--no-cache`'s opposite); `openalex_root` the
/// OpenAlex API root.
pub fn run_fetch(
    root: &Path,
    author: Option<&str>,
    json: bool,
    ctx: &crossref::Context,
    openalex_root: &str,
    out: &mut dyn Write,
    err: &mut dyn Write,
) -> u8 {
    let (oa_key, _) = ctx.keys.lookup("openalex").unwrap_or_default();
    if oa_key.is_empty() {
        let _ = writeln!(err, "{OPENALEX_WARNING}");
    }
    let notes = Arc::new(Mutex::new(Vec::<String>::new()));
    let sink = notes.clone();
    let mut client = ctx.client(Box::new(move |m| sink.lock().unwrap_or_else(|e| e.into_inner()).push(m)));
    let flush = |err: &mut dyn Write| {
        for m in notes.lock().unwrap_or_else(|e| e.into_inner()).drain(..) {
            let _ = writeln!(err, "{m}");
        }
    };
    flush(err);
    if client.mode() == Mode::Public {
        let _ = writeln!(err, "{CROSSREF_PUBLIC_NOTE}");
    }
    let transport = ctx.transport.clone();
    let mut services =
        Services { openalex: transport.as_ref(), openalex_root, openalex_key: &oa_key, crossref: &mut client };
    let result = fetch_details(root, author, &mut services);
    flush(err);
    match result {
        Ok(r) => {
            let _ = writeln!(out, "{}", if json { r.to_value().dumps_indent() } else { r.text() });
            0
        }
        Err(e) => {
            let _ = writeln!(out, "ERROR {e}");
            1
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn names(v: &[&str]) -> Vec<String> {
        v.iter().map(|s| s.to_string()).collect()
    }

    // test_authors_fetch.py test_match_by_position_checked_by_folded_surname
    #[test]
    fn match_by_position_checked_by_folded_surname() {
        assert_eq!(
            match_authors(&names(&["Müller K.", "da Silva G."]), &names(&["Klaus Muller", "Gabriel da Silva"])),
            [Some(0), Some(1)]
        );
    }

    // test_unique_surname_match_when_the_order_differs
    #[test]
    fn unique_surname_match_when_the_order_differs() {
        assert_eq!(
            match_authors(&names(&["Cui J.", "Gao P."]), &names(&["Pin Gao", "Junkui Cui"])),
            [Some(1), Some(0)]
        );
    }

    // test_ambiguous_or_missing_surnames_are_skipped
    #[test]
    fn ambiguous_or_missing_surnames_are_skipped() {
        assert_eq!(match_authors(&names(&["Li A.", "Zed Z."]), &names(&["Ann Li", "Bo Li", "Xu Y"])), [Some(0), None]);
        assert_eq!(match_authors(&names(&["Li C."]), &names(&["Xu Y", "Ann Li", "Bo Li"])), [None]);
    }

    #[test]
    fn full_names_from_crossref_else_openalex() {
        let cr = ApiAuthor { family: "Cui".into(), given: "Jun\u{fffd}kui".into(), ..ApiAuthor::default() };
        let oa = ApiAuthor { text: "Junkui   Cui".into(), ..ApiAuthor::default() };
        assert_eq!(full_name("Cui J.", Some(&cr), Some(&oa)), Some(("Cui, Junkui".into(), "openalex")));
        let cr = ApiAuthor { family: "Cui".into(), given: "Junkui".into(), ..ApiAuthor::default() };
        assert_eq!(full_name("Cui J.", Some(&cr), None), Some(("Cui, Junkui".into(), "crossref")));
        // the display name keeps its own case for the surname; a name that is only the surname gives none
        let oa = ApiAuthor { text: "Gabriel DA SILVA".into(), ..ApiAuthor::default() };
        assert_eq!(full_name("da Silva G.", None, Some(&oa)), Some(("DA SILVA, Gabriel".into(), "openalex")));
        assert_eq!(full_name("Cui J.", None, Some(&ApiAuthor { text: "Cui".into(), ..ApiAuthor::default() })), None);
    }

    #[test]
    fn dois_lose_their_prefix_and_a_comment_is_none() {
        let fm = |d: &str| merlit_core::frontmatter::parse_check(&format!("---\ndoi: {d}\n---\n")).unwrap();
        assert_eq!(clean_doi(&fm("HTTPS://DX.DOI.ORG/10.1/x")), "10.1/x");
        assert_eq!(clean_doi(&fm("doi:10.1/x")), "10.1/x");
        assert_eq!(clean_doi(&fm("   # none")), "");
        assert_eq!(clean_doi(&fm("")), "");
        assert_eq!(redact("a k+1 k%2B1", &["k+1".into(), "k%2B1".into(), String::new()]), "a *** ***");
    }
}
