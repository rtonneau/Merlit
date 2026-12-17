//! `merlit page` end to end, ported one for one from tests/test_page.py: a synthetic repo and
//! paper folder in a temp directory, the binary run with `--root` and a private temp directory.

use std::path::PathBuf;
use std::process::{Command, Output};

const FOLDER: &str = "2099_Testauthor_synthetic_paper";
const KEY: &str = "Testauthor_2099";
const MACHINE: &str = "TESTPC";

struct Env {
    base: PathBuf,
    repo: PathBuf,
    store: PathBuf,
    tmp: PathBuf,
}

/// A valid PDF of `pages` blank 200x300 pages (the cross-reference table is computed).
fn pdf(pages: usize) -> Vec<u8> {
    let mut objs: Vec<String> = vec!["<< /Type /Catalog /Pages 2 0 R >>".into()];
    let kids: Vec<String> = (0..pages).map(|i| format!("{} 0 R", 3 + i)).collect();
    objs.push(format!("<< /Type /Pages /Kids [{}] /Count {pages} >>", kids.join(" ")));
    for _ in 0..pages {
        objs.push("<< /Type /Page /Parent 2 0 R /MediaBox [0 0 200 300] >>".into());
    }
    let mut out = b"%PDF-1.4\n".to_vec();
    let mut offsets = vec![];
    for (i, o) in objs.iter().enumerate() {
        offsets.push(out.len());
        out.extend(format!("{} 0 obj\n{o}\nendobj\n", i + 1).bytes());
    }
    let xref = out.len();
    out.extend(format!("xref\n0 {}\n0000000000 65535 f \n", objs.len() + 1).bytes());
    for off in offsets {
        out.extend(format!("{off:010} 00000 n \n").bytes());
    }
    out.extend(format!("trailer\n<< /Size {} /Root 1 0 R >>\nstartxref\n{xref}\n%%EOF\n", objs.len() + 1).bytes());
    out
}

/// (fake repo root, the same root again, private temp dir) with a 3-page PDF for KEY.
fn env(name: &str) -> Env {
    let base = std::env::temp_dir().join(format!("merlit-page-it-{name}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&base);
    let repo = base.join("repo");
    std::fs::create_dir_all(repo.join("papers").join(FOLDER)).unwrap();
    std::fs::write(
        repo.join("papers").join(FOLDER).join("card.md"),
        format!("---\nkey: {KEY}\nyear: 2099\ntitle: Synthetic\n---\n"),
    )
    .unwrap();
    let store = repo.clone();
    let dir = store.join("papers").join(FOLDER).join("not_to_use");
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(dir.join("synthetic.pdf"), pdf(3)).unwrap();
    let tmp = base.join("tmp");
    std::fs::create_dir_all(&tmp).unwrap();
    Env { base, repo, store, tmp }
}

fn page(e: &Env, args: &[&str]) -> Output {
    Command::new(env!("CARGO_BIN_EXE_merlit"))
        .arg("--root")
        .arg(&e.repo)
        .arg("page")
        .args(args)
        .env("COMPUTERNAME", MACHINE)
        .env("TMP", &e.tmp)
        .env("TEMP", &e.tmp)
        .env("TMPDIR", &e.tmp)
        .output()
        .unwrap()
}

fn out(o: &Output) -> String {
    String::from_utf8_lossy(&o.stdout).replace("\r\n", "\n")
}

fn err(o: &Output) -> String {
    String::from_utf8_lossy(&o.stderr).replace("\r\n", "\n")
}

fn add_si_pdf(e: &Env, pages: usize) {
    std::fs::write(e.store.join("papers").join(FOLDER).join("not_to_use").join("synthetic.si.pdf"), pdf(pages))
        .unwrap();
}

fn png_line(o: &Output) -> PathBuf {
    PathBuf::from(out(o).lines().find_map(|l| l.strip_prefix("PNG: ")).expect("a PNG: line"))
}

fn done(e: Env) {
    let _ = std::fs::remove_dir_all(e.base);
}

// test_prints_pdf_path_and_page
#[test]
fn prints_pdf_path_and_page() {
    let e = env("prints");
    let o = page(&e, &[KEY, "2"]);
    assert!(o.status.success(), "{}", err(&o));
    let text = out(&o);
    let want = e.store.join("papers").join(FOLDER).join("not_to_use").join("synthetic.pdf");
    assert!(text.contains(&want.display().to_string()), "{text}");
    assert!(text.contains("PDF p. 2 of 3"));
    assert!(!text.contains("PNG"));
    done(e);
}

// test_page_out_of_range_is_refused[0, 4]
#[test]
fn page_out_of_range_is_refused() {
    let e = env("range");
    for n in ["0", "4"] {
        let o = page(&e, &[KEY, n]);
        assert_eq!(o.status.code(), Some(1), "page {n}");
        assert!(err(&o).contains("out of range"), "{}", err(&o));
    }
    done(e);
}

// test_unknown_key_and_missing_pdf_are_refused
#[test]
fn unknown_key_and_missing_pdf_are_refused() {
    let e = env("unknown");
    let o = page(&e, &["Nobody_1900", "1"]);
    assert_eq!(o.status.code(), Some(1));
    assert!(err(&o).contains("no paper with key"), "{}", err(&o));
    std::fs::remove_file(e.store.join("papers").join(FOLDER).join("not_to_use").join("synthetic.pdf")).unwrap();
    let o = page(&e, &[KEY, "1"]);
    assert_eq!(o.status.code(), Some(1));
    assert!(err(&o).contains("no PDF"), "{}", err(&o));
    done(e);
}

// test_png_is_rendered_to_temp_dir
#[test]
fn png_is_rendered_to_temp_dir() {
    let e = env("png");
    let o = page(&e, &[KEY, "3", "--png"]);
    assert!(o.status.success(), "{}", err(&o));
    let png = png_line(&o);
    assert!(png.is_file());
    assert_eq!(png.parent().unwrap(), e.tmp);
    let name = png.file_name().unwrap().to_string_lossy().into_owned();
    assert!(name.contains(KEY) && name.contains("p3"), "{name}");
    assert_eq!(&std::fs::read(&png).unwrap()[..8], b"\x89PNG\r\n\x1a\n");
    done(e);
}

// test_si_flag_resolves_the_supplement_pdf
#[test]
fn si_flag_resolves_the_supplement_pdf() {
    let e = env("si");
    add_si_pdf(&e, 2);
    let o = page(&e, &[KEY, "2", "--si"]);
    assert!(o.status.success(), "{}", err(&o));
    let text = out(&o);
    let want = e.store.join("papers").join(FOLDER).join("not_to_use").join("synthetic.si.pdf");
    assert!(text.contains(&want.display().to_string()), "{text}");
    assert!(text.contains("SI p. 2 of 2"));
    // without --si the main PDF is still found, although a supplement sits next to it
    let o = page(&e, &[KEY, "3"]);
    assert!(o.status.success(), "{}", err(&o));
    let text = out(&o);
    assert!(
        text.contains("synthetic.pdf") && !text.contains("synthetic.si.pdf") && text.contains("PDF p. 3 of 3"),
        "{text}"
    );
    done(e);
}

// test_si_page_out_of_range_and_missing_supplement_are_refused
#[test]
fn si_page_out_of_range_and_missing_supplement_are_refused() {
    let e = env("si-refused");
    let o = page(&e, &[KEY, "1", "--si"]);
    assert_eq!(o.status.code(), Some(1));
    assert!(err(&o).contains("no supplement PDF"), "{}", err(&o));
    add_si_pdf(&e, 2);
    let o = page(&e, &[KEY, "3", "--si"]);
    assert_eq!(o.status.code(), Some(1));
    assert!(err(&o).contains("out of range"), "{}", err(&o));
    done(e);
}

// test_si_png_name_differs_from_the_main_one
#[test]
fn si_png_name_differs_from_the_main_one() {
    let e = env("si-png");
    add_si_pdf(&e, 2);
    let o = page(&e, &[KEY, "2", "--si", "--png"]);
    assert!(o.status.success(), "{}", err(&o));
    let png = png_line(&o);
    assert!(png.file_name().unwrap().to_string_lossy().contains("_si_p2") && png.is_file());
    done(e);
}

// A batch's Staging copy leaves the PDFs out: `MERLIT_SOURCE_DATA` names the Data root it was
// made from, and the page tool reads the PDF there (never writing to it).
#[test]
fn a_staging_copy_without_the_pdf_reads_the_source_data_root() {
    let e = env("source");
    let copy = e.base.join("copy");
    std::fs::create_dir_all(copy.join("papers").join(FOLDER)).unwrap();
    std::fs::copy(e.repo.join("papers").join(FOLDER).join("card.md"), copy.join("papers").join(FOLDER).join("card.md"))
        .unwrap();
    let run = |source: Option<&PathBuf>, args: &[&str]| {
        let mut cmd = Command::new(env!("CARGO_BIN_EXE_merlit"));
        cmd.arg("--root")
            .arg(&copy)
            .arg("page")
            .args(args)
            .env("COMPUTERNAME", MACHINE)
            .env("TMP", &e.tmp)
            .env("TEMP", &e.tmp)
            .env("TMPDIR", &e.tmp)
            .env_remove("MERLIT_SOURCE_DATA");
        if let Some(s) = source {
            cmd.env("MERLIT_SOURCE_DATA", s);
        }
        cmd.output().unwrap()
    };
    let o = run(None, &[KEY, "2"]);
    assert!(!o.status.success() && err(&o).contains("no PDF for"), "{}{}", out(&o), err(&o));
    let o = run(Some(&e.repo), &[KEY, "2", "--png"]);
    assert!(o.status.success(), "{}", err(&o));
    let pdf_path =
        std::fs::canonicalize(e.repo.join("papers").join(FOLDER).join("not_to_use").join("synthetic.pdf")).unwrap();
    let shown = out(&o).lines().next().unwrap().trim_start_matches("PDF: ").to_string();
    assert_eq!(std::fs::canonicalize(&shown).unwrap(), pdf_path, "{shown}");
    assert!(out(&o).contains("PDF p. 2 of 3") && png_line(&o).is_file());
    // the copy gained nothing
    assert!(!copy.join("papers").join(FOLDER).join("not_to_use").exists());
    done(e);
}
