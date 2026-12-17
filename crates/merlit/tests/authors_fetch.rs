//! `merlit authors fetch|dump|validate`, ported from tests/test_authors_fetch.py: proposals from
//! OpenAlex and Crossref with recorded JSON (tests/fixture/api) and a fake transport keyed by URL;
//! never the network or the real keyring. The binary runs against local mock servers.
//!
//! Python test → Rust test: each `test_<name>` of test_authors_fetch.py is `<name>` here, except
//! the three `match_authors` tests (unit tests in crates/cli/src/authors.rs, same names),
//! `test_fetch_main_rejects_bad_arguments` (`the_binary_refuses_bad_arguments_with_exit_2`),
//! `test_validate_without_arguments_still_works` (`validate_counts_the_authors`),
//! `test_fetch_main_*` (`fetch_command_*`) and `test_the_default_crossref_client_is_the_shared_one`
//! (`the_binary_fetches_from_the_mock_servers_with_the_shared_client`). New: the `dump` and
//! `validate` command tests.

mod mock_http;

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::process::{Command as Process, Output, Stdio};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use merlit_cli::apikeys::{spec, FileVault, Keys, Vault};
use merlit_cli::authors::{self, Fetched, Services};
use merlit_cli::crossref::{self, Access, Client, Context, Mode};
use merlit_cli::net::{Request, Response, Transport};
use merlit_cli::openalex;
use mock_http::{canned, serve, FakeClock};
use serde_json::{json, Value};

const OA: &str = "https://api.openalex.org/works/doi:";
const CR: &str = "https://api.crossref.org/works/";
const ORCID_A: &str = "0000-0002-1825-0097"; // the ORCID documentation's example
const ORCID_B: &str = "0000-0001-9926-3094";
const ORCID_C: &str = "0000-0002-9243-6842";
const CHAPPUIS_DOI: &str = "10.1038/s41598-024-76769-0";
const MACHINE: &str = "TESTPC";

fn tmp(name: &str) -> PathBuf {
    let d = std::env::temp_dir().join(format!("merlit-authors-{name}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&d);
    std::fs::create_dir_all(d.join("papers")).unwrap();
    std::fs::write(d.join("tags.toml"), "[tags]\nflash = \"x\"\n").unwrap();
    d
}

fn repo() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../..")
}

fn recorded(name: &str) -> String {
    std::fs::read_to_string(repo().join("tests/fixture/api").join(name)).unwrap()
}

fn card(root: &Path, folder: &str, key: &str, year: u32, doi: &str, names: &[&str]) {
    let d = root.join("papers").join(folder);
    std::fs::create_dir_all(&d).unwrap();
    std::fs::write(
        d.join("card.md"),
        format!("---\nkey: {key}\ntitle: T {key}\nauthors: [{}]\nyear: {year}\ndoi: {doi}\n---\n", names.join(", ")),
    )
    .unwrap();
}

fn oa_author(name: &str, orcid: Option<&str>, insts: &[(&str, Option<&str>)], raw: &[&str]) -> Value {
    json!({
        "author": { "display_name": name, "orcid": orcid.map(|o| format!("https://orcid.org/{o}")) },
        "institutions": insts.iter().map(|(n, cc)| json!({ "display_name": n, "country_code": cc })).collect::<Vec<_>>(),
        "raw_affiliation_strings": raw,
    })
}

fn oa(name: &str, orcid: Option<&str>) -> Value {
    oa_author(name, orcid, &[], &[])
}

fn cr_author(family: &str, given: &str, orcid: Option<&str>, affiliation: &[&str]) -> Value {
    let mut a = json!({ "family": family, "given": given, "affiliation": affiliation.iter().map(|n| json!({ "name": n })).collect::<Vec<_>>() });
    if let Some(o) = orcid {
        a["ORCID"] = json!(format!("http://orcid.org/{o}"));
    }
    a
}

fn cr(family: &str, given: &str, orcid: Option<&str>) -> Value {
    cr_author(family, given, orcid, &[])
}

/// Serves documents by URL (its query string ignored); any other URL is an HTTP 404. With `fail`,
/// every request is a network failure whose text holds the URL and the headers. Records requests.
#[derive(Default)]
struct Docs {
    docs: Mutex<HashMap<String, String>>,
    seen: Mutex<Vec<Request>>,
    fail: bool,
    /// Answer a request carrying the Crossref key with a 401.
    reject_key: bool,
}

impl Docs {
    fn new() -> Arc<Docs> {
        Arc::new(Docs::default())
    }
    fn add(&self, url: String, body: String) {
        self.docs.lock().unwrap().insert(url, body);
    }
    fn remove(&self, url: &str) {
        self.docs.lock().unwrap().remove(url);
    }
    fn urls(&self) -> Vec<String> {
        self.seen.lock().unwrap().iter().map(|r| r.url.clone()).collect()
    }
    fn header(&self, i: usize, name: &str) -> Option<String> {
        self.seen.lock().unwrap()[i].headers.iter().find(|(k, _)| k.eq_ignore_ascii_case(name)).map(|(_, v)| v.clone())
    }
}

impl Transport for Docs {
    fn get(&self, request: &Request, _timeout: Duration) -> Result<Response, String> {
        self.seen.lock().unwrap().push(request.clone());
        if self.fail {
            return Err(format!("HTTP Error 403: Forbidden for {} {:?}", request.url, request.headers));
        }
        let answer = |status: u16, reason: &str, body: &str| Response {
            status,
            reason: reason.into(),
            headers: vec![],
            body: body.as_bytes().to_vec(),
        };
        if self.reject_key && request.headers.iter().any(|(k, _)| k.eq_ignore_ascii_case("crossref-api-key")) {
            return Ok(answer(401, "Unauthorized", ""));
        }
        let bare = request.url.split('?').next().unwrap_or_default();
        Ok(match self.docs.lock().unwrap().get(bare) {
            Some(body) => answer(200, "OK", body),
            None => answer(404, "Not Found", ""),
        })
    }
}

/// The documents of one paper (card `folder`) on both services.
#[allow(clippy::too_many_arguments)]
fn one_paper(
    root: &Path,
    docs: &Docs,
    oa_authors: Vec<Value>,
    cr_authors: Vec<Value>,
    names: &[&str],
    doi: &str,
    key: &str,
    year: u32,
    folder: &str,
) {
    card(root, folder, key, year, doi, names);
    docs.add(format!("{OA}{doi}"), json!({ "authorships": oa_authors }).to_string());
    docs.add(format!("{CR}{doi}"), json!({ "message": { "author": cr_authors } }).to_string());
}

fn cui(root: &Path, docs: &Docs, oa_authors: Vec<Value>, cr_authors: Vec<Value>) {
    one_paper(root, docs, oa_authors, cr_authors, &["Cui J."], "10.1/x", "Cui_2020", 2020, "p");
}

fn chappuis(root: &Path) -> Arc<Docs> {
    card(
        root,
        "2024_Chappuis",
        "Chappuis_2024",
        2024,
        CHAPPUIS_DOI,
        &["Chappuis F.", "Tran H. N.", "Jorge P. G.", "Zein S. A."],
    );
    let docs = Docs::new();
    docs.add(format!("{OA}{CHAPPUIS_DOI}"), recorded("openalex_chappuis.json"));
    docs.add(format!("{CR}{CHAPPUIS_DOI}"), recorded("crossref_chappuis.json"));
    docs
}

type Warnings = Arc<Mutex<Vec<String>>>;

/// A Crossref client over `docs` (no cache, a fake clock) with `config`; its warnings are collected.
fn client(docs: &Arc<Docs>, config: Access) -> (Client, Warnings) {
    let w: Warnings = Arc::default();
    let sink = w.clone();
    let c = Client::new(
        Path::new("."),
        config,
        false,
        docs.clone(),
        FakeClock::new(),
        Box::new(move |m| sink.lock().unwrap().push(m)),
    );
    (c, w)
}

fn public() -> Access {
    Access::new("", None, "", None)
}

fn plus() -> Access {
    Access::new("cr-key-2", Some("keyring"), "me+x@example.org", Some("settings"))
}

fn polite() -> Access {
    Access::new("", None, "me+x@example.org", Some("settings"))
}

/// fetch_details with `docs` serving OpenAlex (key `oa_key`) and, through a real client, Crossref.
fn fetch_with(root: &Path, author: Option<&str>, docs: &Arc<Docs>, oa_key: &str, config: Access) -> Value {
    let (mut c, _) = client(docs, config);
    let mut services =
        Services { openalex: docs.as_ref(), openalex_root: openalex::API_ROOT, openalex_key: oa_key, crossref: &mut c };
    let r: Fetched = authors::fetch_details(root, author, &mut services).unwrap();
    r.to_value().to_serde()
}

fn fetch(root: &Path, docs: &Arc<Docs>) -> Value {
    fetch_with(root, None, docs, "", public())
}

fn by_field(result: &Value, name: &str, field: &str) -> Option<Value> {
    let found: Vec<&Value> =
        result["proposals"].as_array().unwrap().iter().filter(|p| p["name"] == name && p["field"] == field).collect();
    assert!(found.len() <= 1);
    found.first().map(|v| (*v).clone())
}

fn names(result: &Value) -> Vec<String> {
    result["proposals"].as_array().unwrap().iter().map(|p| p["name"].as_str().unwrap().to_string()).collect()
}

// ---- recorded OpenAlex / Crossref documents ----

// scenario: authors/Proposals carry their source
#[test]
fn recorded_documents_give_orcid_and_affiliation() {
    let root = tmp("recorded");
    let docs = chappuis(&root);
    let result = fetch_with(&root, Some("Chappuis F."), &docs, "", public());
    assert_eq!((&result["conflicts"], &result["errors"]), (&json!([]), &json!([])));
    let orcid = by_field(&result, "Chappuis F.", "orcid").unwrap();
    assert_eq!(orcid["proposed"], ORCID_B);
    assert_eq!(
        (&orcid["source"], &orcid["paper"], &orcid["current"]),
        (&json!("openalex"), &json!("Chappuis_2024"), &Value::Null)
    );
    let aff = by_field(&result, "Chappuis F.", "affiliation").unwrap();
    let text = aff["proposed"].as_str().unwrap();
    assert!(
        text.starts_with("Centre Hospitalier Universitaire Vaudois, CH; ") && text.matches("; ").count() >= 1,
        "{text}"
    );
    assert_eq!(aff["source"], "openalex");
    assert_eq!(by_field(&result, "Chappuis F.", "full_name").unwrap()["proposed"], "Chappuis, Flore");
    assert!(names(&result).iter().all(|n| n == "Chappuis F."));
}

// scenario: authors/Fetch writes no file and proposes no e-mail
#[test]
fn only_dois_urls_are_requested() {
    let root = tmp("urls");
    let docs = chappuis(&root);
    let result = fetch(&root, &docs);
    assert_eq!(docs.urls(), [format!("{OA}{CHAPPUIS_DOI}"), format!("{CR}{CHAPPUIS_DOI}")]);
    // every card author with a match gets a proposal when no --author is given
    let got = names(&result);
    for n in ["Chappuis F.", "Tran H. N.", "Zein S. A."] {
        assert!(got.iter().any(|g| g == n), "{n}");
    }
}

// scenario: authors/Fetch writes no file and proposes no e-mail
#[test]
fn no_email_is_ever_proposed() {
    let root = tmp("noemail");
    let result = fetch(&root, &chappuis(&root));
    assert!(result["proposals"].as_array().unwrap().iter().all(|p| p["field"] != "email"));
}

// ---- ORCID: Crossref wins, equal values are not proposed, conflicts ----

// scenario: authors/Crossref ORCID wins
#[test]
fn crossref_orcid_wins_over_openalex() {
    let (root, docs) = (tmp("crwins"), Docs::new());
    cui(&root, &docs, vec![oa("Junkui Cui", Some(ORCID_B))], vec![cr("Cui", "Junkui", Some(ORCID_A))]);
    let result = fetch(&root, &docs);
    let p = by_field(&result, "Cui J.", "orcid").unwrap();
    assert_eq!((&p["proposed"], &p["source"]), (&json!(ORCID_A), &json!("crossref")));
    assert_eq!(result["conflicts"], json!([]));
}

// scenario: authors/Crossref ORCID wins
#[test]
fn openalex_orcid_used_when_crossref_has_none() {
    let (root, docs) = (tmp("oaorcid"), Docs::new());
    cui(&root, &docs, vec![oa("Junkui Cui", Some(ORCID_B))], vec![cr("Cui", "Junkui", None)]);
    let p = by_field(&fetch(&root, &docs), "Cui J.", "orcid").unwrap();
    assert_eq!((&p["proposed"], &p["source"]), (&json!(ORCID_B), &json!("openalex")));
}

// scenario: authors/Invalid ORCID is ignored
#[test]
fn invalid_orcid_is_ignored() {
    let (root, docs) = (tmp("badorcid"), Docs::new());
    cui(&root, &docs, vec![oa("Junkui Cui", Some("0000-0002-1825-0098"))], vec![cr("Cui", "Junkui", None)]);
    assert_eq!(by_field(&fetch(&root, &docs), "Cui J.", "orcid"), None);
}

// scenario: authors/Value already held is not proposed
#[test]
fn a_field_equal_to_the_current_value_is_not_proposed() {
    let (root, docs) = (tmp("equal"), Docs::new());
    cui(
        &root,
        &docs,
        vec![oa_author("Junkui Cui", Some(ORCID_A), &[("Univ X", Some("FR"))], &[])],
        vec![cr("Cui", "Junkui", None)],
    );
    std::fs::write(
        root.join("authors.toml"),
        format!("[\"Cui J.\"]\nfull_name = \"Cui, Junkui\"\norcid = \"{ORCID_A}\"\naffiliation = \"Univ X, FR\"\n"),
    )
    .unwrap();
    assert_eq!(fetch(&root, &docs)["proposals"], json!([]));
}

// scenario: authors/Value already held is not proposed
#[test]
fn a_different_current_value_is_shown_as_current() {
    let (root, docs) = (tmp("current"), Docs::new());
    cui(
        &root,
        &docs,
        vec![oa_author("Junkui Cui", Some(ORCID_A), &[("Univ X", Some("FR"))], &[])],
        vec![cr("Cui", "Junkui", None)],
    );
    std::fs::write(root.join("authors.toml"), "[\"Cui J.\"]\naffiliation = \"Old Univ\"\n").unwrap();
    let p = by_field(&fetch(&root, &docs), "Cui J.", "affiliation").unwrap();
    assert_eq!((&p["current"], &p["proposed"]), (&json!("Old Univ"), &json!("Univ X, FR")));
}

// scenario: authors/Different ORCIDs are a conflict
#[test]
fn different_orcids_on_two_papers_are_a_conflict() {
    let (root, docs) = (tmp("conflict"), Docs::new());
    one_paper(
        &root,
        &docs,
        vec![oa("Junkui Cui", Some(ORCID_A))],
        vec![cr("Cui", "Junkui", None)],
        &["Cui J."],
        "10.1/x",
        "Cui_2020",
        2020,
        "a",
    );
    one_paper(
        &root,
        &docs,
        vec![oa("Junkui Cui", Some(ORCID_B))],
        vec![cr("Cui", "Junkui", Some(ORCID_C))],
        &["Cui J."],
        "10.1/y",
        "Cui_2021",
        2021,
        "b",
    );
    let result = fetch(&root, &docs);
    assert_eq!(by_field(&result, "Cui J.", "orcid"), None);
    assert_eq!(
        result["conflicts"],
        json!([{ "name": "Cui J.", "orcids": [
            { "orcid": ORCID_A, "source": "openalex", "papers": ["Cui_2020"] },
            { "orcid": ORCID_C, "source": "crossref", "papers": ["Cui_2021"] }] }])
    );
}

// scenario: authors/Different ORCIDs are a conflict
#[test]
fn the_same_orcid_on_two_papers_is_no_conflict() {
    let (root, docs) = (tmp("sameorcid"), Docs::new());
    one_paper(
        &root,
        &docs,
        vec![oa("Junkui Cui", Some(ORCID_A))],
        vec![cr("Cui", "Junkui", None)],
        &["Cui J."],
        "10.1/x",
        "Cui_2020",
        2020,
        "a",
    );
    one_paper(
        &root,
        &docs,
        vec![oa("Junkui Cui", None)],
        vec![cr("Cui", "Junkui", Some(ORCID_A))],
        &["Cui J."],
        "10.1/y",
        "Cui_2021",
        2021,
        "b",
    );
    let result = fetch(&root, &docs);
    assert_eq!(result["conflicts"], json!([]));
    assert_eq!(by_field(&result, "Cui J.", "orcid").unwrap()["source"], "crossref");
}

// ---- affiliation ----

// scenario: authors/Affiliation comes from the most recent paper
#[test]
fn affiliation_comes_from_the_most_recent_paper() {
    let (root, docs) = (tmp("recent"), Docs::new());
    one_paper(
        &root,
        &docs,
        vec![oa_author("Junkui Cui", None, &[("Old Univ", Some("CN"))], &[])],
        vec![],
        &["Cui J."],
        "10.1/x",
        "Cui_2019",
        2019,
        "a",
    );
    let insts = [("New Univ", Some("FR")), ("Lab Y", Some("FR"))];
    one_paper(
        &root,
        &docs,
        vec![oa_author("Junkui Cui", None, &insts, &[])],
        vec![],
        &["Cui J."],
        "10.1/y",
        "Cui_2022",
        2022,
        "b",
    );
    let p = by_field(&fetch(&root, &docs), "Cui J.", "affiliation").unwrap();
    assert_eq!((&p["proposed"], &p["paper"]), (&json!("New Univ, FR; Lab Y, FR"), &json!("Cui_2022")));
}

#[test]
fn same_year_ties_break_by_key() {
    let (root, docs) = (tmp("ties"), Docs::new());
    one_paper(
        &root,
        &docs,
        vec![oa_author("Junkui Cui", None, &[("Univ A", Some("CN"))], &[])],
        vec![],
        &["Cui J."],
        "10.1/x",
        "Cui_2020a",
        2020,
        "a",
    );
    one_paper(
        &root,
        &docs,
        vec![oa_author("Junkui Cui", None, &[("Univ B", Some("CN"))], &[])],
        vec![],
        &["Cui J."],
        "10.1/y",
        "Cui_2020b",
        2020,
        "b",
    );
    let p = by_field(&fetch(&root, &docs), "Cui J.", "affiliation").unwrap();
    assert_eq!((&p["proposed"], &p["paper"]), (&json!("Univ B, CN"), &json!("Cui_2020b")));
}

// scenario: authors/Affiliation comes from the most recent paper
#[test]
fn raw_affiliation_string_when_openalex_has_no_institution() {
    let (root, docs) = (tmp("raw"), Docs::new());
    cui(&root, &docs, vec![oa_author("Junkui Cui", None, &[], &["Dept of Water,   Some  City"])], vec![]);
    let p = by_field(&fetch(&root, &docs), "Cui J.", "affiliation").unwrap();
    assert_eq!((&p["proposed"], &p["source"]), (&json!("Dept of Water, Some City"), &json!("openalex")));
}

#[test]
fn institution_without_country_and_duplicates() {
    let (root, docs) = (tmp("nocountry"), Docs::new());
    cui(&root, &docs, vec![oa_author("Junkui Cui", None, &[("Univ X", None), ("Univ X", None)], &[])], vec![]);
    assert_eq!(by_field(&fetch(&root, &docs), "Cui J.", "affiliation").unwrap()["proposed"], "Univ X");
}

#[test]
fn a_paper_without_affiliation_falls_back_to_an_older_one() {
    let (root, docs) = (tmp("older"), Docs::new());
    one_paper(
        &root,
        &docs,
        vec![oa_author("Junkui Cui", None, &[("Old Univ", Some("CN"))], &[])],
        vec![],
        &["Cui J."],
        "10.1/x",
        "Cui_2019",
        2019,
        "a",
    );
    one_paper(&root, &docs, vec![oa("Junkui Cui", None)], vec![], &["Cui J."], "10.1/y", "Cui_2022", 2022, "b");
    assert_eq!(by_field(&fetch(&root, &docs), "Cui J.", "affiliation").unwrap()["paper"], "Cui_2019");
}

#[test]
fn crossref_affiliation_when_openalex_has_none() {
    let (root, docs) = (tmp("craff"), Docs::new());
    cui(
        &root,
        &docs,
        vec![oa("Junkui Cui", None)],
        vec![cr_author("Cui", "Junkui", None, &["Univ  Z", "Univ  Z", "Lab"])],
    );
    let p = by_field(&fetch(&root, &docs), "Cui J.", "affiliation").unwrap();
    assert_eq!((&p["proposed"], &p["source"]), (&json!("Univ Z; Lab"), &json!("crossref")));
}

// ---- full name ----

// scenario: authors/Full name is proposed only when none is held
#[test]
fn full_name_only_when_the_entry_has_none() {
    let (root, docs) = (tmp("fullname"), Docs::new());
    cui(&root, &docs, vec![oa("Junkui Cui", None)], vec![cr("Cui", "Junkui", None)]);
    assert_eq!(by_field(&fetch(&root, &docs), "Cui J.", "full_name").unwrap()["proposed"], "Cui, Junkui");
    std::fs::write(root.join("authors.toml"), "[\"Cui J.\"]\nfull_name = \"Cui, J.\"\n").unwrap();
    assert_eq!(by_field(&fetch(&root, &docs), "Cui J.", "full_name"), None);
}

// scenario: authors/Full name is proposed only when none is held
#[test]
fn full_name_falls_back_to_openalex_when_crossref_is_garbled() {
    let (root, docs) = (tmp("garbled"), Docs::new());
    cui(&root, &docs, vec![oa("Junkui Cui", None)], vec![cr("Cui", "Jun\u{fffd}kui", None)]);
    let p = by_field(&fetch(&root, &docs), "Cui J.", "full_name").unwrap();
    assert_eq!((&p["proposed"], &p["source"]), (&json!("Cui, Junkui"), &json!("openalex")));
}

#[test]
fn a_full_name_the_bib_already_gives_is_not_proposed_and_another_shows_it_as_current() {
    let (root, docs) = (tmp("bibfull"), Docs::new());
    cui(&root, &docs, vec![oa("Junkui Cui", None)], vec![cr("Cui", "Junkui", None)]);
    std::fs::write(root.join("library.bib"), "@article{Cui_2020, author = {Cui, Junkui}}\n").unwrap();
    assert_eq!(by_field(&fetch(&root, &docs), "Cui J.", "full_name"), None);
    std::fs::write(root.join("library.bib"), "@article{Cui_2020, author = {Cui, J. K.}}\n").unwrap();
    let p = by_field(&fetch(&root, &docs), "Cui J.", "full_name").unwrap();
    assert_eq!((&p["current"], &p["proposed"]), (&json!("Cui, J. K."), &json!("Cui, Junkui")));
}

// ---- matching ----

#[test]
fn unmatched_authors_get_no_proposal() {
    let (root, docs) = (tmp("unmatched"), Docs::new());
    one_paper(
        &root,
        &docs,
        vec![oa("Pin Gao", Some(ORCID_B)), oa("Junkui Cui", Some(ORCID_A))],
        vec![cr("Gao", "Pin", None), cr("Cui", "Junkui", None)],
        &["Cui J.", "Roe R."],
        "10.1/x",
        "Cui_2020",
        2020,
        "p",
    );
    let result = fetch(&root, &docs);
    assert!(names(&result).iter().all(|n| n == "Cui J.") && !names(&result).is_empty());
    assert_eq!(by_field(&result, "Cui J.", "orcid").unwrap()["proposed"], ORCID_A);
}

// ---- errors, skipped cards ----

// scenario: authors/Errors are listed and the run goes on
#[test]
fn errors_are_listed_and_do_not_stop_the_run() {
    let (root, docs) = (tmp("errors"), Docs::new());
    one_paper(
        &root,
        &docs,
        vec![oa("Junkui Cui", Some(ORCID_A))],
        vec![cr("Cui", "Junkui", None)],
        &["Cui J."],
        "10.1/x",
        "Cui_2020",
        2020,
        "a",
    );
    card(&root, "b", "Bad_2021", 2021, "10.9/missing", &["Bad B."]);
    let result = fetch(&root, &docs);
    assert_eq!(by_field(&result, "Cui J.", "orcid").unwrap()["proposed"], ORCID_A);
    let errors = result["errors"].as_array().unwrap();
    assert_eq!(
        errors.iter().map(|e| e["doi"].clone()).collect::<Vec<_>>(),
        [json!("10.9/missing"), json!("10.9/missing")]
    );
    assert_eq!(errors[0]["message"], "OpenAlex: HTTPError: HTTP Error 404: Not Found");
    assert!(
        errors[1]["message"].as_str().unwrap().starts_with("Crossref: NotFound: not on Crossref (HTTP 404)"),
        "{errors:?}"
    );
}

// scenario: authors/Errors are listed and the run goes on
#[test]
fn one_failing_api_still_uses_the_other() {
    let (root, docs) = (tmp("onefails"), Docs::new());
    cui(&root, &docs, vec![oa("Junkui Cui", Some(ORCID_A))], vec![cr("Cui", "Junkui", None)]);
    docs.remove(&format!("{OA}10.1/x"));
    let result = fetch(&root, &docs);
    let errors = result["errors"].as_array().unwrap();
    assert!(errors.len() == 1 && errors[0]["message"].as_str().unwrap().starts_with("OpenAlex"));
    assert_eq!(by_field(&result, "Cui J.", "full_name").unwrap()["proposed"], "Cui, Junkui");
}

// scenario: authors/Errors are listed and the run goes on
#[test]
fn a_card_without_doi_is_skipped() {
    let root = tmp("nodoi");
    card(&root, "a", "Gao_2020", 2020, "                                     # none", &["Gao R."]);
    card(&root, "b", "Gao_2021", 2021, "", &["Gao R."]);
    let docs = Docs::new();
    assert_eq!(fetch(&root, &docs), json!({ "proposals": [], "conflicts": [], "errors": [] }));
    assert!(docs.urls().is_empty());
}

#[test]
fn doi_is_url_quoted() {
    let (root, docs) = (tmp("quoted"), Docs::new());
    card(&root, "p", "Cui_2020", 2020, "10.1002/(SICI)1097<x>", &["Cui J."]);
    fetch(&root, &docs);
    assert_eq!(docs.urls()[0], format!("{OA}10.1002/(SICI)1097%3Cx%3E"));
}

#[test]
fn a_doi_url_prefix_is_dropped() {
    let (root, docs) = (tmp("prefix"), Docs::new());
    card(&root, "p", "Cui_2020", 2020, "HTTPS://dx.doi.org/10.1/x", &["Cui J."]);
    fetch(&root, &docs);
    assert_eq!(docs.urls(), [format!("{OA}10.1/x"), format!("{CR}10.1/x")]);
}

#[test]
fn author_filter_skips_other_cards() {
    let (root, docs) = (tmp("filter"), Docs::new());
    card(&root, "a", "Gao_2020", 2020, "10.1/g", &["Gao R."]);
    one_paper(
        &root,
        &docs,
        vec![oa("Junkui Cui", Some(ORCID_A))],
        vec![],
        &["Cui J."],
        "10.1/x",
        "Cui_2020",
        2020,
        "b",
    );
    fetch_with(&root, Some("  Cui   J. "), &docs, "", public());
    assert_eq!(docs.urls(), [format!("{OA}10.1/x"), format!("{CR}10.1/x")]);
}

// ---- the command (`run_fetch`, `run_validate`, `run_dump`) ----

/// A keyring file under `root`, with an OpenAlex key and a Crossref key when given; no environment.
fn keys(root: &Path, openalex_key: Option<&str>, crossref_key: Option<&str>) -> Keys {
    let vault = FileVault::new(root.join("test-keyring.json"));
    if let Some(k) = openalex_key {
        vault.write_own(spec("openalex").unwrap(), k).unwrap();
    }
    if let Some(k) = crossref_key {
        vault.write_own(spec("crossref").unwrap(), k).unwrap();
    }
    Keys::new(Arc::new(vault), Arc::new(|_| None))
}

fn set_mailto(root: &Path, value: &str) {
    let d = root.join("env").join(MACHINE);
    std::fs::create_dir_all(&d).unwrap();
    std::fs::write(d.join("settings.toml"), format!("crossref_mailto = {}\n", json!(value))).unwrap();
}

struct Ran {
    code: u8,
    out: String,
    err: String,
}

fn run_fetch(root: &Path, keys: Keys, docs: &Arc<Docs>, author: Option<&str>, json: bool, cache: bool) -> Ran {
    let ctx = Context {
        root: root.to_path_buf(),
        machine: MACHINE.into(),
        keys,
        transport: docs.clone(),
        clock: FakeClock::new(),
        api_root: crossref::API_ROOT.into(),
        cache,
    };
    let (mut out, mut err) = (Vec::new(), Vec::new());
    let code = authors::run_fetch(root, author, json, &ctx, openalex::API_ROOT, &mut out, &mut err);
    Ran { code, out: String::from_utf8(out).unwrap(), err: String::from_utf8(err).unwrap() }
}

fn files(root: &Path) -> Vec<String> {
    fn walk(d: &Path, root: &Path, out: &mut Vec<String>) {
        for e in std::fs::read_dir(d).unwrap().flatten() {
            let p = e.path();
            if p.is_dir() {
                walk(&p, root, out);
            } else {
                out.push(p.strip_prefix(root).unwrap().to_string_lossy().replace('\\', "/"));
            }
        }
    }
    let mut out = vec![];
    walk(root, root, &mut out);
    out.sort();
    out
}

// scenario: authors/Fetch writes no file and proposes no e-mail
#[test]
fn fetch_writes_no_file() {
    let root = tmp("nofile");
    let docs = chappuis(&root);
    let k = keys(&root, None, None);
    let before = files(&root);
    let ran = run_fetch(&root, k, &docs, Some("Chappuis F."), true, false);
    assert_eq!(ran.code, 0, "{}", ran.err);
    assert_eq!(files(&root), before);
    let out: Value = serde_json::from_str(&ran.out).unwrap();
    assert_eq!(out.as_object().unwrap().keys().collect::<Vec<_>>(), ["conflicts", "errors", "proposals"]);
    let fields: Vec<&str> = out["proposals"].as_array().unwrap().iter().map(|p| p["field"].as_str().unwrap()).collect();
    assert!(fields.contains(&"orcid") && fields.contains(&"affiliation"));
    // `json.dumps(indent=2, ensure_ascii=False)`: the keys in authors.py's order, two-space indent
    assert!(ran.out.starts_with("{\n  \"proposals\": [\n    {\n      \"name\": \"Chappuis F.\",\n      \"field\": \"orcid\",\n      \"current\": null,"), "{}", ran.out);
    assert!(ran.out.ends_with("],\n  \"conflicts\": [],\n  \"errors\": []\n}\n"), "{}", ran.out);
}

#[test]
fn fetch_text_output() {
    let root = tmp("text");
    let docs = chappuis(&root);
    let ran = run_fetch(&root, keys(&root, None, None), &docs, None, false, false);
    assert_eq!(ran.code, 0);
    assert!(
        ran.out.contains("Chappuis F.: orcid None -> '0000-0001-9926-3094' (openalex, Chappuis_2024)\n"),
        "{}",
        ran.out
    );
    assert!(ran.out.ends_with(" proposal(s), 0 conflict(s), 0 error(s)\n"), "{}", ran.out);
}

#[test]
fn fetch_text_lists_conflicts_and_errors() {
    let (root, docs) = (tmp("textconflict"), Docs::new());
    one_paper(
        &root,
        &docs,
        vec![oa("Junkui Cui", Some(ORCID_A))],
        vec![cr("Cui", "Junkui", None)],
        &["Cui J."],
        "10.1/x",
        "Cui_2020",
        2020,
        "a",
    );
    one_paper(
        &root,
        &docs,
        vec![oa("Junkui Cui", Some(ORCID_B))],
        vec![],
        &["Cui J."],
        "10.1/y",
        "Cui_2021",
        2021,
        "b",
    );
    card(&root, "c", "Bad_2022", 2022, "10.9/missing", &["Bad B."]);
    std::fs::write(root.join("authors.toml"), "[\"Cui J.\"]\nfull_name = \"Cui, J. 'x'\"\n").unwrap();
    let ran = run_fetch(&root, keys(&root, None, None), &docs, None, false, false);
    assert!(
        ran.out.contains(&format!("Cui J.: CONFLICT {ORCID_B} (openalex: Cui_2021); {ORCID_A} (openalex: Cui_2020)\n")),
        "{}",
        ran.out
    );
    assert!(ran.out.contains("ERROR 10.9/missing: OpenAlex: HTTPError: HTTP Error 404: Not Found\n"), "{}", ran.out);
    assert!(ran.out.ends_with("0 proposal(s), 1 conflict(s), 2 error(s)\n"), "{}", ran.out);
}

#[test]
fn a_malformed_authors_file_is_reported() {
    let root = tmp("malformed");
    std::fs::write(root.join("authors.toml"), "not = [valid").unwrap();
    let docs = Docs::new();
    let ran = run_fetch(&root, keys(&root, None, None), &docs, None, false, false);
    assert_eq!(ran.code, 1);
    assert!(ran.out.starts_with("ERROR ") && ran.out.contains("authors.toml: not valid TOML"), "{}", ran.out);
    assert!(docs.urls().is_empty());
}

// scenario: authors/Validate counts the authors and each error
#[test]
fn validate_counts_the_authors() {
    let root = tmp("validate");
    std::fs::write(root.join("authors.toml"), "[\"Cui J.\"]\nfull_name = \"Cui, Junkui\"\n").unwrap();
    let mut out = Vec::new();
    assert_eq!(authors::run_validate(&root, &mut out), 0);
    assert!(String::from_utf8(out).unwrap().contains("1 author(s), 0 error(s)"));
    // each error on its own line, exit 1; an entry with no field still counts (authors.py load)
    std::fs::write(
        root.join("authors.toml"),
        "[\"A B.\"]\norcid = \"0000-0002-1825-0098\"\nemail = \"x\"\n\n[\"Roe R.\"]\n",
    )
    .unwrap();
    let mut out = Vec::new();
    assert_eq!(authors::run_validate(&root, &mut out), 1);
    assert_eq!(
        String::from_utf8(out).unwrap(),
        "ERROR authors.toml: 'A B.': orcid '0000-0002-1825-0098' has a wrong checksum\n\
ERROR authors.toml: 'A B.': email 'x' is not of the form local@domain.tld\n2 author(s), 2 error(s)\n"
    );
    std::fs::write(root.join("authors.toml"), "[x\n").unwrap();
    let mut out = Vec::new();
    assert_eq!(authors::run_validate(&root, &mut out), 1);
    let text = String::from_utf8(out).unwrap();
    assert!(text.starts_with("ERROR ") && text.contains("not valid TOML"), "{text}");
    // a missing file has no author and no error
    std::fs::remove_file(root.join("authors.toml")).unwrap();
    let mut out = Vec::new();
    assert_eq!(authors::run_validate(&root, &mut out), 0);
    assert_eq!(String::from_utf8(out).unwrap(), "0 author(s), 0 error(s)\n");
}

// scenario: authors/Dump writes the canonical layout
// scenario: authors/Dump leaves a malformed file alone
// scenario: authors/Missing file means no details
#[test]
fn dump_rewrites_the_layout_and_leaves_a_canonical_file_alone() {
    let root = tmp("dump");
    // a hand-written file: sorted, fields in order, empty fields and entries dropped, header added
    std::fs::write(
        root.join("authors.toml"),
        "[\"Roe R.\"]\nemail = \"r@example.org\"\norcid = \"0000-0002-1825-0097\"\naffiliation = \"\"\n\n[\"Cui J.\"]\nfull_name = 'Cui, \"J\"'\n\n[\"Empty E.\"]\n",
    )
    .unwrap();
    let mut out = Vec::new();
    assert_eq!(authors::run_dump(&root, &mut out), 0);
    assert_eq!(String::from_utf8(out).unwrap(), "wrote authors.toml (2 author(s))\n");
    let text = std::fs::read_to_string(root.join("authors.toml")).unwrap();
    assert_eq!(
        text.strip_prefix(merlit_core::authors::HEADER).unwrap(),
        "\n[\"Cui J.\"]\nfull_name = \"Cui, \\\"J\\\"\"\n\n[\"Roe R.\"]\norcid = \"0000-0002-1825-0097\"\nemail = \"r@example.org\"\n"
    );
    // the file just written is canonical: a second dump changes nothing
    let written = std::fs::read(root.join("authors.toml")).unwrap();
    let mut out = Vec::new();
    assert_eq!(authors::run_dump(&root, &mut out), 0);
    assert!(String::from_utf8(out).unwrap().starts_with("unchanged authors.toml"));
    assert_eq!(std::fs::read(root.join("authors.toml")).unwrap(), written);
    // a malformed file is left alone; a missing one is not created
    std::fs::write(root.join("authors.toml"), "[x\n").unwrap();
    let mut out = Vec::new();
    assert_eq!(authors::run_dump(&root, &mut out), 1);
    assert_eq!(std::fs::read_to_string(root.join("authors.toml")).unwrap(), "[x\n");
    std::fs::remove_file(root.join("authors.toml")).unwrap();
    let mut out = Vec::new();
    assert_eq!(authors::run_dump(&root, &mut out), 0);
    assert!(!root.join("authors.toml").exists());
}

// ---- API keys and the Crossref pool ----

const OA_KEY: &str = "oa/key+1";

#[test]
fn the_openalex_key_goes_in_its_url_and_the_crossref_key_in_its_header() {
    let root = tmp("keys");
    let docs = chappuis(&root);
    let result = fetch_with(&root, None, &docs, OA_KEY, plus());
    assert_eq!(
        docs.urls(),
        [format!("{OA}{CHAPPUIS_DOI}?api_key=oa%2Fkey%2B1"), format!("{CR}{CHAPPUIS_DOI}?mailto=me%2Bx%40example.org")]
    );
    assert_eq!(docs.header(0, "user-agent").as_deref(), Some("merlit/0.1"));
    assert_eq!(docs.header(0, "accept").as_deref(), Some("application/json"));
    assert_eq!(docs.header(1, "crossref-api-key").as_deref(), Some("Bearer cr-key-2"));
    assert_eq!(docs.header(1, "crossref-plus-api-token"), None);
    assert_eq!(docs.header(1, "user-agent").as_deref(), Some("Merlit/0.1 (mailto:me+x@example.org)"));
    assert!(!result["proposals"].as_array().unwrap().is_empty()); // the documents were still read
}

#[test]
fn polite_crossref_requests_carry_the_mailto_and_no_key() {
    let root = tmp("polite");
    let docs = chappuis(&root);
    fetch_with(&root, None, &docs, "", polite());
    assert_eq!(docs.urls()[1], format!("{CR}{CHAPPUIS_DOI}?mailto=me%2Bx%40example.org"));
    assert_eq!(docs.header(1, "crossref-api-key"), None);
}

#[test]
fn without_keys_requests_are_unchanged() {
    let root = tmp("nokeys");
    let docs = chappuis(&root);
    fetch(&root, &docs);
    assert_eq!(docs.urls(), [format!("{OA}{CHAPPUIS_DOI}"), format!("{CR}{CHAPPUIS_DOI}")]);
    assert_eq!(docs.header(1, "user-agent").as_deref(), Some("Merlit/0.1"));
}

#[test]
fn errors_never_hold_a_key_or_the_mailto() {
    let root = tmp("redact");
    chappuis(&root);
    let docs = Arc::new(Docs { fail: true, ..Docs::default() }); // its error text holds the URL and the headers
    let result = fetch_with(&root, None, &docs, OA_KEY, plus());
    let text = result.to_string();
    assert_eq!(result["errors"].as_array().unwrap().len(), 2);
    for secret in ["oa/key+1", "oa%2Fkey%2B1", "cr-key-2", "me+x@example.org", "me%2Bx%40example.org"] {
        assert!(!text.contains(secret), "{secret} in {text}");
    }
    assert!(text.contains("***"));
}

#[test]
fn a_rejected_crossref_key_falls_back_and_the_run_goes_on() {
    let root = tmp("rejected");
    let recorded = chappuis(&root);
    let docs = Arc::new(Docs { reject_key: true, ..Docs::default() });
    *docs.docs.lock().unwrap() = recorded.docs.lock().unwrap().clone();
    let (mut c, warnings) = client(&docs, plus());
    let mut services =
        Services { openalex: docs.as_ref(), openalex_root: openalex::API_ROOT, openalex_key: "", crossref: &mut c };
    let result = authors::fetch_details(&root, None, &mut services).unwrap();
    let with_key: Vec<bool> = (1..docs.urls().len()).map(|i| docs.header(i, "crossref-api-key").is_some()).collect();
    assert_eq!(with_key, [true, false]);
    assert!(result.errors.is_empty() && !result.proposals.is_empty());
    let warnings = warnings.lock().unwrap();
    assert!(warnings.len() == 1 && warnings[0].contains("401"), "{warnings:?}");
    assert_eq!(c.mode(), Mode::Polite);
}

#[test]
fn fetch_command_public_pool_notes_a_contact_email() {
    let root = tmp("public");
    let docs = chappuis(&root);
    let ran = run_fetch(&root, keys(&root, None, None), &docs, None, true, false);
    assert_eq!(ran.code, 0);
    assert!(
        ran.err.contains("no OpenAlex API key") && ran.err.contains("Polite") && ran.err.contains("Contact e-mail"),
        "{}",
        ran.err
    );
    assert_eq!(ran.err, format!("{}\n{}\n", authors::OPENALEX_WARNING, authors::CROSSREF_PUBLIC_NOTE));
    assert!(!ran.err.contains("Plus") && ran.err.matches("WARNING").count() == 1); // the OpenAlex one only
    serde_json::from_str::<Value>(&ran.out).unwrap(); // stdout stays pure JSON
}

#[test]
fn fetch_command_says_nothing_about_crossref_when_polite_or_plus() {
    for (name, crossref_key) in [("cmd-polite", None), ("cmd-plus", Some("cr-key-2"))] {
        let root = tmp(name);
        let docs = chappuis(&root);
        set_mailto(&root, "me+x@example.org");
        let ran = run_fetch(&root, keys(&root, Some(OA_KEY), crossref_key), &docs, None, true, false);
        assert_eq!(ran.code, 0);
        assert_eq!(ran.err, "", "{name}");
        assert!(docs.urls()[0].ends_with("?api_key=oa%2Fkey%2B1"), "{name}");
        assert_eq!(docs.header(1, "crossref-api-key").is_some(), crossref_key.is_some(), "{name}");
        assert!(!ran.out.contains("oa/key") && !ran.out.contains("me+x@"));
    }
}

#[test]
fn fetch_command_no_cache() {
    let root = tmp("nocache");
    let docs = chappuis(&root);
    let cache = crossref::cache_dir(&root);
    run_fetch(&root, keys(&root, None, None), &docs, None, false, false);
    assert!(!cache.exists(), "--no-cache writes no cache");
    run_fetch(&root, keys(&root, None, None), &docs, None, false, true);
    assert!(cache.is_dir() && std::fs::read_dir(&cache).unwrap().count() > 0, "the Crossref answer is cached");
    // the cached answer is used: OpenAlex is asked again, Crossref is not
    let before = docs.urls().len();
    run_fetch(&root, keys(&root, None, None), &docs, None, false, true);
    assert_eq!(docs.urls()[before..], [format!("{OA}{CHAPPUIS_DOI}")]);
}

// ---- the binary ----

fn bin(root: &Path, openalex_api: &str, crossref_api: &str, args: &[&str]) -> Output {
    Process::new(env!("CARGO_BIN_EXE_merlit"))
        .arg("--root")
        .arg(root)
        .args(args)
        .env("MERLIT_TEST_KEYRING", root.join("test-keyring.json"))
        .env("MERLIT_OPENALEX_API", openalex_api)
        .env("MERLIT_CROSSREF_API", crossref_api)
        .env("COMPUTERNAME", MACHINE)
        .env_remove("OPENALEX_API_KEY")
        .env_remove("CROSSREF_MAILTO")
        .env_remove("CROSSREF_PLUS_TOKEN")
        .stdin(Stdio::null())
        .output()
        .unwrap()
}

#[test]
fn the_binary_refuses_bad_arguments_with_exit_2() {
    let root = tmp("binusage");
    for args in [&["authors", "fetch", "--nope"][..], &["authors", "fetch", "--author"][..], &["authors", "nope"][..]] {
        assert_eq!(bin(&root, "http://127.0.0.1:9", "http://127.0.0.1:9", args).status.code(), Some(2), "{args:?}");
    }
}

#[cfg(debug_assertions)]
#[test]
fn the_binary_fetches_from_the_mock_servers_with_the_shared_client() {
    let root = tmp("binfetch");
    chappuis(&root);
    set_mailto(&root, "me+x@example.org");
    FileVault::new(root.join("test-keyring.json")).write_own(spec("openalex").unwrap(), "fake-oa-key").unwrap();
    let openalex = serve(vec![canned(200, &[], &recorded("openalex_chappuis.json"))]);
    let crossref = serve(vec![canned(200, &[("x-api-pool", "polite")], &recorded("crossref_chappuis.json"))]);
    let out = bin(
        &root,
        &openalex.root,
        &crossref.root,
        &["authors", "fetch", "--json", "--no-cache", "--author", "Chappuis F."],
    );
    assert!(out.status.success(), "{}", String::from_utf8_lossy(&out.stderr));
    assert_eq!(String::from_utf8(out.stderr).unwrap(), "", "polite pool and a key: nothing to say");
    let v: Value = serde_json::from_slice(&out.stdout).unwrap();
    assert_eq!(v["proposals"][0]["proposed"], ORCID_B);
    let oa_got = openalex.received.lock().unwrap()[0].clone();
    assert_eq!(oa_got.line, format!("GET /works/doi:{CHAPPUIS_DOI}?api_key=fake-oa-key HTTP/1.1"));
    assert_eq!(oa_got.header("user-agent"), Some("merlit/0.1"));
    let cr_got = crossref.received.lock().unwrap()[0].clone();
    assert_eq!(cr_got.line, format!("GET /works/{CHAPPUIS_DOI}?mailto=me%2Bx%40example.org HTTP/1.1"));
    assert!(!crossref::cache_dir(&root).exists(), "--no-cache");
}

#[test]
fn the_binary_dumps_and_validates() {
    let root = tmp("bindump");
    std::fs::write(
        root.join("authors.toml"),
        "[\"B b.\"]\nemail = \"b@x.org\"\n[\"A a.\"]\norcid = \"0000-0002-1825-0097\"\n",
    )
    .unwrap();
    let out = bin(&root, "http://127.0.0.1:9", "http://127.0.0.1:9", &["authors", "validate"]);
    assert_eq!(out.status.code(), Some(0));
    assert_eq!(String::from_utf8(out.stdout).unwrap(), "2 author(s), 0 error(s)\n");
    let out = bin(&root, "http://127.0.0.1:9", "http://127.0.0.1:9", &["authors", "dump"]);
    assert_eq!(out.status.code(), Some(0));
    let text = std::fs::read_to_string(root.join("authors.toml")).unwrap();
    assert!(
        text.ends_with("\n[\"A a.\"]\norcid = \"0000-0002-1825-0097\"\n\n[\"B b.\"]\nemail = \"b@x.org\"\n"),
        "{text}"
    );
}
