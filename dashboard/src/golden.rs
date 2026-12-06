//! Golden JSON of the read endpoints, shared with the offline wasm core.
//!
//! The mobile dashboard (the wasm core, `crates/wasm`) answers the same read requests from a
//! snapshot of the base. This test asks the real router for each case below on
//! `tests/fixture` plus `web/test/fixture-extra` (files the fixture does not hold: math,
//! unicode, broken cards, more issues, citations, tags.toml, authors.toml and library.bib,
//! which replace the fixture's) and compares the response with
//! `web/test/golden/<case>.json`; `web/test/core.test.ts` checks the same files against
//! the wasm core (`crates/wasm`), and `web/test/api.test.ts` through the service. A difference fails
//! this test: either the server changed (regenerate and review the diff, and the Core crate answers
//! the new way in the wasm tests too) or the golden file was edited.
//!
//! The server answers these reads through the Core crate (`crates/core`) on a `DiskSource`;
//! `source.rs` checks that the core answers the same from an in-memory copy of this corpus.
//!
//! Regenerate with `GOLDEN_UPDATE=1 cargo test golden`.
//!
//! The test depends on neither the machine settings nor the PDF store: the router gets no
//! `pdf_store` and these endpoints never read it.

use std::fs;
use std::path::{Path, PathBuf};

use axum::{body::Body, http::Request};
use http_body_util::BodyExt;
use serde_json::{json, Value};
use tower::ServiceExt;

use super::app_with;

const FIXTURE_PAPER: &str = "2099_Testauthor_synthetic_paper";
const MATH_PAPER: &str = "2098_Mathauthor_math_paper";
const NOMARKERS_PAPER: &str = "2095_Nomarkers_paper";

/// Case name (the golden file is `<name>.json`) and the request path.
fn cases() -> Vec<(String, String)> {
    let mut v: Vec<(String, String)> = Vec::new();
    let mut add = |name: &str, uri: String| v.push((name.to_string(), uri));

    add("papers", "/api/papers".into());
    for (name, folder) in [
        ("paper_fixture", FIXTURE_PAPER),
        ("paper_math", MATH_PAPER),
        ("paper_nomarkers", NOMARKERS_PAPER),
        ("paper_year_minus_zero", "2093_Yearsign"),
        ("paper_no_frontmatter", "2097_Brokencard_no_frontmatter"),
        ("paper_bad_year", "2096_Badyear_text"),
        ("paper_bad_year_list", "2096_Badyear_list"),
        ("paper_no_title", "2094_Notitle"),
        ("paper_missing", "nope"),
        ("paper_dotdot", "%2e%2e"),
        ("paper_hidden", ".hiddenpaper"),
    ] {
        add(name, format!("/api/papers/{folder}"));
    }

    for (name, folder, query) in [
        ("page_fixture_1", FIXTURE_PAPER, "page=1"),
        ("page_fixture_2", FIXTURE_PAPER, "page=2"),
        ("page_fixture_2_si_false", FIXTURE_PAPER, "page=2&si=false"),
        ("page_fixture_si_2", FIXTURE_PAPER, "page=2&si=true"),
        ("page_fixture_9", FIXTURE_PAPER, "page=9"),
        ("page_math_1", MATH_PAPER, "page=1"),
        ("page_math_2_gap", MATH_PAPER, "page=2"),
        ("page_math_3", MATH_PAPER, "page=3"),
        ("page_math_4", MATH_PAPER, "page=4"),
        ("page_math_si_2", MATH_PAPER, "page=2&si=true"),
        ("page_math_si_1", MATH_PAPER, "page=1&si=true"),
        ("page_nomarkers_1", NOMARKERS_PAPER, "page=1"),
        ("page_missing_paper", "nope", "page=1"),
    ] {
        add(name, format!("/api/papers/{folder}/page?{query}"));
    }

    for (name, folder, query) in [
        ("text_fixture", FIXTURE_PAPER, ""),
        ("text_fixture_si", FIXTURE_PAPER, "?si=true"),
        ("text_math", MATH_PAPER, ""),
        ("text_math_si", MATH_PAPER, "?si=true"),
        ("text_nomarkers", NOMARKERS_PAPER, ""),
        ("text_nomarkers_si", NOMARKERS_PAPER, "?si=true"),
        ("text_missing_paper", "nope", ""),
    ] {
        add(name, format!("/api/papers/{folder}/text{query}"));
    }

    // Search: the query is percent-encoded here exactly as a browser sends it.
    for (name, query) in [
        // a micro sign written as LaTeX in the text; Greek mu and micro sign both find it
        ("search_micro", "q=2%20%C2%B5m"),
        ("search_micro_greek_mu", "q=2%CE%BCm"),
        ("search_micro_no_space", "q=2%C2%B5m%20of%20mylar"),
        ("search_mylar", "q=mylar"),
        ("search_mylar_upper", "q=MYLAR"),
        // numbers the OCR spaced out (`4. 5 \times 1 0 ^ {9}`)
        ("search_spaced_number", "q=4.5%20%C3%97%2010%209"),
        ("search_spaced_number_compact", "q=4.5%C3%97109"),
        ("search_not_a_symbol", "q=4.5%20x%2010"),
        ("search_units", "q=m-1%20%C2%B7%20s-1"),
        ("search_times_inline", "q=1.1%20%C3%97%2010"),
        // a hit that ends inside a math span shows the whole span
        ("search_math_span", "q=e%20aq"),
        ("search_math_span_end", "q=aq-"),
        ("search_subscript", "q=H2O2"),
        ("search_fraction_tag", "q=a%2Fb%20(3)"),
        ("search_emphasis", "q=bold%20claim%20and%20emphasis%20and%20snake_case"),
        ("search_heading", "q=rate%20constants%20of%20the%20math"),
        ("search_greek_upper", "q=%CF%89%CF%89"),
        ("search_greek_single", "q=%CF%89"),
        ("search_dotted_capital_i", "q=%C4%B0stanbul"),
        ("search_dotless_i", "q=istanbul"),
        ("search_accents", "q=%C3%BCn%C3%AFcode"),
        ("search_astral_char", "q=%F0%9F%98%80%20and"),
        ("search_astral_note", "q=zebra"),
        ("search_snippet_cut", "q=needle"),
        ("search_nbsp", "q=5%20gy"),
        ("search_unmatched_dollar", "q=costs%20%245"),
        ("search_alpha_arrow", "q=%CE%B1%20%E2%86%92%20%CE%B2"),
        ("search_synthetic", "q=synthetic"),
        ("search_synthetic_limit_2", "q=synthetic&limit=2"),
        ("search_synthetic_limit_0", "q=synthetic&limit=0"),
        ("search_synthetic_limit_cap", "q=synthetic&limit=100000"),
        ("search_supplement", "q=supplement"),
        ("search_quote_marker", "q=quoted%20line"),
        ("search_image_dropped", "q=Fig.%201"),
        ("search_page_marker", "q=page%202"),
        ("search_citation", "q=%40Mathauthor"),
        ("search_unindexed_file", "q=not%20indexed"),
        ("search_blank", "q=%20%20"),
        ("search_empty", "q="),
        ("search_no_query", ""),
    ] {
        let uri = if query.is_empty() { "/api/search".to_string() } else { format!("/api/search?{query}") };
        add(name, uri);
    }

    // tags.toml and authors.toml of fixture-extra (escapes, skipped names, unused entries), and
    // the author rule of papers/.authorrules (an `authors:` list with no closing `]` is a list; a
    // card's `Lukasz K.` takes no full name from the bib's `Łukasz`, which NFKD does not split); the
    // paper cases above carry the citations (fixture-extra references.md and references.bib).
    add("tags", "/api/tags".into());
    add("authors", "/api/authors".into());

    add("issues", "/api/issues".into());
    for (name, id) in [
        ("issue_example", "example_issue"),
        ("issue_cited_page", "2099-01-02_cited_page"),
        ("issue_unmarked", "2099-01-03_unmarked"),
        ("issue_unknown_paper", "2099-01-04_unknown_paper"),
        ("issue_no_frontmatter", "2099-01-05_bad"),
        ("issue_missing_status", "2099-01-06_missing_status"),
        ("issue_fenced_decision", "2099-01-07_fenced"),
        ("issue_missing_paper_field", "2099-01-08_missing_paper"),
        ("issue_page_zero", "2099-01-09_page_zero"),
        ("issue_readme", "README"),
        ("issue_missing", "nope"),
        ("issue_dotdot", "%2e%2e"),
    ] {
        add(name, format!("/api/issues/{id}"));
    }
    v
}

fn copy_dir(from: &Path, to: &Path) {
    fs::create_dir_all(to).unwrap();
    for e in fs::read_dir(from).unwrap().flatten() {
        let (src, dst) = (e.path(), to.join(e.file_name()));
        if src.is_dir() {
            copy_dir(&src, &dst);
        } else {
            fs::copy(&src, &dst).unwrap();
        }
    }
}

fn golden_dir() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("web/test/golden")
}

/// `tests/fixture` with `web/test/fixture-extra` laid over it, in a temp directory.
pub(crate) fn corpus() -> PathBuf {
    let manifest = Path::new(env!("CARGO_MANIFEST_DIR"));
    // one directory per call: the two tests of this module run in parallel
    static NEXT: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);
    let n = NEXT.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
    let root = std::env::temp_dir().join(format!("golden-corpus-{}-{n}", std::process::id()));
    let _ = fs::remove_dir_all(&root);
    copy_dir(&manifest.parent().unwrap().join("tests/fixture"), &root);
    copy_dir(&manifest.join("web/test/fixture-extra"), &root);
    root
}

async fn respond(root: &Path, uri: &str) -> Value {
    let res = app_with(root.to_path_buf(), None)
        .oneshot(Request::get(uri).body(Body::empty()).unwrap())
        .await
        .unwrap();
    let status = res.status().as_u16();
    let bytes = res.into_body().collect().await.unwrap().to_bytes();
    let body: Value = serde_json::from_slice(&bytes).unwrap_or_else(|e| panic!("{uri}: not JSON: {e}"));
    json!({ "request": uri, "status": status, "body": body })
}

#[tokio::test]
async fn read_endpoints_match_the_golden_files() {
    let root = corpus();
    let update = std::env::var("GOLDEN_UPDATE").is_ok_and(|v| !v.is_empty() && v != "0");
    let dir = golden_dir();
    let mut names = Vec::new();
    let mut failures = Vec::new();
    for (name, uri) in cases() {
        let got = respond(&root, &uri).await;
        let file = dir.join(format!("{name}.json"));
        if update {
            fs::create_dir_all(&dir).unwrap();
            let mut text = serde_json::to_string_pretty(&got).unwrap();
            text.push('\n');
            fs::write(&file, text).unwrap();
        } else {
            match fs::read_to_string(&file) {
                Err(_) => failures.push(format!("{name}: no golden file (run with GOLDEN_UPDATE=1)")),
                Ok(text) => {
                    let want: Value = serde_json::from_str(&text).unwrap();
                    if want != got {
                        failures.push(format!(
                            "{name}: the server answers differently from {}\n  golden: {}\n  server: {}",
                            file.display(),
                            clip(&want),
                            clip(&got)
                        ));
                    }
                }
            }
        }
        names.push(format!("{name}.json"));
    }
    // no golden file without a case
    let mut stale = Vec::new();
    for e in fs::read_dir(&dir).into_iter().flatten().flatten() {
        let n = e.file_name().to_string_lossy().into_owned();
        if !names.contains(&n) {
            if update {
                fs::remove_file(e.path()).unwrap();
            } else {
                stale.push(n);
            }
        }
    }
    let _ = fs::remove_dir_all(&root);
    assert!(stale.is_empty(), "golden files without a case: {stale:?}");
    assert!(failures.is_empty(), "{} golden case(s) differ:\n{}", failures.len(), failures.join("\n"));
}

/// The first 600 characters of a value, for a failure message.
fn clip(v: &Value) -> String {
    v.to_string().chars().take(600).collect()
}

/// The cases must keep covering what the wasm core has to match (a stale case list would
/// let both sides pass while testing nothing).
#[tokio::test]
async fn the_cases_cover_hits_misses_and_errors() {
    let root = corpus();
    let mut by_status = std::collections::BTreeMap::<u64, usize>::new();
    let mut search_hits = 0usize;
    for (name, uri) in cases() {
        let got = respond(&root, &uri).await;
        *by_status.entry(got["status"].as_u64().unwrap()).or_default() += 1;
        if name.starts_with("search_") && got["body"]["total"].as_u64().unwrap_or(0) > 0 {
            search_hits += 1;
        }
    }
    let _ = fs::remove_dir_all(&root);
    assert!(by_status.get(&200).copied().unwrap_or(0) > 30, "{by_status:?}");
    assert!(by_status.get(&404).copied().unwrap_or(0) > 10, "{by_status:?}");
    assert!(by_status.get(&422).copied().unwrap_or(0) >= 3, "{by_status:?}");
    assert!(search_hits > 20, "{search_hits}");
}
