//! `merlit ocr` with a fake Mistral and a fake Crossref, in temporary folders (no network):
//! the guard tests of tests/test_dedup.py and the naming tests of tests/test_ocr_crossref.py.

use std::cell::RefCell;
use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::sync::atomic::{AtomicUsize, Ordering};

use clap::Parser;

use super::bib::tests::{http, FakeBiblio};
use super::mistral::tests::doc;
use super::mistral::{ApiError, Mistral, Pages};
use super::*;

/// A temporary folder, removed on drop.
pub(crate) struct Scratch(PathBuf);

impl Scratch {
    pub(crate) fn new(name: &str) -> Scratch {
        static N: AtomicUsize = AtomicUsize::new(0);
        let p = std::env::temp_dir().join(format!(
            "merlit-ocr-{name}-{}-{}",
            std::process::id(),
            N.fetch_add(1, Ordering::SeqCst)
        ));
        let _ = std::fs::remove_dir_all(&p);
        std::fs::create_dir_all(&p).unwrap();
        Scratch(p)
    }

    pub(crate) fn path(&self) -> &Path {
        &self.0
    }
}

impl Drop for Scratch {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

#[derive(Default)]
struct Calls {
    requests: Vec<Option<Pages>>,
    uploads: usize,
    deleted: usize,
}

/// test_dedup.py's FakeMistral: answers each request with the wanted pages of `markdowns`.
struct FakeMistral {
    markdowns: Vec<String>,
    calls: Rc<RefCell<Calls>>,
}

impl Mistral for FakeMistral {
    fn upload(&mut self, _name: &str, _data: &[u8]) -> Result<String, ApiError> {
        self.calls.borrow_mut().uploads += 1;
        Ok("file-1".into())
    }

    fn ocr(&mut self, _file_id: &str, _model: &str, pages: Option<&Pages>) -> Result<Value, String> {
        self.calls.borrow_mut().requests.push(pages.cloned());
        let wanted: Vec<usize> = match pages {
            Some(Pages::List(l)) => l.clone(),
            _ => (0..self.markdowns.len()).collect(),
        };
        let texts: Vec<&str> = wanted.iter().map(|i| self.markdowns[*i].as_str()).collect();
        let mut full = doc(&texts, 0, 0);
        for (page, index) in full.get_mut("pages").unwrap().as_arr_mut().unwrap().iter_mut().zip(&wanted) {
            page.set("index", Value::Int(*index as i128));
        }
        Ok(full)
    }

    fn delete(&mut self, _file_id: &str) -> Result<(), ApiError> {
        self.calls.borrow_mut().deleted += 1;
        Ok(())
    }
}

struct Fake {
    markdowns: Vec<String>,
    calls: Rc<RefCell<Calls>>,
    total: Result<usize, String>,
    biblio: FakeBiblio,
}

impl Services for Fake {
    fn connect(&mut self, _ui: &mut Ui) -> Result<Box<dyn Mistral>, String> {
        Ok(Box::new(FakeMistral { markdowns: self.markdowns.clone(), calls: self.calls.clone() }))
    }
    fn page_count(&mut self, _pdf: &Path) -> Result<usize, String> {
        self.total.clone()
    }
    fn biblio(&mut self) -> &mut dyn Biblio {
        &mut self.biblio
    }
}

#[derive(Parser)]
struct Cli {
    #[command(flatten)]
    args: Args,
}

pub(crate) fn args(argv: &[&str]) -> Args {
    Cli::try_parse_from(std::iter::once("ocr").chain(argv.iter().copied())).unwrap().args
}

const FOLDER: &str = "2020_Gao_Kinetic_Model_PFAS_Electron_Beam";
const TITLE: &str = "Kinetic Model of Perfluoroalkyl Substances Removal via Electron Beam Irradiation";
const OTHER: &str = "Spatial tracking of molecular species in track structure simulations";

fn add_card(papers: &Path, folder: &str, key: &str, title: &str, doi: &str) {
    let d = papers.join(folder);
    std::fs::create_dir_all(&d).unwrap();
    let doi = if doi.is_empty() { "      # none" } else { doi };
    std::fs::write(d.join("card.md"), format!("---\nkey: {key}\ntitle: \"{title}\"\ndoi: {doi}\n---\n")).unwrap();
}

/// test_dedup.py's `root`: a base with two cards.
fn base(name: &str) -> Scratch {
    let tmp = Scratch::new(name);
    let papers = tmp.path().join("papers");
    add_card(&papers, FOLDER, "Gao_2020", TITLE, "");
    add_card(&papers, "2023_Velten_Spatial", "Velten_2023", OTHER, "10.1016/j.radphyschem.2023.111194");
    tmp
}

fn paper() -> Vec<String> {
    let mut v = vec![format!("# {TITLE}\n\nRuilian Gao\n\nDecember 2020")];
    v.extend(["two", "three", "four", "five"].map(String::from));
    v
}

fn new_paper() -> Vec<String> {
    let mut v = vec!["# A brand new paper about radiolysis yields\n\nAnn Bee\n\n2024".to_string()];
    v.extend(["two", "three", "four", "five"].map(String::from));
    v
}

/// Run `merlit ocr papers/loose.pdf --no-resolve <flags>` with the fake; (code, calls, stdout+stderr).
fn run_fake(
    root: &Path,
    markdowns: Vec<String>,
    flags: &[&str],
    total: Result<usize, String>,
) -> (u8, Rc<RefCell<Calls>>, String) {
    let pdf = root.join("papers").join("loose.pdf");
    std::fs::write(&pdf, b"%PDF-1.7 fake").unwrap();
    let calls = Rc::new(RefCell::new(Calls::default()));
    let mut fake = Fake { markdowns, calls: calls.clone(), total, biblio: FakeBiblio::default() };
    let pdf_arg = pdf.to_string_lossy().into_owned();
    let mut argv = vec![pdf_arg.as_str(), "--no-resolve", "--no-color"];
    argv.extend_from_slice(flags);
    let (mut out, mut err) = (Vec::new(), Vec::new());
    let code = run(&args(&argv), &mut fake, &mut out, &mut err);
    let text = String::from_utf8_lossy(&out).into_owned() + &String::from_utf8_lossy(&err);
    (code, calls, text)
}

fn names(dir: &Path) -> Vec<String> {
    let mut v: Vec<String> =
        std::fs::read_dir(dir).unwrap().flatten().map(|e| e.file_name().to_string_lossy().into_owned()).collect();
    v.sort();
    v
}

/// The error of a rename to another drive.
fn other_drive(_: &Path, _: &Path) -> std::io::Result<()> {
    Err(std::io::ErrorKind::CrossesDevices.into())
}

// scenario: ingest-runs/State folder on another drive
#[test]
fn a_folder_moves_to_another_drive_whole() {
    let tmp = Scratch::new("move-dir");
    let (src, dst) = (tmp.path().join("paper"), tmp.path().join("out").join("paper"));
    std::fs::create_dir_all(src.join("not_to_use").join("empty")).unwrap();
    std::fs::create_dir_all(dst.parent().unwrap()).unwrap();
    std::fs::write(src.join("card.md"), b"card").unwrap();
    std::fs::write(src.join("not_to_use").join("a.pdf"), b"%PDF").unwrap();
    move_dir_with(&src, &dst, other_drive).unwrap();
    assert!(!src.exists());
    assert_eq!(names(&dst), ["card.md", "not_to_use"]);
    assert_eq!(std::fs::read(dst.join("card.md")).unwrap(), b"card");
    assert_eq!(std::fs::read(dst.join("not_to_use").join("a.pdf")).unwrap(), b"%PDF");
    assert!(dst.join("not_to_use").join("empty").is_dir());
    // no partial copy is left beside it
    assert_eq!(names(dst.parent().unwrap()), ["paper"]);
}

// scenario: ingest-runs/Move that fails keeps the paper
#[test]
fn a_folder_that_cannot_be_moved_stays_whole() {
    let tmp = Scratch::new("move-dir-fails");
    let src = tmp.path().join("paper");
    std::fs::create_dir_all(&src).unwrap();
    std::fs::write(src.join("card.md"), b"card").unwrap();
    // the destination's parent does not exist, so the copy fails
    let err = move_dir_with(&src, &tmp.path().join("none").join("paper"), other_drive).unwrap_err();
    assert!(err.contains("cannot copy"), "{err}");
    // another error than "other drive" is returned, with no copy tried
    let refused = |_: &Path, _: &Path| Err(std::io::Error::other("refused"));
    assert_eq!(move_dir_with(&src, &tmp.path().join("b"), refused).unwrap_err(), "refused");
    // an existing folder is never replaced
    std::fs::create_dir(tmp.path().join("taken")).unwrap();
    assert!(move_dir_with(&src, &tmp.path().join("taken"), other_drive).unwrap_err().contains("already exists"));
    assert_eq!(std::fs::read(src.join("card.md")).unwrap(), b"card");
    assert_eq!(names(tmp.path()), ["paper", "taken"]);
}

// scenario: paper-conversion/Oversized or non-PDF file is refused
#[test]
fn an_unusable_file_is_refused_before_any_upload() {
    let tmp = base("unusable");
    // in a converted paper's folder, where a supplement (--si) is accepted too
    let dir = tmp.path().join("papers").join(FOLDER);
    std::fs::write(dir.join(format!("{FOLDER}.lite.md")), "<!-- PDF page 1 -->\n").unwrap();
    std::fs::write(dir.join("empty.pdf"), b"").unwrap();
    std::fs::write(dir.join("text.pdf"), b"plain text").unwrap();
    // a PDF header, then one byte over the limit (the file is sparse where the disk allows it)
    std::fs::write(dir.join("big.pdf"), b"%PDF-1.7 fake").unwrap();
    std::fs::OpenOptions::new().write(true).open(dir.join("big.pdf")).unwrap().set_len(PDF_MAX_BYTES + 1).unwrap();
    let before = names(&dir);
    for (file, why) in
        [("empty.pdf", "The PDF is empty"), ("text.pdf", "Not a PDF"), ("big.pdf", "Mistral accepts at most")]
    {
        for si in [false, true] {
            let calls = Rc::new(RefCell::new(Calls::default()));
            let mut fake =
                Fake { markdowns: new_paper(), calls: calls.clone(), total: Ok(5), biblio: FakeBiblio::default() };
            let pdf = dir.join(file).to_string_lossy().into_owned();
            let mut argv = vec![pdf.as_str(), "--no-resolve", "--no-color"];
            if si {
                argv.push("--si");
            }
            let (mut o, mut e) = (Vec::new(), Vec::new());
            let code = run(&args(&argv), &mut fake, &mut o, &mut e);
            let text = String::from_utf8_lossy(&o).into_owned() + &String::from_utf8_lossy(&e);
            assert_ne!(code, 0, "{file} si={si}: {text}");
            assert!(text.contains(why), "{file} si={si}: {text}");
            assert_eq!((calls.borrow().uploads, calls.borrow().requests.len()), (0, 0), "{file} si={si}");
            assert_eq!(names(&dir), before);
        }
    }
}

// test_dedup.py: test_guard_stops_after_three_pages
// scenario: paper-conversion/Duplicate stops after three pages
#[test]
fn the_guard_stops_after_three_pages() {
    let tmp = base("stops");
    let papers = tmp.path().join("papers");
    let mut before = names(&papers);
    let (code, calls, text) = run_fake(tmp.path(), paper(), &[], Ok(5));
    assert_eq!(code, EXIT_DUPLICATE);
    assert_eq!(calls.borrow().requests, vec![Some(Pages::List(vec![0, 1, 2]))]);
    assert_eq!(calls.borrow().deleted, 1);
    assert!(papers.join("loose.pdf").is_file());
    before.push("loose.pdf".into());
    before.sort();
    assert_eq!(names(&papers), before);
    assert!(text.contains("Gao_2020") && text.contains("3 page(s) billed"), "{text}");
}

// test_dedup.py: test_guard_converts_the_rest_without_paying_a_page_twice
// scenario: paper-conversion/New paper pays each page once
// scenario: paper-conversion/Original PDF is kept
#[test]
fn the_guard_converts_the_rest_without_paying_a_page_twice() {
    let tmp = base("rest");
    let (code, calls, text) = run_fake(tmp.path(), new_paper(), &[], Ok(5));
    assert_eq!(code, 0, "{text}");
    assert_eq!(calls.borrow().requests, vec![Some(Pages::List(vec![0, 1, 2])), Some(Pages::List(vec![3, 4]))]);
    assert_eq!(calls.borrow().uploads, 1);
    let papers = tmp.path().join("papers");
    let folders: Vec<String> = names(&papers).into_iter().filter(|n| n.starts_with("2024_")).collect();
    assert_eq!(folders.len(), 1, "{text}");
    let raw = Value::parse(&std::fs::read_to_string(papers.join(&folders[0]).join("assets").join("ocr.json")).unwrap())
        .unwrap();
    let indexes: Vec<i128> =
        raw.get("pages").unwrap().as_arr().unwrap().iter().map(|p| p.get("index").unwrap().as_int().unwrap()).collect();
    assert_eq!(indexes, vec![0, 1, 2, 3, 4]);
    assert_eq!(raw.get("usage_info").unwrap().get("pages_processed"), Some(&Value::Int(5)));
    // the paper is renamed and its PDF moved; the saved copy of the response is gone
    assert!(papers.join(&folders[0]).join(ORIGINALS).join(format!("{}.pdf", folders[0])).is_file());
    assert!(!names(&papers).iter().any(|n| n.contains(".ocr-")));
}

// test_dedup.py: test_guard_short_paper_needs_one_request
// scenario: paper-conversion/Short paper needs one request
#[test]
fn a_short_paper_needs_one_request() {
    let tmp = base("short");
    let (code, calls, _) = run_fake(tmp.path(), new_paper()[..2].to_vec(), &[], Ok(2));
    assert_eq!(code, 0);
    assert_eq!(calls.borrow().requests, vec![Some(Pages::List(vec![0, 1]))]);
}

// test_dedup.py: test_allow_duplicate_converts_in_one_request
// scenario: paper-conversion/Allowed duplicate converts in one request
#[test]
fn allow_duplicate_converts_in_one_request() {
    let tmp = base("allow");
    let (code, calls, _) = run_fake(tmp.path(), paper(), &["--allow-duplicate"], Ok(5));
    assert_eq!(code, 0);
    assert_eq!(calls.borrow().requests, vec![None]);
}

// test_dedup.py: test_guard_off_when_the_user_picks_pages
// scenario: paper-conversion/Chosen pages switch the check off
#[test]
fn the_guard_is_off_when_the_user_picks_pages() {
    let tmp = base("pages");
    let (_, calls, _) = run_fake(tmp.path(), paper(), &["--pages", "0-1"], Ok(5));
    assert_eq!(calls.borrow().requests, vec![Some(Pages::Spec("0-1".into()))]);
}

// test_dedup.py: test_guard_unknown_page_count_warns_and_converts
// scenario: paper-conversion/Unknown page count only warns
#[test]
fn an_unknown_page_count_warns_and_converts() {
    let tmp = base("unknown");
    let (code, calls, text) = run_fake(tmp.path(), new_paper(), &[], Err("unreadable PDF (Invalid)".into()));
    assert_eq!(code, 0);
    assert_eq!(calls.borrow().requests, vec![None]);
    assert!(text.contains("Duplicate check before the full OCR skipped: unreadable PDF (Invalid)."), "{text}");
}

// scenario: paper-conversion/Second run does nothing
// scenario: paper-conversion/Dry run writes nothing
#[test]
fn a_second_run_does_nothing_and_dry_run_writes_nothing() {
    let tmp = base("again");
    let (code, _, _) = run_fake(tmp.path(), new_paper(), &["--no-rename"], Ok(5));
    assert_eq!(code, 0);
    let papers = tmp.path().join("papers");
    let pdf = papers.join("loose").join(ORIGINALS).join("loose.pdf");
    assert!(pdf.is_file());
    let calls = Rc::new(RefCell::new(Calls::default()));
    let mut fake = Fake { markdowns: new_paper(), calls: calls.clone(), total: Ok(5), biblio: FakeBiblio::default() };
    let (mut out, mut err) = (Vec::new(), Vec::new());
    let old = papers.join("loose.pdf").to_string_lossy().into_owned();
    assert_eq!(run(&args(&[&old]), &mut fake, &mut out, &mut err), 0);
    assert!(String::from_utf8_lossy(&out).contains("Already converted"));
    assert_eq!(calls.borrow().uploads, 0);
    // a loose PDF in dry run: plan lines only
    std::fs::write(papers.join("other.pdf"), b"%PDF-1.7 x").unwrap();
    let before = names(&papers);
    let mut out = Vec::new();
    let other = papers.join("other.pdf").to_string_lossy().into_owned();
    assert_eq!(run(&args(&[&other, "--dry-run"]), &mut fake, &mut out, &mut err), 0);
    let text = String::from_utf8_lossy(&out);
    assert!(text.contains("· Would upload other.pdf (10 B) to Mistral and run mistral-ocr-latest"), "{text}");
    assert!(text.contains("· Would OCR the first 3 pages first"), "{text}");
    assert_eq!(names(&papers), before);
    assert_eq!(calls.borrow().uploads, 0);
}

// scenario: paper-conversion/Failure after the OCR names the rebuild command
#[test]
fn a_failure_after_the_ocr_names_the_from_json_command() {
    let tmp = base("recover");
    // a response with no page: the conversion fails after the paid call
    let calls = Rc::new(RefCell::new(Calls::default()));
    let mut fake = Fake { markdowns: Vec::new(), calls, total: Ok(0), biblio: FakeBiblio::default() };
    let pdf = tmp.path().join("papers").join("loose.pdf");
    std::fs::write(&pdf, b"%PDF-1.7 fake").unwrap();
    let (mut out, mut err) = (Vec::new(), Vec::new());
    let p = pdf.to_string_lossy().into_owned();
    assert_eq!(run(&args(&[&p, "--allow-duplicate"]), &mut fake, &mut out, &mut err), 1);
    let (out, err) = (String::from_utf8_lossy(&out), String::from_utf8_lossy(&err));
    assert!(err.contains("Error: OCR response has no pages; nothing was written."), "{err}");
    assert!(out.contains("Rebuild without a new API call:\n  merlit ocr \""), "{out}");
    assert!(names(&tmp.path().join("papers")).iter().any(|n| n.starts_with("loose.ocr-")));
}

#[test]
fn a_batch_reports_each_pdf_and_from_json_path_needs_one() {
    let tmp = base("batch");
    let papers = tmp.path().join("papers");
    let mut fake = Fake { markdowns: Vec::new(), calls: Rc::default(), total: Ok(0), biblio: FakeBiblio::default() };
    let pattern = papers.join("*.pdf").to_string_lossy().into_owned();
    let (mut out, mut err) = (Vec::new(), Vec::new());
    assert_eq!(run(&args(&[&pattern, "--dry-run"]), &mut fake, &mut out, &mut err), 1);
    assert!(String::from_utf8_lossy(&err).contains("Error: No PDF matches"));
    std::fs::write(papers.join("a.pdf"), b"%PDF-1.7 a").unwrap();
    std::fs::write(papers.join("b.PDF"), b"%PDF-1.7 b").unwrap();
    let (mut out, mut err) = (Vec::new(), Vec::new());
    assert_eq!(run(&args(&[&pattern, "--dry-run"]), &mut fake, &mut out, &mut err), 0);
    let text = String::from_utf8_lossy(&out);
    if cfg!(windows) {
        assert!(text.contains("\n== [1/2] a.pdf") && text.contains("\n== [2/2] b.PDF"), "{text}");
        assert!(text.contains("Batch: 0 converted, 2 previewed, 0 failed"), "{text}");
    }
    let (mut out, mut err) = (Vec::new(), Vec::new());
    // two PDFs (the glob is case-sensitive off Windows, as Python's: `*.pdf` misses b.PDF there)
    let both = if cfg!(windows) { pattern.clone() } else { papers.join("*.*").to_string_lossy().into_owned() };
    assert_eq!(run(&args(&[&both, "--from-json", "x.json"]), &mut fake, &mut out, &mut err), 2);
}

// test_ocr_crossref.py: test_paper_identity_uses_the_client_and_falls_back_to_the_text
#[test]
fn paper_identity_uses_the_client_and_falls_back_to_the_text() {
    let page = "# Water radiolysis at high dose rate\n\nJohn Smith, Ann Lee\n\ndoi:10.1000/abc 2020";
    let d = doc(&[page], 0, 0);
    let work = Value::parse(r#"{"title": ["Water radiolysis at high dose rate"], "issued": {"date-parts": [[2020]]}, "author": [{"family": "Smith", "sequence": "first"}]}"#).unwrap();
    let mut fake = FakeBiblio { works: vec![("10.1000/abc".into(), Ok(work))], ..Default::default() };
    assert_eq!(
        paper_identity(&d, true, &mut fake),
        Some(("Water radiolysis at high dose rate".into(), 2020, Some("Smith".into())))
    );
    assert_eq!(fake.calls, vec!["work 10.1000/abc"]);
    let mut down = FakeBiblio { works: vec![("10.1000/abc".into(), Err(http(None)))], ..Default::default() };
    let (title, year, _) = paper_identity(&d, true, &mut down).unwrap();
    assert_eq!((title.as_str(), year), ("Water radiolysis at high dose rate", 2020));
    // offline (a dry run): Crossref is not asked
    let mut quiet = FakeBiblio::default();
    assert!(paper_identity(&d, false, &mut quiet).is_some() && quiet.calls.is_empty());
}

// test_ocr_crossref.py: test_the_command_line_takes_no_cache
#[test]
fn the_command_line_takes_no_cache_and_a_bare_from_json() {
    assert!(args(&["x.pdf", "--no-cache"]).no_cache);
    assert!(!args(&["x.pdf"]).no_cache);
    assert_eq!(args(&["x.pdf", "--from-json"]).from_json.as_deref(), Some(""));
    assert_eq!(args(&["--from-json", "r.json", "x.pdf"]).from_json.as_deref(), Some("r.json"));
    assert!(args(&["x.pdf", "--no-lite"]).no_lite && !args(&["x.pdf", "--no-lite", "--lite"]).no_lite);
}

// test_lite.py: test_full_markdown_copy_has_no_markers
#[test]
fn the_full_markdown_copy_has_no_markers() {
    assert_eq!(from_originals("<!-- page 1 -->\n\n![a](assets/x.jpeg)\n"), "![a](../assets/x.jpeg)\n");
}

#[test]
fn trim_md_writes_the_lite_file_and_its_statistics() {
    let tmp = Scratch::new("trim");
    let p = tmp.path().join("paper.md");
    let text: String = "# T\n\n".to_string()
        + &(0..5).map(|i| format!("Para {i}.\n\nRunning head\n\n")).collect::<String>()
        + "## Acknowledgements\n\nThanks.\n";
    std::fs::write(&p, text).unwrap();
    let mut out = Vec::new();
    trim_md(std::slice::from_ref(&p), &mut out).unwrap();
    // what mistral-trim-md.py printed for this file
    assert_eq!(
        String::from_utf8(out).unwrap(),
        "paper.md: 149 -> 49 (67% smaller)\n    cut sections: ['## Acknowledgements']\n    x5  Running head\n"
    );
    let lite = std::fs::read_to_string(tmp.path().join("paper_lite.md")).unwrap();
    assert!(lite.contains("Para 4.") && !lite.contains("Thanks") && !lite.contains("Running head"));
}

#[test]
fn glob_and_inputs() {
    let tmp = Scratch::new("glob");
    let d = tmp.path();
    for n in ["a.pdf", "b.pdf", ".hidden.pdf", "c.txt"] {
        std::fs::write(d.join(n), b"x").unwrap();
    }
    let (pdfs, failures) =
        expand_inputs(&[d.join("*.pdf").to_string_lossy().into_owned(), d.to_string_lossy().into_owned()]);
    let got: Vec<String> = pdfs.iter().map(|p| name_of(p)).collect();
    assert_eq!(got[..2], ["a.pdf".to_string(), "b.pdf".to_string()]);
    assert!(failures.is_empty());
    assert!(!got.contains(&".hidden.pdf".to_string()) || got.len() == 3);
    assert_eq!(human_size(10), "10 B");
    assert_eq!(human_size(1536), "1.5 KiB");
    assert_eq!(human_size(50 * 1024 * 1024), "50.0 MiB");
}

#[test]
fn a_held_file_is_access_denied_or_a_sharing_or_lock_violation() {
    use std::io::{Error, ErrorKind};
    assert!(held(&Error::from(ErrorKind::PermissionDenied)));
    if cfg!(windows) {
        // ERROR_SHARING_VIOLATION, ERROR_LOCK_VIOLATION: Python's PermissionError on Windows
        assert!(held(&Error::from_raw_os_error(32)) && held(&Error::from_raw_os_error(33)));
    }
    assert!(!held(&Error::from(ErrorKind::NotFound)));
}
