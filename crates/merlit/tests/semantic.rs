//! `merlit embed|semantic|related` end to end on a temp copy of tests/fixture plus a second
//! paper, with the fake embedder (the hidden hook `MERLIT_SEMANTIC_FAKE=1`): no model needed.

use std::path::{Path, PathBuf};
use std::process::{Command, Output};

use serde_json::Value;

const KEY: &str = "Testauthor_2099";
const OTHER: &str = "Other_2098";
const OTHER_FOLDER: &str = "2098_Other_oxygen_depletion";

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
}

impl Drop for Env {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.base);
    }
}

fn env(name: &str) -> Env {
    let base = std::env::temp_dir().join(format!("merlit-semantic-it-{name}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&base);
    let root = base.join("base");
    copy_dir(&repo_root().join("tests").join("fixture"), &root);
    let dir = root.join("papers").join(OTHER_FOLDER);
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(
        dir.join("card.md"),
        format!(
            "---\nkey: {OTHER}\ntitle: \"Oxygen depletion in normal tissue\"\nauthors: [Other A.]\nyear: 2098\nadded: 2026-11-23\ntags: [flash]\ntype: article\n---\n\n## One-line summary\nOxygen depletion explains normal tissue sparing.\n"
        ),
    )
    .unwrap();
    std::fs::write(
        dir.join(format!("{OTHER_FOLDER}.lite.md")),
        "<!-- page 1 -->\n\nOxygen depletion in normal tissue is the proposed mechanism of sparing at ultra high dose rate.\n",
    )
    .unwrap();
    Env { base, root }
}

fn run(env: &Env, args: &[&str]) -> Output {
    Command::new(env!("CARGO_BIN_EXE_merlit"))
        .arg("--root")
        .arg(&env.root)
        .args(args)
        .env("MERLIT_SEMANTIC_FAKE", "1")
        .output()
        .unwrap()
}

fn text(b: &[u8]) -> String {
    String::from_utf8_lossy(b).into_owned()
}

// scenario: search/Embed reports what it did
// scenario: search/Rebuild embeds everything
#[test]
fn embed_then_embed_again_embeds_nothing() {
    let e = env("embed");
    let first = run(&e, &["embed"]);
    assert!(first.status.success(), "{}", text(&first.stderr));
    let err = text(&first.stderr);
    assert!(err.contains("embedded ") && !err.contains("embedded 0 texts"), "{err}");
    let second = run(&e, &["embed"]);
    assert!(second.status.success());
    let err = text(&second.stderr);
    assert!(err.contains("embedded 0 texts"), "{err}");
    assert!(!err.contains("0 up to date"), "{err}");
    let full = run(&e, &["embed", "--full"]);
    assert!(full.status.success());
    assert!(!text(&full.stderr).contains("embedded 0 texts"), "{}", text(&full.stderr));
}

// scenario: search/Semantic prints papers with cited passages
#[test]
fn semantic_prints_ranked_papers_with_cited_passages() {
    let e = env("semantic");
    let o = run(&e, &["semantic", "oxygen depletion normal tissue", "--limit", "5"]);
    assert!(o.status.success(), "{}", text(&o.stderr));
    let out = text(&o.stdout);
    assert!(out.lines().next().unwrap().starts_with(OTHER), "{out}");
    assert!(out.contains(&format!("[@{OTHER}, PDF p. 1]")), "{out}");

    let h = run(&e, &["semantic", "oxygen depletion", "--hybrid"]);
    assert!(h.status.success(), "{}", text(&h.stderr));
    assert!(text(&h.stdout).starts_with(OTHER), "{}", text(&h.stdout));

    let si = run(&e, &["semantic", "supplementary text of the synthetic fixture paper"]);
    assert!(text(&si.stdout).contains(&format!("[@{KEY}, SI p. 2]")), "{}", text(&si.stdout));
}

#[test]
fn semantic_json_prints_the_dto() {
    let e = env("json");
    let o = run(&e, &["semantic", "oxygen depletion", "--json", "--limit", "1"]);
    assert!(o.status.success(), "{}", text(&o.stderr));
    let v: Value = serde_json::from_str(&text(&o.stdout)).unwrap();
    assert_eq!(v["query"], "oxygen depletion");
    assert_eq!(v["hybrid"], false);
    let papers = v["papers"].as_array().unwrap();
    assert_eq!(papers.len(), 1);
    assert_eq!(papers[0]["key"], OTHER);
    assert_eq!(papers[0]["passages"][0]["source"], "main");
}

// scenario: search/Rerank is the default and can be turned off
#[test]
fn semantic_reranks_by_default_and_no_rerank_skips_it() {
    let e = env("rerank");
    for hybrid in [false, true] {
        let mut args = vec!["semantic", "oxygen depletion normal tissue", "--json"];
        if hybrid {
            args.push("--hybrid");
        }
        let o = run(&e, &args);
        assert!(o.status.success(), "{}", text(&o.stderr));
        let v: Value = serde_json::from_str(&text(&o.stdout)).unwrap();
        assert_eq!(v["reranked"], true);
        assert_eq!(v["papers"][0]["key"], OTHER);
        assert!(v["papers"][0]["rerank_score"].is_number(), "{v}");

        args.push("--no-rerank");
        let o = run(&e, &args);
        assert!(o.status.success(), "{}", text(&o.stderr));
        let v: Value = serde_json::from_str(&text(&o.stdout)).unwrap();
        assert_eq!(v["reranked"], false);
        assert!(v["papers"][0].get("rerank_score").is_none(), "{v}");
    }
    let shown = text(&run(&e, &["semantic", "oxygen depletion normal tissue"]).stdout);
    assert!(shown.contains("rerank "), "{shown}");
    let shown = text(&run(&e, &["semantic", "oxygen depletion normal tissue", "--no-rerank"]).stdout);
    assert!(!shown.contains("rerank"), "{shown}");
}

// scenario: search/Nearest cards are listed without the paper
// scenario: search/Unknown key is an error
#[test]
fn related_lists_the_nearest_papers_and_rejects_an_unknown_key() {
    let e = env("related");
    let o = run(&e, &["related", KEY, "--json"]);
    assert!(o.status.success(), "{}", text(&o.stderr));
    let v: Value = serde_json::from_str(&text(&o.stdout)).unwrap();
    assert_eq!(v["key"], KEY);
    assert_eq!(v["papers"][0]["key"], OTHER);

    let plain = run(&e, &["related", OTHER]);
    assert!(text(&plain.stdout).contains(KEY), "{}", text(&plain.stdout));

    let bad = run(&e, &["related", "Nobody_1900"]);
    assert!(!bad.status.success());
    assert!(text(&bad.stderr).contains("Nobody_1900"), "{}", text(&bad.stderr));
}

// scenario: search/Evaluation reports recall and rank
#[test]
fn semantic_eval_parses_beside_semantic_and_fails_on_an_unknown_key() {
    let e = env("eval");
    let good = e.base.join("good.yaml");
    std::fs::write(
        &good,
        format!("# header\n- question: oxygen depletion normal tissue sparing\n  expected: [{OTHER}]\n"),
    )
    .unwrap();
    let g = good.to_str().unwrap();
    for hybrid in [false, true] {
        let mut args = vec!["semantic-eval", "--file", g, "--json"];
        if hybrid {
            args.push("--hybrid");
        }
        let o = run(&e, &args);
        assert!(o.status.success(), "{}", text(&o.stderr));
        let v: Value = serde_json::from_str(&text(&o.stdout)).unwrap();
        // both reports by default: without and with the reranker
        for (name, reranked) in [("not_reranked", false), ("reranked", true)] {
            assert_eq!(v[name]["hybrid"], hybrid, "{name}");
            assert_eq!(v[name]["reranked"], reranked, "{name}");
            assert_eq!(v[name]["results"][0]["rank"], 1, "{name}");
            assert_eq!(v[name]["mrr"], 1.0, "{name}");
            assert!(v[name]["mean_query_ms"].as_f64().unwrap() >= 0.0, "{name}");
        }
    }
    let plain = run(&e, &["semantic-eval", "--file", g]);
    let out = text(&plain.stdout);
    assert!(out.contains("recall@5") && out.contains("recall@10") && out.contains("MRR"), "{out}");
    assert!(
        out.lines().any(|l| l.starts_with("not reranked")) && out.lines().any(|l| l.starts_with("reranked")),
        "{out}"
    );

    // --no-rerank: the not reranked report only
    let o = run(&e, &["semantic-eval", "--file", g, "--json", "--no-rerank"]);
    assert!(o.status.success(), "{}", text(&o.stderr));
    let v: Value = serde_json::from_str(&text(&o.stdout)).unwrap();
    assert_eq!(v["not_reranked"]["reranked"], false);
    assert!(v["reranked"].is_null(), "{v}");
    let out = text(&run(&e, &["semantic-eval", "--file", g, "--no-rerank"]).stdout);
    assert!(
        out.lines().any(|l| l.starts_with("not reranked")) && !out.lines().any(|l| l.starts_with("reranked")),
        "{out}"
    );

    // the plain `semantic <query>` form is unchanged next to it
    let s = run(&e, &["semantic", "oxygen depletion", "--limit", "1"]);
    assert!(s.status.success() && text(&s.stdout).starts_with(OTHER), "{}", text(&s.stdout));

    let bad = e.base.join("bad.yaml");
    std::fs::write(&bad, "- question: oxygen\n  expected: [Nobody_1900]\n").unwrap();
    let b = run(&e, &["semantic-eval", "--file", bad.to_str().unwrap()]);
    assert!(!b.status.success());
    assert!(text(&b.stderr).contains("Nobody_1900"), "{}", text(&b.stderr));
}
