//! `merlit review` end to end, ported one for one from tests/test_review.py: a temp copy of
//! tests/fixture with a records.yaml, the draft outside it, the binary run with `--root`.
//! (`search` reads the papers' records.yaml; the Python helper read the records.sqlite built from them.)

use std::path::{Path, PathBuf};
use std::process::{Command, Output};

use serde_json::{json, Value};

const KEY: &str = "Testauthor_2099";
const FOLDER: &str = "2099_Testauthor_synthetic_paper";
const RECORDS: &str = "schema_version: 1
records:
  - id: Testauthor_2099#finding-1
    type: finding
    page: 1
    statement: \"A verified statement.\"
    verified: {date: 2026-11-24, page: 1}
  - id: Testauthor_2099#finding-2
    type: finding
    page: 2
    statement: \"An unverified statement.\"
  - id: Testauthor_2099#rate-1
    type: rate
    page: 2
    reaction: \"A + B -> C\"
    k: {value: 1.5, unit: \"M-1 s-1\"}
    ph: {value: 7, unit: \"pH\"}
";

fn repo_root() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).parent().unwrap().parent().unwrap().to_path_buf()
}

fn copy_dir(from: &Path, to: &Path) {
    std::fs::create_dir_all(to).unwrap();
    for e in std::fs::read_dir(from).unwrap() {
        let e = e.unwrap();
        let dest = to.join(e.file_name());
        if e.file_type().unwrap().is_dir() {
            copy_dir(&e.path(), &dest);
        } else {
            std::fs::copy(e.path(), dest).unwrap();
        }
    }
}

struct Env {
    base: PathBuf,
    root: PathBuf,
    draft: PathBuf,
}

impl Drop for Env {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.base);
    }
}

/// The fixture base with its records, and the fixture draft in a folder of its own.
fn env(name: &str) -> Env {
    let base = std::env::temp_dir().join(format!("merlit-review-it-{name}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&base);
    let root = base.join("base");
    copy_dir(&repo_root().join("tests").join("fixture"), &root);
    std::fs::write(root.join("papers").join(FOLDER).join("records.yaml"), RECORDS).unwrap();
    let draft = base.join("outside").join("draft.md");
    std::fs::create_dir_all(draft.parent().unwrap()).unwrap();
    std::fs::copy(repo_root().join("tests").join("fixture").join("draft.md"), &draft).unwrap();
    Env { base, root, draft }
}

fn run(args: &[&str], root: Option<&Path>) -> Output {
    let mut c = Command::new(env!("CARGO_BIN_EXE_merlit"));
    c.arg("review").args(args);
    if let Some(r) = root {
        c.arg("--root").arg(r);
    }
    c.output().unwrap()
}

fn json_of(o: &Output) -> Value {
    assert!(o.status.success(), "stderr: {}", String::from_utf8_lossy(&o.stderr));
    serde_json::from_slice(&o.stdout).unwrap()
}

fn cmd(env: &Env, what: &str) -> Vec<Value> {
    json_of(&run(&[what, env.draft.to_str().unwrap()], Some(&env.root))).as_array().unwrap().clone()
}

fn by_raw<'a>(items: &'a [Value], raw: &str) -> &'a Value {
    items.iter().find(|i| i["raw"] == raw).unwrap_or_else(|| panic!("no citation {raw}"))
}

fn errors(v: &Value) -> Vec<&str> {
    v["errors"].as_array().unwrap().iter().map(|e| e.as_str().unwrap()).collect()
}

// test_extract_forms
// scenario: draft-review/Forms are listed with line and sentence
// scenario: draft-review/Malformed citation has no key
#[test]
fn extract_forms() {
    let env = env("forms");
    let o = run(&["extract", env.draft.to_str().unwrap()], None);
    let items = json_of(&o);
    let items = items.as_array().unwrap();
    let raws: Vec<&str> = items.iter().map(|i| i["raw"].as_str().unwrap()).collect();
    assert_eq!(
        raws,
        [
            format!("[@{KEY}#finding-1]"),
            format!("[@{KEY}#finding-2, unverified]"),
            format!("[@{KEY}, PDF p. 2, §Results]"),
            format!("[@{KEY}, card]"),
            format!("[@{KEY}, proposed]"),
            format!("[@{KEY}#finding-1]"),
            format!("[@{KEY}, card]"),
            "[@Nobody_1999, card]".to_string(),
            format!("[@{KEY}#finding-9]"),
            format!("[@{KEY}, PDF p. 9]"),
            format!("[@{KEY} broken."),
        ]
    );
    let (a, b, c, d, e) = (&items[0], &items[1], &items[2], &items[3], &items[4]);
    assert_eq!(
        (&a["key"], &a["record"], &a["suffix"], &a["line"]),
        (&json!(KEY), &json!("finding-1"), &Value::Null, &json!(3))
    );
    assert_eq!((&b["record"], &b["suffix"]), (&json!("finding-2"), &json!("unverified")));
    assert_eq!((&c["record"], &c["suffix"]), (&Value::Null, &json!("PDF p. 2, §Results")));
    assert_eq!(d["suffix"], "card");
    assert_eq!(e["suffix"], "proposed");
    assert_eq!(a["sentence"], format!("First claim is verified [@{KEY}#finding-1]."));
    assert!(b["sentence"].as_str().unwrap().starts_with("Second claim is not"));
    assert!(items[4]["line"] == items[5]["line"] && items[5]["line"] == items[6]["line"] && items[4]["line"] == 5);
    assert_eq!(items[10]["key"], Value::Null);
}

// test_extract_ignores_code
// scenario: draft-review/Citations in code are ignored
#[test]
fn extract_ignores_code() {
    let env = env("code");
    let items = cmd(&env, "extract");
    assert!(!items.iter().any(|i| {
        let raw = i["raw"].as_str().unwrap();
        raw.contains("Nobody_1999#rate-1") || raw == "[@Nobody_1999]"
    }));
}

// test_resolve_ok
// scenario: draft-review/Record, page and card citations resolve
#[test]
fn resolve_ok() {
    let env = env("ok");
    let items = cmd(&env, "resolve");
    let get = |raw: &str| by_raw(&items, raw);
    let rec = get(&format!("[@{KEY}#finding-1]"));
    assert!(errors(rec).is_empty());
    assert_eq!(rec["folder"], FOLDER);
    assert!(rec["card"].as_str().unwrap().ends_with("card.md"));
    assert_eq!(rec["record_data"]["statement"], "A verified statement.");
    assert_eq!(rec["record_data"]["verified"], json!({"date": "2026-11-24", "page": 1}));
    assert_eq!(get(&format!("[@{KEY}#finding-2, unverified]"))["record_data"]["verified"], Value::Null);
    let pdf = get(&format!("[@{KEY}, PDF p. 2, §Results]"));
    assert!(errors(pdf).is_empty());
    assert_eq!(pdf["page"], 2);
    assert_eq!(pdf["page_text"], "Body text of the synthetic fixture paper.");
    let card = get(&format!("[@{KEY}, card]"));
    assert!(errors(card).is_empty());
    assert_eq!(card["record_data"], Value::Null);
    assert_eq!(card["page_text"], Value::Null);
    assert!(errors(get(&format!("[@{KEY}, proposed]"))).is_empty());
}

// test_resolve_rate_record
// scenario: draft-review/Rate record gives quantities and conditions
#[test]
fn resolve_rate_record() {
    let env = env("rate");
    let own = env.base.join("outside").join("rate.md");
    std::fs::write(&own, format!("x [@{KEY}#rate-1].")).unwrap();
    let items = json_of(&run(&["resolve", own.to_str().unwrap()], Some(&env.root)));
    let d = &items[0]["record_data"];
    assert_eq!((&d["type"], &d["reaction"]), (&json!("rate"), &json!("A + B -> C")));
    assert_eq!(d["quantities"], json!({"k": {"value": 1.5, "unit": "M-1 s-1"}}));
    assert_eq!(d["conditions"], json!({"ph": {"value": 7, "unit": "pH"}}));
    assert_eq!(d["page"], 2);
    assert!(d.get("_line").is_none());
}

// test_resolve_errors
// scenario: draft-review/Unresolvable citation carries errors
#[test]
fn resolve_errors() {
    let env = env("errors");
    let items = cmd(&env, "resolve");
    let get = |raw: &str| by_raw(&items, raw);
    assert!(errors(get("[@Nobody_1999, card]"))[0].contains("unknown key"));
    assert!(errors(get(&format!("[@{KEY}#finding-9]")))[0].contains("unknown record"));
    assert!(errors(get(&format!("[@{KEY}, PDF p. 9]")))[0].contains("missing page"));
    assert!(errors(get(&format!("[@{KEY} broken.")))[0].contains("malformed"));
}

// test_cli_outside_repo
// scenario: draft-review/Draft may lie outside the base
#[test]
fn cli_outside_repo() {
    let env = env("outside");
    for what in ["extract", "resolve"] {
        let data = cmd(&env, what);
        assert_eq!(data.len(), 11);
        assert_eq!(data[0].get("errors").is_some(), what == "resolve");
    }
}

// test_cli_default_root_is_repo: with no --data the base is the one MERLIT_DATA names (an empty one here)
// scenario: draft-review/Base comes from the Data root
#[test]
fn cli_default_root_is_the_env_data_root() {
    let env = env("default-root");
    let empty = env.base.join("empty-data-root");
    std::fs::create_dir_all(&empty).unwrap();
    let o = Command::new(env!("CARGO_BIN_EXE_merlit"))
        .args(["review", "resolve"])
        .arg(&env.draft)
        .env("MERLIT_DATA", &empty)
        .output()
        .unwrap();
    let data = json_of(&o);
    assert!(data.as_array().unwrap()[..7].iter().all(|i| errors(i)[0].contains("unknown key")));
}

// test_cli_missing_draft
// scenario: draft-review/Missing draft exits 2
#[test]
fn cli_missing_draft() {
    let env = env("missing");
    let nope = env.base.join("nope.md");
    for what in ["extract", "resolve"] {
        let o = run(&[what, nope.to_str().unwrap()], Some(&env.root));
        assert_eq!(o.status.code(), Some(2));
    }
}

fn ids(v: &Value, list: &str) -> Vec<String> {
    v[list].as_array().unwrap().iter().map(|r| r["id"].as_str().unwrap().to_string()).collect()
}

fn search(env: &Env, terms: &[&str], limit: Option<&str>) -> Value {
    let mut args = vec!["search"];
    args.extend(terms);
    if let Some(l) = limit {
        args.extend(["--limit", l]);
    }
    json_of(&run(&args, Some(&env.root)))
}

// test_search_record_hit
// scenario: draft-review/Record hit
#[test]
fn search_record_hit() {
    let env = env("srec");
    let out = search(&env, &["unverified", "STATEMENT"], None);
    assert_eq!(ids(&out, "records"), ["Testauthor_2099#finding-2", "Testauthor_2099#finding-1"]);
    let top = &out["records"][0];
    assert_eq!(top["paper"], KEY);
    assert_eq!(top["type"], "finding");
    assert_eq!(top["text"], "An unverified statement.");
    assert_eq!(top["verified"], false);
    assert_eq!(top["matched"], 2);
    assert_eq!(out["records"][1]["verified"], true);
    assert_eq!(out["records"][1]["matched"], 1);
}

// test_search_card_hit_and_limit
// scenario: draft-review/Card hit and limit
#[test]
fn search_card_hit_and_limit() {
    let env = env("scard");
    let out = search(&env, &["synthetic", "fixture"], None);
    let card = &out["cards"][0];
    assert_eq!((&card["key"], &card["matched"]), (&json!(KEY), &json!(2)));
    assert_eq!(card["folder"], FOLDER);
    assert_eq!(card["title"], "A synthetic paper for testing the base check");
    assert!(card["lines"].as_array().unwrap().iter().any(|l| l["text"].as_str().unwrap().contains("Synthetic card")));
    assert_eq!(search(&env, &["a"], Some("1"))["records"].as_array().unwrap().len(), 1);
}

// test_search_no_hit
// scenario: draft-review/No hit
#[test]
fn search_no_hit() {
    let env = env("snone");
    let out = search(&env, &["zzzqqq"], None);
    assert_eq!(out["records"], json!([]));
    assert_eq!(out["cards"], json!([]));
}

// test_search_cli: terms with a `+`, --limit after them, and no terms at all is a usage error
// scenario: draft-review/Terms may hold symbols
// scenario: draft-review/Search without terms exits 2
#[test]
fn search_cli() {
    let env = env("scli");
    let o = run(&["search", "A", "+", "B", "--limit", "1"], Some(&env.root));
    let data = json_of(&o);
    assert_eq!(data["terms"], json!(["a", "+", "b"]));
    assert_eq!(data["records"].as_array().unwrap().len(), 1);
    assert!(data["records"][0]["id"].as_str().unwrap().ends_with("rate-1"));
    assert_eq!(run(&["search"], None).status.code(), Some(2));
}
