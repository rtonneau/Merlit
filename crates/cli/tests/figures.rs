//! `literarthur figures prepare`: the Working project of a synthetic paper (a figures.yaml, an
//! ocr.json with image boxes, a small PDF in a fake PDF store), read back with digiplot-core.

use std::path::PathBuf;
use std::process::Command;

use digiplot_core::{Figure, Project, ProjectFile, RecordType, Source};
use literarthur_cli::figures::{prepare, WORKING_DIR};

const FOLDER: &str = "2099_Testauthor_synthetic_paper";
const KEY: &str = "Testauthor_2099";
const MACHINE: &str = "TESTPC";

const FIGURES_YAML: &str = r#"schema_version: 1
figures:
  - id: img-0.jpeg
    page: 2
    name: "Fig. 1"
    kind: line
    panels: ["a", "b"]
    hint: gvalue
  - id: img-1.jpeg
    page: 1
    name: "Fig. 2"
    kind: scatter
    hint: none
  - id: si-img-0.jpeg
    source: si
    page: 1
    name: "Fig. S1"
    kind: bar
    hint: rate
"#;

/// A valid PDF of `pages` blank 200x300 pt pages.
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

/// An OCR response of a 100x150 px page (half of the PDF's points) holding the images `(index, id, box)`.
fn ocr(images: &[(usize, &str, [i64; 4])]) -> String {
    let pages: Vec<String> = images
        .iter()
        .map(|(index, id, b)| {
            format!(
                r#"{{"index": {index}, "dimensions": {{"dpi": 36, "height": 150, "width": 100}}, "images": [{{"id": "{id}", "top_left_x": {}, "top_left_y": {}, "bottom_right_x": {}, "bottom_right_y": {}}}]}}"#,
                b[0], b[1], b[2], b[3]
            )
        })
        .collect();
    format!(r#"{{"pages": [{}]}}"#, pages.join(","))
}

/// A small valid image. The OCR images are JPEG in the base; digiplot sniffs the content, so a PNG
/// under the same name serves the fallback test.
fn small_image() -> Vec<u8> {
    hayro::vello_cpu::Pixmap::new(12, 8).into_png().unwrap()
}

struct Env {
    base: PathBuf,
    repo: PathBuf,
}

/// A repo with the synthetic paper; `with_pdf` also fills the PDF store (main 3 pages, SI 1 page).
fn env(name: &str, with_pdf: bool) -> Env {
    let base = std::env::temp_dir().join(format!("literarthur-figures-it-{name}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&base);
    let repo = base.join("repo");
    let paper = repo.join("papers").join(FOLDER);
    std::fs::create_dir_all(paper.join("assets")).unwrap();
    std::fs::write(repo.join("tags.toml"), "[tags]\n").unwrap();
    std::fs::write(paper.join("card.md"), format!("---\nkey: {KEY}\nyear: 2099\ntitle: Synthetic\n---\n")).unwrap();
    std::fs::write(paper.join("figures.yaml"), FIGURES_YAML).unwrap();
    std::fs::write(paper.join("assets").join("ocr.json"), ocr(&[(1, "img-0.jpeg", [20, 30, 60, 90]), (0, "img-1.jpeg", [10, 10, 50, 50])])).unwrap();
    std::fs::write(paper.join("assets").join("ocr.si.json"), ocr(&[(0, "si-img-0.jpeg", [0, 0, 100, 150])])).unwrap();
    for id in ["img-0.jpeg", "img-1.jpeg", "si-img-0.jpeg"] {
        std::fs::write(paper.join("assets").join(id), small_image()).unwrap();
    }
    if with_pdf {
        let store = base.join("store");
        let dir = store.join("papers").join(FOLDER).join("not_to_use");
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(dir.join("synthetic.pdf"), pdf(3)).unwrap();
        std::fs::write(dir.join("synthetic.si.pdf"), pdf(1)).unwrap();
        let settings = repo.join("env").join(MACHINE);
        std::fs::create_dir_all(&settings).unwrap();
        std::fs::write(settings.join("settings.toml"), format!("pdf_store = '{}'\n", store.display().to_string().replace('\\', "/"))).unwrap();
    }
    Env { base, repo }
}

fn open(e: &Env) -> (ProjectFile, Project) {
    ProjectFile::open(&e.repo.join(WORKING_DIR).join(format!("{FOLDER}.digiplot"))).unwrap()
}

fn figure<'a>(p: &'a Project, slug: &str) -> &'a Figure {
    p.figures.iter().find(|f| f.slug == slug).unwrap_or_else(|| panic!("no figure {slug}: {:?}", p.figures.iter().map(|f| &f.slug).collect::<Vec<_>>()))
}

#[test]
fn prepare_builds_one_figure_per_panel_with_crops_and_metadata() {
    let e = env("full", true);
    let done = prepare(&e.repo, MACHINE, FOLDER, &[]).unwrap();
    assert_eq!(done.added, ["img-0-a", "img-0-b", "img-1", "si-img-0"]);
    assert!(done.kept.is_empty() && done.warnings.is_empty(), "{:?}", done.warnings);

    let (_, p) = open(&e);
    assert_eq!(p.name, FOLDER);
    assert_eq!(p.shared.paper.as_deref(), Some(KEY));
    let slugs: Vec<&str> = p.figures.iter().map(|f| f.slug.as_str()).collect();
    assert_eq!(slugs, ["img-0-a", "img-0-b", "img-1", "si-img-0"]);

    // 300 dpi: 200x300 pt is 833x1250 px, the OCR page 100x150 px (8.33 px per OCR px). The box
    // 20..60 x 30..90 plus 6 px a side is 52x72 OCR px, about 433x600.
    let a = figure(&p, "img-0-a");
    assert!((a.image_width as i64 - 433).abs() <= 3 && (a.image_height as i64 - 600).abs() <= 3, "{}x{}", a.image_width, a.image_height);
    assert_eq!((figure(&p, "img-0-b").image_width, figure(&p, "img-0-b").image_height), (a.image_width, a.image_height));
    // a box covering the whole page is the whole 300 dpi page (the margin falls outside it)
    let si = figure(&p, "si-img-0");
    assert!((si.image_width as i64 - 833).abs() <= 2 && (si.image_height as i64 - 1250).abs() <= 2, "{}x{}", si.image_width, si.image_height);

    let m = &a.metadata;
    assert_eq!((m.paper.as_deref(), m.page, m.source, m.figure.as_deref(), m.record_type), (Some(KEY), Some(2), Some(Source::Main), Some("Fig. 1 a"), Some(RecordType::Gvalue)));
    assert_eq!(figure(&p, "img-0-b").metadata.figure.as_deref(), Some("Fig. 1 b"));
    // hint none: no record type
    let m = &figure(&p, "img-1").metadata;
    assert_eq!((m.page, m.figure.as_deref(), m.record_type), (Some(1), Some("Fig. 2"), None));
    let m = &si.metadata;
    assert_eq!((m.source, m.page, m.record_type), (Some(Source::Si), Some(1), Some(RecordType::Rate)));
    // the image copies are on disk
    assert!(e.repo.join(WORKING_DIR).join(format!("{FOLDER}.digiplot")).join("figures").join("img-0-a").join("image.png").is_file());
    let _ = std::fs::remove_dir_all(e.base);
}

#[test]
fn without_the_pdf_store_the_ocr_image_is_used_with_a_warning() {
    let e = env("fallback", false);
    let done = prepare(&e.repo, MACHINE, KEY, &["img-1".to_string()]).unwrap();
    assert_eq!(done.added, ["img-1"]);
    assert_eq!(done.warnings.len(), 1, "{:?}", done.warnings);
    assert!(done.warnings[0].starts_with("img-1.jpeg:") && done.warnings[0].contains("assets/img-1.jpeg"), "{:?}", done.warnings);
    let (_, p) = open(&e);
    assert_eq!(p.figures.len(), 1);
    assert_eq!((p.figures[0].image_width, p.figures[0].image_height), (12, 8));
    assert_eq!(p.figures[0].metadata.figure.as_deref(), Some("Fig. 2"));
    let _ = std::fs::remove_dir_all(e.base);
}

#[test]
fn rerun_adds_only_missing_figures_and_keeps_edits() {
    let e = env("rerun", true);
    prepare(&e.repo, MACHINE, FOLDER, &["img-0".to_string()]).unwrap();
    // the user edits a Figure in digiplot
    let (mut file, mut p) = open(&e);
    p.figure_mut(0).unwrap().metadata.note = Some("read off to 2 %".into());
    p.figure_mut(0).unwrap().metadata.figure = Some("Fig. 1(a)".into());
    file.save_checked(&p).unwrap();

    let done = prepare(&e.repo, MACHINE, FOLDER, &[]).unwrap();
    assert_eq!(done.kept, ["img-0-a", "img-0-b"]);
    assert_eq!(done.added, ["img-1", "si-img-0"]);
    let (_, p) = open(&e);
    assert_eq!(p.figures.len(), 4);
    assert_eq!(figure(&p, "img-0-a").metadata.note.as_deref(), Some("read off to 2 %"));
    assert_eq!(figure(&p, "img-0-a").metadata.figure.as_deref(), Some("Fig. 1(a)"));

    // nothing missing: nothing written
    let done = prepare(&e.repo, MACHINE, FOLDER, &[]).unwrap();
    assert!(done.added.is_empty() && done.kept.len() == 4);
    let _ = std::fs::remove_dir_all(e.base);
}

#[test]
fn the_command_prepares_and_refuses_an_unknown_figure() {
    let e = env("cli", true);
    let run = |args: &[&str]| {
        Command::new(env!("CARGO_BIN_EXE_literarthur")).arg("--root").arg(&e.repo).args(["figures", "prepare"]).args(args).env("COMPUTERNAME", MACHINE).output().unwrap()
    };
    let o = run(&[KEY, "img-1.jpeg"]);
    let out = String::from_utf8_lossy(&o.stdout);
    assert!(o.status.success() && out.contains("added 1 figure(s): img-1"), "{out}{}", String::from_utf8_lossy(&o.stderr));
    let o = run(&[KEY, "img-9"]);
    assert!(!o.status.success() && String::from_utf8_lossy(&o.stderr).contains("no figure \"img-9\""), "{}", String::from_utf8_lossy(&o.stderr));
    let _ = std::fs::remove_dir_all(&e.base);
}

#[test]
fn open_needs_digiplot_exe_then_launches_through_the_seam() {
    use literarthur_cli::figures::open;
    let e = env("open", true);
    let none = |_: &std::path::Path, _: &[&std::ffi::OsStr]| -> std::io::Result<()> { panic!("must not launch") };
    // unset: the error names the setting, and nothing is prepared
    let err = open(&e.repo, MACHINE, KEY, &[], &mut { none }).unwrap_err();
    assert!(err.contains("digiplot_exe is not set"), "{err}");
    assert!(!e.repo.join(WORKING_DIR).exists());
    // set to a missing file
    let settings = e.repo.join("env").join(MACHINE).join("settings.toml");
    let base = std::fs::read_to_string(&settings).unwrap();
    std::fs::write(&settings, format!("{base}digiplot_exe = 'C:/nope/digiplot.exe'\n")).unwrap();
    let err = open(&e.repo, MACHINE, KEY, &[], &mut { none }).unwrap_err();
    assert!(err.contains("digiplot_exe") && err.contains("not a file"), "{err}");
    // set to a file: the seam gets the exe, --control 7994 and the Working project
    let exe = e.base.join("fake-digiplot.exe");
    std::fs::write(&exe, b"").unwrap();
    std::fs::write(&settings, format!("{base}digiplot_exe = '{}'\n", exe.display().to_string().replace('\\', "/"))).unwrap();
    let mut seen: Vec<String> = Vec::new();
    let mut launch = |x: &std::path::Path, args: &[&std::ffi::OsStr]| {
        seen.push(x.display().to_string());
        seen.extend(args.iter().map(|a| a.to_string_lossy().into_owned()));
        Ok(())
    };
    let o = open(&e.repo, MACHINE, KEY, &["img-1".to_string()], &mut launch).unwrap();
    assert_eq!(seen.len(), 4, "{seen:?}");
    assert_eq!(seen[1..3], ["--control", "7994"]);
    assert!(seen[3].ends_with(&format!("{FOLDER}.digiplot")), "{seen:?}");
    assert_eq!(o.pick, vec![("img-1".to_string(), "Fig. 2".to_string())]);
    assert!(o.report().contains("pick the Figure \"Fig. 2\" (img-1)"), "{}", o.report());
    let _ = std::fs::remove_dir_all(&e.base);
}
