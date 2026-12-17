//! `merlit figures prepare`: the Working project of a synthetic paper (a figures.yaml, an
//! ocr.json with image boxes, a small PDF in not_to_use/), read back with digiplot-core; and
//! `merlit figures import` (at the end of the file), on a copy of the fixture paper.

use std::path::PathBuf;
use std::process::Command;

use digiplot_core::{Figure, Project, ProjectFile, RecordType, Source};
use merlit_cli::figures::{prepare, working_dir};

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

/// A repo with the synthetic paper; `with_pdf` also writes the PDFs (main 3 pages, SI 1 page).
fn env(name: &str, with_pdf: bool) -> Env {
    let base = std::env::temp_dir().join(format!("merlit-figures-it-{name}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&base);
    let repo = base.join("repo");
    let paper = repo.join("papers").join(FOLDER);
    std::fs::create_dir_all(paper.join("assets")).unwrap();
    std::fs::write(repo.join("tags.toml"), "[tags]\n").unwrap();
    std::fs::write(paper.join("card.md"), format!("---\nkey: {KEY}\nyear: 2099\ntitle: Synthetic\n---\n")).unwrap();
    std::fs::write(paper.join("figures.yaml"), FIGURES_YAML).unwrap();
    std::fs::write(
        paper.join("assets").join("ocr.json"),
        ocr(&[(1, "img-0.jpeg", [20, 30, 60, 90]), (0, "img-1.jpeg", [10, 10, 50, 50])]),
    )
    .unwrap();
    std::fs::write(paper.join("assets").join("ocr.si.json"), ocr(&[(0, "si-img-0.jpeg", [0, 0, 100, 150])])).unwrap();
    for id in ["img-0.jpeg", "img-1.jpeg", "si-img-0.jpeg"] {
        std::fs::write(paper.join("assets").join(id), small_image()).unwrap();
    }
    if with_pdf {
        let dir = paper.join("not_to_use");
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(dir.join("synthetic.pdf"), pdf(3)).unwrap();
        std::fs::write(dir.join("synthetic.si.pdf"), pdf(1)).unwrap();
    }
    Env { base, repo }
}

fn open(e: &Env) -> (ProjectFile, Project) {
    ProjectFile::open(&working_dir(&e.repo).join(format!("{FOLDER}.digiplot"))).unwrap()
}

fn figure<'a>(p: &'a Project, slug: &str) -> &'a Figure {
    p.figures
        .iter()
        .find(|f| f.slug == slug)
        .unwrap_or_else(|| panic!("no figure {slug}: {:?}", p.figures.iter().map(|f| &f.slug).collect::<Vec<_>>()))
}

// scenario: figure-digitisation/One figure for each panel
#[test]
fn prepare_builds_one_figure_per_panel_with_crops_and_metadata() {
    let e = env("full", true);
    let done = prepare(&e.repo, FOLDER, &[]).unwrap();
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
    assert!(
        (a.image_width as i64 - 433).abs() <= 3 && (a.image_height as i64 - 600).abs() <= 3,
        "{}x{}",
        a.image_width,
        a.image_height
    );
    assert_eq!(
        (figure(&p, "img-0-b").image_width, figure(&p, "img-0-b").image_height),
        (a.image_width, a.image_height)
    );
    // a box covering the whole page is the whole 300 dpi page (the margin falls outside it)
    let si = figure(&p, "si-img-0");
    assert!(
        (si.image_width as i64 - 833).abs() <= 2 && (si.image_height as i64 - 1250).abs() <= 2,
        "{}x{}",
        si.image_width,
        si.image_height
    );

    let m = &a.metadata;
    assert_eq!(
        (m.paper.as_deref(), m.page, m.source, m.figure.as_deref(), m.record_type),
        (Some(KEY), Some(2), Some(Source::Main), Some("Fig. 1 a"), Some(RecordType::Gvalue))
    );
    assert_eq!(figure(&p, "img-0-b").metadata.figure.as_deref(), Some("Fig. 1 b"));
    // hint none: no record type
    let m = &figure(&p, "img-1").metadata;
    assert_eq!((m.page, m.figure.as_deref(), m.record_type), (Some(1), Some("Fig. 2"), None));
    let m = &si.metadata;
    assert_eq!((m.source, m.page, m.record_type), (Some(Source::Si), Some(1), Some(RecordType::Rate)));
    // the image copies are on disk
    assert!(working_dir(&e.repo)
        .join(format!("{FOLDER}.digiplot"))
        .join("figures")
        .join("img-0-a")
        .join("image.png")
        .is_file());
    let _ = std::fs::remove_dir_all(e.base);
}

// scenario: figure-digitisation/Missing PDF falls back to the OCR image
#[test]
fn without_the_pdf_the_ocr_image_is_used_with_a_warning() {
    let e = env("fallback", false);
    let done = prepare(&e.repo, KEY, &["img-1".to_string()]).unwrap();
    assert_eq!(done.added, ["img-1"]);
    assert_eq!(done.warnings.len(), 1, "{:?}", done.warnings);
    assert!(
        done.warnings[0].starts_with("img-1.jpeg:") && done.warnings[0].contains("assets/img-1.jpeg"),
        "{:?}",
        done.warnings
    );
    let (_, p) = open(&e);
    assert_eq!(p.figures.len(), 1);
    assert_eq!((p.figures[0].image_width, p.figures[0].image_height), (12, 8));
    assert_eq!(p.figures[0].metadata.figure.as_deref(), Some("Fig. 2"));
    let _ = std::fs::remove_dir_all(e.base);
}

// scenario: figure-digitisation/Rerun keeps edits
#[test]
fn rerun_adds_only_missing_figures_and_keeps_edits() {
    let e = env("rerun", true);
    prepare(&e.repo, FOLDER, &["img-0".to_string()]).unwrap();
    // the user edits a Figure in digiplot
    let (mut file, mut p) = open(&e);
    p.figure_mut(0).unwrap().metadata.note = Some("read off to 2 %".into());
    p.figure_mut(0).unwrap().metadata.figure = Some("Fig. 1(a)".into());
    file.save_checked(&p).unwrap();

    let done = prepare(&e.repo, FOLDER, &[]).unwrap();
    assert_eq!(done.kept, ["img-0-a", "img-0-b"]);
    assert_eq!(done.added, ["img-1", "si-img-0"]);
    let (_, p) = open(&e);
    assert_eq!(p.figures.len(), 4);
    assert_eq!(figure(&p, "img-0-a").metadata.note.as_deref(), Some("read off to 2 %"));
    assert_eq!(figure(&p, "img-0-a").metadata.figure.as_deref(), Some("Fig. 1(a)"));

    // nothing missing: nothing written
    let done = prepare(&e.repo, FOLDER, &[]).unwrap();
    assert!(done.added.is_empty() && done.kept.len() == 4);
    let _ = std::fs::remove_dir_all(e.base);
}

// scenario: figure-digitisation/Unknown figure is refused
#[test]
fn the_command_prepares_and_refuses_an_unknown_figure() {
    let e = env("cli", true);
    let run = |args: &[&str]| {
        Command::new(env!("CARGO_BIN_EXE_merlit"))
            .arg("--root")
            .arg(&e.repo)
            .args(["figures", "prepare"])
            .args(args)
            .env("COMPUTERNAME", MACHINE)
            .output()
            .unwrap()
    };
    let o = run(&[KEY, "img-1.jpeg"]);
    let out = String::from_utf8_lossy(&o.stdout);
    assert!(
        o.status.success() && out.contains("added 1 figure(s): img-1"),
        "{out}{}",
        String::from_utf8_lossy(&o.stderr)
    );
    let o = run(&[KEY, "img-9"]);
    assert!(
        !o.status.success() && String::from_utf8_lossy(&o.stderr).contains("no figure \"img-9\""),
        "{}",
        String::from_utf8_lossy(&o.stderr)
    );
    let _ = std::fs::remove_dir_all(&e.base);
}

#[test]
fn open_needs_digiplot_exe_then_launches_through_the_seam() {
    use merlit_cli::figures::open;
    let e = env("open", true);
    let none = |_: &std::path::Path, _: &[&std::ffi::OsStr]| -> std::io::Result<()> { panic!("must not launch") };
    // unset: the error names the setting, and nothing is prepared
    let err = open(&e.repo, MACHINE, KEY, &[], &mut { none }).unwrap_err();
    assert!(err.contains("digiplot_exe is not set"), "{err}");
    assert!(!working_dir(&e.repo).exists());
    // set to a missing file
    let settings = e.repo.join("env").join(MACHINE).join("settings.toml");
    std::fs::create_dir_all(settings.parent().unwrap()).unwrap();
    let base = String::new();
    std::fs::write(&settings, format!("{base}digiplot_exe = 'C:/nope/digiplot.exe'\n")).unwrap();
    let err = open(&e.repo, MACHINE, KEY, &[], &mut { none }).unwrap_err();
    assert!(err.contains("digiplot_exe") && err.contains("not a file"), "{err}");
    // set to a file: the seam gets the exe, --control 7994 and the Working project
    let exe = e.base.join("fake-digiplot.exe");
    std::fs::write(&exe, b"").unwrap();
    std::fs::write(&settings, format!("{base}digiplot_exe = '{}'\n", exe.display().to_string().replace('\\', "/")))
        .unwrap();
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

// ---- figures import ------------------------------------------------------------------------
//
// The fixture paper (a card, page markers, a records database) with a figures.yaml of two images,
// its Working project made by `prepare` (the OCR image stands in for the page crop, so no PDF
// store), and a Figure digitised the way the digiplot window would have saved it.

use merlit_cli::figures::{import, ImportArgs};
use merlit_core::figures as list;
use merlit_core::records;

const IMPORT_LIST: &str = r#"schema_version: 1
figures:
  - id: img-0.jpeg
    page: 2
    name: "Fig. 1"
    kind: line
    panels: ["a", "b"]
    hint: gvalue
  - id: img-1.jpeg
    page: 2
    name: "Fig. 2"
    kind: scatter
    hint: none
"#;

/// A temp copy of tests/fixture, removed on drop.
struct Repo {
    root: PathBuf,
}

impl Drop for Repo {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.root);
    }
}

fn copy_dir(from: &std::path::Path, to: &std::path::Path) {
    std::fs::create_dir_all(to).unwrap();
    for e in std::fs::read_dir(from).unwrap().flatten() {
        let dest = to.join(e.file_name());
        if e.file_type().unwrap().is_dir() {
            copy_dir(&e.path(), &dest);
        } else {
            std::fs::copy(e.path(), dest).unwrap();
        }
    }
}

impl Repo {
    /// The fixture paper with the list above, its two OCR images and the Working project (Figures
    /// `img-0-a`, `img-0-b`, `img-1`, none digitised).
    fn new(name: &str) -> Repo {
        let root = std::env::temp_dir().join(format!("merlit-figimport-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        copy_dir(
            &std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
                .parent()
                .unwrap()
                .parent()
                .unwrap()
                .join("tests")
                .join("fixture"),
            &root,
        );
        let repo = Repo { root };
        std::fs::write(repo.paper().join("figures.yaml"), IMPORT_LIST).unwrap();
        for id in ["img-0.jpeg", "img-1.jpeg"] {
            std::fs::write(
                repo.paper().join("assets").join(id),
                hayro::vello_cpu::Pixmap::new(120, 80).into_png().unwrap(),
            )
            .unwrap();
        }
        let done = prepare(&repo.root, KEY, &[]).unwrap();
        assert_eq!(done.added, ["img-0-a", "img-0-b", "img-1"]);
        repo
    }

    fn paper(&self) -> PathBuf {
        self.root.join("papers").join(FOLDER)
    }

    fn text(&self, name: &str) -> String {
        std::fs::read_to_string(self.paper().join(name)).unwrap_or_default()
    }

    /// Edit the saved Working project, as the digiplot window does.
    fn work(&self, edit: impl FnOnce(&mut Project)) {
        let (mut file, mut p) = ProjectFile::open(&working_dir(&self.root).join(format!("{FOLDER}.digiplot"))).unwrap();
        edit(&mut p);
        file.save_checked(&p).unwrap();
    }

    /// Calibrate a Figure (x = (px - 10) / 10, y = (70 - py) / 10), name the units, trace `points`
    /// (pixels) as the dataset `OH`.
    fn digitise(&self, slug: &str, points: &[(f64, f64)]) {
        self.work(|p| {
            let f = p.figures.iter_mut().find(|f| f.slug == slug).unwrap();
            calibrate(f);
            f.metadata.x_condition = Some(digiplot_core::XCondition::Dose);
            f.metadata.x_unit = Some("Gy".into());
            f.metadata.y_unit = Some("molecules/100 eV".into());
            let d = f.add_dataset("OH").unwrap();
            for &(x, y) in points {
                f.add_point(d, x, y).unwrap();
            }
        });
    }

    /// `merlit check --json`: its exit code and the messages of its errors.
    fn check(&self) -> (i32, Vec<String>) {
        let o = Command::new(env!("CARGO_BIN_EXE_merlit"))
            .arg("--root")
            .arg(&self.root)
            .args(["check", "--json"])
            .output()
            .unwrap();
        let found: serde_json::Value =
            serde_json::from_slice(&o.stdout).unwrap_or_else(|_| panic!("{}", String::from_utf8_lossy(&o.stdout)));
        (
            o.status.code().unwrap(),
            found["errors"].as_array().unwrap().iter().map(|e| e["message"].as_str().unwrap().to_string()).collect(),
        )
    }

    fn list(&self) -> list::FigureList {
        list::load(&self.text("figures.yaml"), Some(KEY)).unwrap()
    }

    fn record_ids(&self) -> Vec<String> {
        records::parse(&self.text("records.yaml")).0.records().iter().filter_map(|r| r.id().map(String::from)).collect()
    }
}

fn calibrate(f: &mut Figure) {
    use digiplot_core::{CalibrationPoint, CalibrationSlot::*};
    for (slot, px, py, value) in
        [(X1, 10.0, 70.0, 0.0), (X2, 110.0, 70.0, 10.0), (Y1, 10.0, 70.0, 0.0), (Y2, 10.0, 10.0, 6.0)]
    {
        f.calibration.set_point(slot, CalibrationPoint { px, py, value }).unwrap();
    }
}

/// Three points: (1, 1), (5, 3), (9, 5) in data values.
const POINTS: [(f64, f64); 3] = [(20.0, 60.0), (60.0, 40.0), (100.0, 20.0)];

fn args(id: &str, panel: Option<&str>) -> ImportArgs {
    ImportArgs {
        paper: KEY.into(),
        id: id.into(),
        panel: panel.map(String::from),
        method: "manual".into(),
        ..ImportArgs::default()
    }
}

// scenario: figure-digitisation/Import stores files, records and block
#[test]
fn import_stores_the_files_the_records_and_the_block() {
    let r = Repo::new("stores");
    r.digitise("img-0-a", &POINTS);
    // through the command, as an agent or the Dashboard would call it
    let o = Command::new(env!("CARGO_BIN_EXE_merlit"))
        .arg("--root")
        .arg(&r.root)
        .args(["figures", "import", KEY, "img-0.jpeg", "--panel", "a", "--note", "read off to 2 %"])
        .output()
        .unwrap();
    let out = String::from_utf8_lossy(&o.stdout);
    assert!(
        o.status.success()
            && out.contains("imported img-0-a as digitised/fig-1-a.json")
            && out.contains("records: 3 (3 new)"),
        "{out}{}",
        String::from_utf8_lossy(&o.stderr)
    );

    // the four files, named after the Export
    let dir = r.paper().join("digitised");
    for f in ["fig-1-a.json", "fig-1-a.overlay.png", "fig-1-a.figure.json", "fig-1-a.png"] {
        assert!(dir.join(f).is_file(), "{f}");
    }
    let export = std::fs::read_to_string(dir.join("fig-1-a.json")).unwrap();
    let read = merlit_core::digitise::read_points("fig-1-a.json", &export).unwrap();
    assert_eq!((read.len(), read[0].0.as_str(), read[0].1.len()), (1, "OH", 3));
    assert!(std::fs::read(dir.join("fig-1-a.overlay.png")).unwrap().starts_with(b"\x89PNG"));
    let stored: Figure = serde_json::from_slice(&std::fs::read(dir.join("fig-1-a.figure.json")).unwrap()).unwrap();
    assert!(stored.calibration.is_complete() && stored.datasets[0].points.len() == 3);

    // the records: unverified, from the metadata, numbered from 1
    assert_eq!(r.record_ids(), ["Testauthor_2099#gvalue-1", "Testauthor_2099#gvalue-2", "Testauthor_2099#gvalue-3"]);
    let text = r.text("records.yaml");
    assert!(
        text.contains("figure: {name: \"Fig. 1 a\", file: \"fig-1-a.json\"}") && text.contains("species: \"OH\""),
        "{text}"
    );
    assert!(
        text.contains("g: {value: 1.0, unit: \"molecules/100 eV\"}")
            && text.contains("dose: {value: 5.0, unit: \"Gy\"}"),
        "{text}"
    );
    assert!(text.contains("note: \"read off to 2 %\"") && !text.contains("verified"), "{text}");

    // the block
    let l = r.list();
    let b = &l.figures[0].digitised[0];
    assert_eq!(
        (b.panel.as_deref(), b.export.as_str(), b.overlay.as_str()),
        (Some("a"), "fig-1-a.json", "fig-1-a.overlay.png")
    );
    assert_eq!((b.figure_json.as_str(), b.image.as_str()), ("fig-1-a.figure.json", "fig-1-a.png"));
    assert_eq!((b.method.as_str(), b.by.as_str()), ("manual", "user"));
    assert_eq!(b.tool, format!("digiplot {}", digiplot_core::VERSION));
    assert!(chrono::NaiveDate::parse_from_str(&b.date, "%Y-%m-%d").is_ok(), "{}", b.date);
    assert_eq!(
        (b.x.quantity.as_str(), b.x.unit.as_str(), b.y.quantity.as_str(), b.y.unit.as_str()),
        ("dose", "Gy", "g", "molecules/100 eV")
    );
    assert_eq!((b.note.as_deref(), b.verified.clone()), (Some("read off to 2 %"), None));
    assert_eq!(b.records, r.record_ids());
    assert!(l.retired.is_empty() && l.figures[1].digitised.is_empty());

    // everything agrees: the database was rebuilt, the files are where the block says
    assert_eq!(r.check(), (0, Vec::<String>::new()));
    std::fs::remove_file(dir.join("fig-1-a.overlay.png")).unwrap();
    let (code, errors) = r.check();
    assert!(code != 0 && errors.iter().any(|e| e.contains("missing file digitised/fig-1-a.overlay.png")), "{errors:?}");
}

// scenario: figure-digitisation/Repeat changes nothing
#[test]
fn a_repeat_import_changes_nothing_and_keeps_a_verified_mark() {
    let r = Repo::new("repeat");
    r.digitise("img-0-a", &POINTS);
    assert_eq!(import(&r.root, &args("img-0", Some("a"))).unwrap().added, 3);
    // the human verified a record and the block, a day earlier than this run
    let marked =
        r.text("records.yaml").replacen("    dose:", "    verified: {date: 2026-12-11, page: 2}\n    dose:", 1);
    let list_text = r.text("figures.yaml");
    let date = r.list().figures[0].digitised[0].date.clone();
    let list_text = list_text.replace(&format!("date: {date}"), "date: 2026-01-02");
    std::fs::write(r.paper().join("records.yaml"), &marked).unwrap();
    std::fs::write(r.paper().join("figures.yaml"), &list_text).unwrap();
    let (db, db_sql) =
        (std::fs::read(r.root.join("records.sqlite")).unwrap(), std::fs::read(r.root.join("records.sql")).unwrap());

    let again = import(&r.root, &args("img-0.jpeg", Some("a"))).unwrap();
    assert!(again.unchanged && again.written.is_empty() && again.added == 0 && again.retired.is_empty(), "{again:?}");
    assert!(again.report().contains("nothing changed"));
    assert_eq!((r.text("records.yaml"), r.text("figures.yaml")), (marked, list_text)); // verified mark and old date kept
    assert_eq!(
        (std::fs::read(r.root.join("records.sqlite")).unwrap(), std::fs::read(r.root.join("records.sql")).unwrap()),
        (db, db_sql)
    );
}

// scenario: figure-digitisation/Changed import retires old numbers
#[test]
fn a_changed_reimport_retires_the_old_records_and_numbers_above_them() {
    let r = Repo::new("renumber");
    r.digitise("img-0-a", &POINTS);
    import(&r.root, &args("img-0", Some("a"))).unwrap();
    assert_eq!(r.record_ids().last().unwrap(), "Testauthor_2099#gvalue-3"); // the highest, about to be retired

    r.work(|p| p.figures.iter_mut().find(|f| f.slug == "img-0-a").unwrap().move_point(0, 1, 60.0, 30.0).unwrap());
    let done = import(&r.root, &args("img-0", Some("a"))).unwrap();
    assert_eq!((done.added, done.retired.len()), (3, 3));
    assert_eq!(r.record_ids(), ["Testauthor_2099#gvalue-4", "Testauthor_2099#gvalue-5", "Testauthor_2099#gvalue-6"]);
    let l = r.list();
    assert_eq!(l.retired, ["Testauthor_2099#gvalue-1", "Testauthor_2099#gvalue-2", "Testauthor_2099#gvalue-3"]);
    assert_eq!(l.figures[0].digitised.len(), 1);
    assert_eq!(l.figures[0].digitised[0].records, r.record_ids());
    assert!(r.text("records.yaml").contains("g: {value: 4.0,"), "the moved point"); // y = (70 - 30) / 10
    assert_eq!(r.check(), (0, Vec::<String>::new()));

    // and once more: the numbers keep rising, the retired list keeps growing
    r.work(|p| p.figures.iter_mut().find(|f| f.slug == "img-0-a").unwrap().move_point(0, 1, 60.0, 20.0).unwrap());
    import(&r.root, &args("img-0", Some("a"))).unwrap();
    assert_eq!(r.record_ids(), ["Testauthor_2099#gvalue-7", "Testauthor_2099#gvalue-8", "Testauthor_2099#gvalue-9"]);
    assert_eq!(r.list().retired.len(), 6);
    assert_eq!(r.check(), (0, Vec::<String>::new()));
}

// scenario: figure-digitisation/Verified or cited records need force
#[test]
fn a_verified_or_cited_digitisation_is_not_replaced_without_force() {
    let r = Repo::new("guard");
    r.digitise("img-0-a", &POINTS);
    import(&r.root, &args("img-0", Some("a"))).unwrap();
    let move_point = |y: f64| {
        r.work(|p| p.figures.iter_mut().find(|f| f.slug == "img-0-a").unwrap().move_point(0, 1, 60.0, y).unwrap())
    };
    let state = || {
        (
            r.text("records.yaml"),
            r.text("figures.yaml"),
            std::fs::read(r.paper().join("digitised").join("fig-1-a.json")).unwrap(),
        )
    };
    let before = state();

    // cited by a synthesis page
    std::fs::create_dir(r.root.join("synthesis")).unwrap();
    std::fs::write(
        r.root.join("synthesis").join("flash_question.md"),
        "---\ntag: flash\nquestion: q\n---\nOH [@Testauthor_2099#gvalue-2, unverified].\n",
    )
    .unwrap();
    move_point(30.0);
    let err = import(&r.root, &args("img-0", Some("a"))).unwrap_err();
    assert!(
        err.contains("record Testauthor_2099#gvalue-2 is cited by synthesis/flash_question.md")
            && err.contains("--force"),
        "{err}"
    );
    assert_eq!(state(), before, "nothing written");

    // verified
    std::fs::remove_dir_all(r.root.join("synthesis")).unwrap();
    let marked =
        r.text("records.yaml").replacen("    dose:", "    verified: {date: 2026-12-11, page: 2}\n    dose:", 1);
    std::fs::write(r.paper().join("records.yaml"), &marked).unwrap();
    let err = import(&r.root, &args("img-0", Some("a"))).unwrap_err();
    assert!(err.contains("record Testauthor_2099#gvalue-1 is verified"), "{err}");
    assert_eq!(r.text("records.yaml"), marked);

    // --force replaces it: the old records are retired
    let done = import(&r.root, &ImportArgs { force: true, ..args("img-0", Some("a")) }).unwrap();
    assert_eq!((done.added, done.retired.len()), (3, 3));
    assert_eq!(r.record_ids(), ["Testauthor_2099#gvalue-4", "Testauthor_2099#gvalue-5", "Testauthor_2099#gvalue-6"]);
    assert_eq!(r.check(), (0, Vec::<String>::new()));
}

#[test]
fn read_list_and_ready_slugs_tell_what_the_dashboard_shows() {
    use merlit_cli::figures::{figure_slug, read_list, ready_slugs};
    let r = Repo::new("ready");
    assert_eq!(figure_slug("img-0.jpeg", Some("a")), "img-0-a");
    assert_eq!(figure_slug("si-img-3.jpeg", None), "si-img-3");
    assert_eq!(read_list(&r.root, KEY).unwrap().unwrap().figures.len(), 2);
    // nothing digitised yet; a Calibration alone is not enough, nor are points on a missing one
    assert!(ready_slugs(&r.root, FOLDER).is_empty());
    r.work(|p| calibrate(p.figures.iter_mut().find(|f| f.slug == "img-1").unwrap()));
    assert!(ready_slugs(&r.root, FOLDER).is_empty());
    r.digitise("img-0-a", &POINTS);
    assert_eq!(ready_slugs(&r.root, FOLDER).into_iter().collect::<Vec<_>>(), ["img-0-a"]);
    // no Working project, no list
    assert!(ready_slugs(&r.root, "2098_none").is_empty());
    std::fs::remove_file(r.paper().join("figures.yaml")).unwrap();
    assert_eq!(read_list(&r.root, FOLDER).unwrap(), None);
    assert!(read_list(&r.root, "no-such-paper").unwrap_err().contains("no paper"));
}

// scenario: figure-digitisation/Mark verified sets block and records
#[test]
fn verify_marks_the_block_and_its_records_and_the_check_passes() {
    use merlit_cli::figures::verify;
    let r = Repo::new("verify");
    r.digitise("img-0-a", &POINTS);
    assert!(verify(&r.root, KEY, "img-0", Some("a")).unwrap_err().contains("no Digitisation to verify"));
    import(&r.root, &args("img-0", Some("a"))).unwrap();
    let (db_before, other_panel) =
        (std::fs::read(r.root.join("records.sql")).unwrap(), r.list().figures[0].digitised.len());

    let done = verify(&r.root, KEY, "img-0.jpeg", Some("a")).unwrap();
    assert!(done.contains("verified img-0.jpeg") && done.contains("the block and 3 record(s)"), "{done}");
    let today = chrono::Local::now().format("%Y-%m-%d").to_string();
    let b = &r.list().figures[0].digitised[0];
    assert_eq!((b.verified.as_deref(), other_panel), (Some(today.as_str()), 1));
    let text = r.text("records.yaml");
    assert_eq!(text.matches(&format!("verified: {{date: {today}, page: 2}}")).count(), 3, "{text}");
    assert_eq!(r.check(), (0, Vec::<String>::new()));
    // the database was rebuilt with the marks
    assert_ne!(std::fs::read(r.root.join("records.sql")).unwrap(), db_before);

    // a second click is refused and changes nothing; a re-import now needs --force
    let state = (r.text("records.yaml"), r.text("figures.yaml"));
    assert!(verify(&r.root, KEY, "img-0", Some("a")).unwrap_err().contains("verified already"));
    assert_eq!((r.text("records.yaml"), r.text("figures.yaml")), state);
    r.work(|p| p.figures.iter_mut().find(|f| f.slug == "img-0-a").unwrap().move_point(0, 1, 60.0, 30.0).unwrap());
    assert!(import(&r.root, &args("img-0", Some("a"))).unwrap_err().contains("is verified"));
    // the command line cannot verify
    let o = Command::new(env!("CARGO_BIN_EXE_merlit"))
        .arg("--root")
        .arg(&r.root)
        .args(["figures", "verify", KEY, "img-0"])
        .output()
        .unwrap();
    assert!(!o.status.success());
}

// scenario: figure-digitisation/Figure without a record type gives no records
#[test]
fn a_figure_without_a_record_type_gets_the_block_and_the_files_but_no_records() {
    let r = Repo::new("untyped");
    r.work(|p| {
        let f = p.figures.iter_mut().find(|f| f.slug == "img-1").unwrap();
        calibrate(f);
        f.metadata.x_unit = Some("d".into());
        let d = f.add_dataset("tumour").unwrap();
        f.add_point(d, 30.0, 50.0).unwrap();
    });
    // the x axis is not a condition of the metadata: say what it is
    let err = import(&r.root, &args("img-1", None)).unwrap_err();
    assert!(err.contains("--x"), "{err}");
    let done = import(
        &r.root,
        &ImportArgs { x: Some("days after irradiation".into()), method: "auto".into(), ..args("img-1", None) },
    )
    .unwrap();
    assert!(done.records.is_empty() && done.written.len() == 4, "{done:?}");
    assert!(!r.paper().join("records.yaml").exists());
    let l = r.list();
    let b = &l.figures[1].digitised[0];
    assert_eq!((b.panel.clone(), b.method.as_str(), b.by.as_str()), (None, "auto", "agent"));
    assert_eq!(
        (b.x.quantity.as_str(), b.x.unit.as_str(), b.y.quantity.as_str(), b.y.unit.as_str()),
        ("days after irradiation", "d", "y", "")
    );
    assert!(b.records.is_empty());
    for f in ["fig-2.json", "fig-2.overlay.png", "fig-2.figure.json", "fig-2.png"] {
        assert!(r.paper().join("digitised").join(f).is_file(), "{f}");
    }
    assert_eq!(r.check(), (0, Vec::<String>::new()));
}

// scenario: figure-digitisation/Import that cannot be made writes nothing
#[test]
fn an_import_the_figure_cannot_make_is_refused_and_writes_nothing() {
    let r = Repo::new("refused");
    let refused = |a: ImportArgs| import(&r.root, &a).unwrap_err();
    let nothing = || {
        !r.paper().join("digitised").exists()
            && !r.paper().join("records.yaml").exists()
            && r.text("figures.yaml") == IMPORT_LIST
    };
    // not calibrated, then calibrated without points
    assert!(refused(args("img-0", Some("a"))).contains("has no Calibration"));
    r.work(|p| calibrate(p.figures.iter_mut().find(|f| f.slug == "img-0-a").unwrap()));
    assert!(refused(args("img-0", Some("a"))).contains("has no points"));
    r.digitise("img-0-b", &POINTS);
    // the metadata lacks the page, then the source
    r.work(|p| p.figures.iter_mut().find(|f| f.slug == "img-0-b").unwrap().metadata.page = None);
    assert!(refused(args("img-0", Some("b"))).contains("has no page"));
    r.work(|p| p.figures.iter_mut().find(|f| f.slug == "img-0-b").unwrap().metadata.source = None);
    assert!(refused(args("img-0", Some("b"))).contains("has no page and source"));
    r.work(|p| {
        let m = &mut p.figures.iter_mut().find(|f| f.slug == "img-0-b").unwrap().metadata;
        (m.page, m.source, m.x_unit) = (Some(2), Some(digiplot_core::Source::Main), None);
    });
    assert!(refused(args("img-0", Some("b"))).contains("has no x unit"));
    // the panel, the figure, the x axis of a record
    assert!(refused(args("img-0", None)).contains("has panels a, b: name one with --panel"));
    assert!(refused(args("img-0", Some("c"))).contains("has no panel \"c\""));
    assert!(refused(args("img-1", Some("a"))).contains("lists no panels"));
    assert!(refused(args("img-9", None)).contains("no figure \"img-9\""));
    assert!(refused(ImportArgs { x: Some("tumour volume".into()), ..args("img-0", Some("b")) })
        .contains("one of dose, dose_rate"));
    assert!(nothing());
    // no Working project at all
    std::fs::remove_dir_all(working_dir(&r.root)).unwrap();
    assert!(refused(args("img-0", Some("a"))).contains("run `merlit figures prepare"));
}

// scenario: figure-digitisation/Legacy file needs force
#[test]
fn a_digitised_file_of_another_figure_is_replaced_only_with_force() {
    let r = Repo::new("legacy");
    r.digitise("img-0-a", &POINTS);
    // a legacy import that took the name this Export would have
    std::fs::create_dir(r.paper().join("digitised")).unwrap();
    std::fs::write(r.paper().join("digitised").join("fig-1-a.json"), "{}").unwrap();
    let err = import(&r.root, &args("img-0", Some("a"))).unwrap_err();
    assert!(err.contains("fig-1-a.json") && err.contains("--force"), "{err}");
    assert_eq!(std::fs::read_to_string(r.paper().join("digitised").join("fig-1-a.json")).unwrap(), "{}");
    assert!(!r.paper().join("records.yaml").exists());
    assert!(import(&r.root, &ImportArgs { force: true, ..args("img-0", Some("a")) }).is_ok());
}

#[test]
fn prepare_seeds_a_digitised_figure_from_its_stored_files() {
    let r = Repo::new("seed");
    r.digitise("img-0-a", &POINTS);
    r.work(|p| {
        p.figures.iter_mut().find(|f| f.slug == "img-0-a").unwrap().metadata.note = Some("read off to 2 %".into())
    });
    import(&r.root, &args("img-0", Some("a"))).unwrap();
    let was = open(&Env { base: r.root.clone(), repo: r.root.clone() }).1;
    let was = figure(&was, "img-0-a").clone();
    let image = std::fs::read(r.paper().join("digitised").join("fig-1-a.png")).unwrap();

    // a new Working project: the digitised Figure comes back with its Calibration, Points and metadata
    std::fs::remove_dir_all(working_dir(&r.root)).unwrap();
    let done = prepare(&r.root, KEY, &[]).unwrap();
    assert_eq!((done.added.len(), done.seeded.clone()), (3, vec!["img-0-a".to_string()]));
    assert!(done.report().contains("seeded 1 figure(s) from their earlier Digitisation: img-0-a"));
    let (_, p) = open(&Env { base: r.root.clone(), repo: r.root.clone() });
    let back = figure(&p, "img-0-a");
    assert!(back.calibration.is_complete());
    assert_eq!((&back.calibration, &back.datasets, &back.metadata), (&was.calibration, &was.datasets, &was.metadata));
    assert_eq!(back.metadata.note.as_deref(), Some("read off to 2 %"));
    assert_eq!(
        std::fs::read(
            working_dir(&r.root).join(format!("{FOLDER}.digiplot")).join("figures").join("img-0-a").join("image.png")
        )
        .unwrap(),
        image
    );
    // the others are new Figures (no Calibration), with the metadata of their entry
    assert!(!figure(&p, "img-0-b").calibration.is_complete());
    assert_eq!(figure(&p, "img-1").metadata.page, Some(2));

    // into an existing Working project too
    std::fs::remove_dir_all(working_dir(&r.root)).unwrap();
    prepare(&r.root, KEY, &["img-1".to_string()]).unwrap();
    let done = prepare(&r.root, KEY, &[]).unwrap();
    assert_eq!(
        (done.added, done.seeded),
        (vec!["img-0-a".to_string(), "img-0-b".to_string()], vec!["img-0-a".to_string()])
    );
    let (_, p) = open(&Env { base: r.root.clone(), repo: r.root.clone() });
    let back = figure(&p, "img-0-a");
    assert_eq!((&back.calibration, &back.datasets, &back.metadata), (&was.calibration, &was.datasets, &was.metadata));
    assert_eq!((back.image_width, back.image_height), (was.image_width, was.image_height));
}

#[test]
fn prepare_reseeds_a_blank_figure_made_before_its_digitisation_and_keeps_any_work() {
    let r = Repo::new("reseed");
    let working = working_dir(&r.root).join(format!("{FOLDER}.digiplot"));
    // the Working project as another checkout made it, before the Digitisation was in the list
    let blank = r.root.join("blank.digiplot");
    copy_dir(&working, &blank);
    r.digitise("img-0-a", &POINTS);
    r.work(|p| {
        p.figures.iter_mut().find(|f| f.slug == "img-0-a").unwrap().metadata.note = Some("read off to 2 %".into())
    });
    import(&r.root, &args("img-0", Some("a"))).unwrap();
    let was = figure(&open(&Env { base: r.root.clone(), repo: r.root.clone() }).1, "img-0-a").clone();
    let image = std::fs::read(r.paper().join("digitised").join("fig-1-a.png")).unwrap();
    let restore_blank = || {
        std::fs::remove_dir_all(&working).unwrap();
        copy_dir(&blank, &working);
    };

    // a blank Figure (no Calibration point, no Point) is replaced by the stored Digitisation
    restore_blank();
    let done = prepare(&r.root, KEY, &[]).unwrap();
    assert!(done.added.is_empty(), "{:?}", done.added);
    assert_eq!(done.reseeded, ["img-0-a"]);
    assert!(
        done.report().contains("reseeded 1 blank figure(s) from their earlier Digitisation: img-0-a"),
        "{}",
        done.report()
    );
    let (_, p) = open(&Env { base: r.root.clone(), repo: r.root.clone() });
    let back = figure(&p, "img-0-a");
    assert_eq!((&back.calibration, &back.datasets, &back.metadata), (&was.calibration, &was.datasets, &was.metadata));
    assert_eq!((back.image_width, back.image_height), (was.image_width, was.image_height));
    assert_eq!(std::fs::read(working.join("figures").join("img-0-a").join(&back.image_file)).unwrap(), image);
    assert_eq!(p.figures.iter().map(|f| f.slug.as_str()).collect::<Vec<_>>(), ["img-0-a", "img-0-b", "img-1"]);
    // a second run has nothing left to do
    let again = prepare(&r.root, KEY, &[]).unwrap();
    assert!(again.reseeded.is_empty() && again.added.is_empty());

    // a Figure with any work on it (here a Calibration alone) is never replaced
    restore_blank();
    r.work(|p| calibrate(p.figures.iter_mut().find(|f| f.slug == "img-0-a").unwrap()));
    let done = prepare(&r.root, KEY, &[]).unwrap();
    assert!(done.reseeded.is_empty());
    assert!(figure(&open(&Env { base: r.root.clone(), repo: r.root.clone() }).1, "img-0-a").datasets.is_empty());
}

// ---- list and tag ----

const TAG_OCR: &str = r##"{"pages": [
  {"index": 0, "markdown": "# Synthetic paper", "images": [], "tables": []},
  {"index": 1, "markdown": "Body tcxt of the synthetic fixture paper.", "tables": [], "dimensions": {"dpi": 36, "height": 150, "width": 100},
   "images": [{"id": "img-0.jpeg", "top_left_x": 0, "top_left_y": 30, "bottom_right_x": 50, "bottom_right_y": 60},
              {"id": "img-1.jpeg", "top_left_x": 0, "top_left_y": 100, "bottom_right_x": 50, "bottom_right_y": 130}],
   "blocks": [{"type": "caption", "content": "Figure 1. A decay.", "top_left_y": 5, "bottom_right_y": 28},
              {"type": "caption", "content": "Fig. 2. Bars.", "top_left_y": 70, "bottom_right_y": 98}]}]}"##;

/// A copy of the fixture with the OCR images above (no figures.yaml) and the SI image `si-img-0.jpeg`.
fn tagging(name: &str) -> Repo {
    let root = std::env::temp_dir().join(format!("merlit-figtag-{name}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&root);
    copy_dir(
        &std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
            .parent()
            .unwrap()
            .parent()
            .unwrap()
            .join("tests")
            .join("fixture"),
        &root,
    );
    let repo = Repo { root };
    std::fs::write(repo.paper().join("assets").join("ocr.json"), TAG_OCR).unwrap();
    std::fs::write(repo.paper().join("assets").join("ocr.si.json"), r##"{"pages": [{"index": 0, "markdown": "# Supplementary information", "images": [{"id": "img-0.jpeg"}], "tables": []}, {"index": 1, "markdown": "Supplementary tcxt of the synthetic fixture paper.", "images": [], "tables": []}]}"##).unwrap();
    for id in ["img-0.jpeg", "img-1.jpeg", "si-img-0.jpeg"] {
        std::fs::write(
            repo.paper().join("assets").join(id),
            hayro::vello_cpu::Pixmap::new(120, 80).into_png().unwrap(),
        )
        .unwrap();
    }
    repo
}

impl Repo {
    /// `merlit figures <args>`: success, stdout and stderr.
    fn figures(&self, args: &[&str]) -> (bool, String) {
        let o = Command::new(env!("CARGO_BIN_EXE_merlit"))
            .arg("--root")
            .arg(&self.root)
            .arg("figures")
            .args(args)
            .output()
            .unwrap();
        (o.status.success(), format!("{}{}", String::from_utf8_lossy(&o.stdout), String::from_utf8_lossy(&o.stderr)))
    }
}

// scenario: figure-digitisation/List shows caption and tag
#[test]
fn list_shows_each_image_with_its_nearest_caption_and_tag() {
    let r = tagging("list");
    let (ok, out) = r.figures(&["list", KEY]);
    assert!(ok, "{out}");
    assert!(out.contains("img-0.jpeg  p2  120x80  no tag\n    Figure 1. A decay.\n"), "{out}");
    assert!(out.contains("img-1.jpeg  p2  120x80  no tag\n    Fig. 2. Bars.\n"), "{out}");
    assert!(out.contains("si-img-0.jpeg  SI p1  120x80  no tag\n"), "{out}");
    assert!(r.figures(&["tag", KEY, "img-0", "--name", "Fig. 1", "--kind", "line", "--hint", "gvalue"]).0);
    let (_, json) = r.figures(&["list", KEY, "--json"]);
    let found: serde_json::Value = serde_json::from_str(&json).unwrap();
    assert_eq!(found[0]["tag"]["name"], "Fig. 1");
    assert_eq!((found[1]["tag"].is_null(), found[1]["caption"].as_str()), (true, Some("Fig. 2. Bars.")));
    assert_eq!(
        (found[2]["id"].as_str(), found[2]["source"].as_str(), found[2]["page"].as_i64()),
        (Some("si-img-0.jpeg"), Some("si"), Some(1))
    );
}

// scenario: figure-digitisation/Captions come from the text without OCR
#[test]
fn list_without_ocr_reads_the_captions_from_the_text() {
    let r = tagging("list-text");
    std::fs::remove_file(r.paper().join("assets").join("ocr.json")).unwrap();
    std::fs::remove_file(r.paper().join("assets").join("ocr.si.json")).unwrap();
    let lite = r.paper().join(format!("{FOLDER}.lite.md"));
    let text = std::fs::read_to_string(&lite).unwrap();
    std::fs::write(&lite, format!("{text}\n\nFigure 9. From the text.\n\n![x](assets/img-1.jpeg)\n")).unwrap();
    let (ok, out) = r.figures(&["list", KEY]);
    assert!(ok && out.contains("img-1.jpeg  p2  120x80  no tag\n    Figure 9. From the text.\n"), "{out}");
}

// scenario: figure-digitisation/Tag adds, updates and screens
#[test]
fn tag_adds_updates_screens_and_the_check_passes() {
    let r = tagging("tag");
    let (ok, out) = r.figures(&[
        "tag",
        KEY,
        "img-0.jpeg",
        "--name",
        "Fig. 1",
        "--kind",
        "line",
        "--hint",
        "gvalue",
        "--panels",
        "a,c",
    ]);
    assert!(ok && out.contains("tagged img-0.jpeg"), "{out}");
    assert_eq!(r.check(), (0, Vec::<String>::new()));
    let l = r.list();
    assert_eq!(
        (l.figures[0].page, l.figures[0].panels.clone(), l.figures[0].source.as_str()),
        (2, vec!["a".to_string(), "c".to_string()], "main")
    );
    assert!(l.screened.is_none());

    // update: same image, new hint; the panels stay
    assert!(r.figures(&["tag", KEY, "img-0", "--name", "Fig. 1b", "--kind", "scatter", "--hint", "none"]).0);
    let l = r.list();
    assert_eq!(
        (l.figures.len(), l.figures[0].name.as_str(), l.figures[0].kind.as_str(), l.figures[0].panels.len()),
        (1, "Fig. 1b", "scatter", 2)
    );

    // a supplement image, then screened
    assert!(
        r.figures(&["tag", KEY, "si-img-0", "--name", "Fig. S1", "--kind", "bar", "--hint", "rate", "--source", "si"])
            .0
    );
    assert_eq!(r.list().figures[1].source, "si");
    let (ok, out) = r.figures(&["tag", KEY, "--screened"]);
    assert!(ok && out.contains("screened "), "{out}");
    assert!(r.list().screened.is_some());
    assert_eq!(r.check(), (0, Vec::<String>::new()));
}

// scenario: figure-digitisation/Bad tags are refused
#[test]
fn screened_alone_works_with_no_figure_and_bad_tags_are_refused() {
    let r = tagging("refuse");
    assert!(r.figures(&["tag", KEY, "--screened"]).0);
    assert!(r.list().figures.is_empty() && r.list().screened.is_some());
    assert_eq!(r.check(), (0, Vec::<String>::new()));
    let before = r.text("figures.yaml");
    for args in [
        vec!["tag", KEY, "img-9", "--name", "F", "--kind", "line", "--hint", "none"],
        vec!["tag", KEY, "img-0", "--name", "F", "--kind", "line", "--hint", "none", "--source", "si"],
        vec!["tag", KEY, "img-0", "--name", "F", "--kind", "pie", "--hint", "none"],
        vec!["tag", KEY, "img-0", "--name", "F", "--kind", "line"],
        vec!["tag", KEY, "img-0", "--name", "F", "--kind", "line", "--hint", "none", "--panels", "a,a"],
        vec!["tag", KEY],
    ] {
        let (ok, out) = r.figures(&args);
        assert!(!ok, "{args:?}: {out}");
        assert_eq!(r.text("figures.yaml"), before, "{args:?}");
    }
}

// A batch's Staging copy leaves the PDFs and OCR responses out: `figures prepare` run there
// (MERLIT_SOURCE_DATA names the Data root it was made from) reads them from the source.
// scenario: figure-digitisation/Staging copy reads the source
#[test]
fn prepare_in_a_staging_copy_reads_the_pdf_and_ocr_response_from_the_source_data_root() {
    let e = env("source", true);
    let copy = e.base.join("copy");
    let (src, dst) = (e.repo.join("papers").join(FOLDER), copy.join("papers").join(FOLDER));
    for name in ["card.md", "figures.yaml"] {
        std::fs::create_dir_all(&dst).unwrap();
        std::fs::copy(src.join(name), dst.join(name)).unwrap();
    }
    std::fs::create_dir_all(dst.join("assets")).unwrap();
    for id in ["img-0.jpeg", "img-1.jpeg", "si-img-0.jpeg"] {
        std::fs::copy(src.join("assets").join(id), dst.join("assets").join(id)).unwrap();
    }
    std::fs::write(copy.join("tags.toml"), "[tags]\n").unwrap();
    let run = |source: bool| {
        let mut cmd = Command::new(env!("CARGO_BIN_EXE_merlit"));
        cmd.arg("--root")
            .arg(&copy)
            .args(["figures", "prepare", KEY, "img-1.jpeg"])
            .env("COMPUTERNAME", MACHINE)
            .env_remove("MERLIT_SOURCE_DATA");
        if source {
            cmd.env("MERLIT_SOURCE_DATA", &e.repo);
        }
        cmd.output().unwrap()
    };
    // alone, the copy has no PDF: the figure falls back to the low-resolution OCR image
    let o = run(false);
    let said = format!("{}{}", String::from_utf8_lossy(&o.stdout), String::from_utf8_lossy(&o.stderr));
    assert!(
        o.status.success() && said.contains("no PDF for Testauthor_2099") && said.contains("low resolution"),
        "{said}"
    );
    let _ = std::fs::remove_dir_all(working_dir(&copy));
    let o = run(true);
    let out = String::from_utf8_lossy(&o.stdout);
    assert!(
        !String::from_utf8_lossy(&o.stderr).contains("no PDF for"),
        "the source's PDF is found: {}",
        String::from_utf8_lossy(&o.stderr)
    );
    assert!(
        o.status.success() && out.contains("added 1 figure(s): img-1"),
        "{out}{}",
        String::from_utf8_lossy(&o.stderr)
    );
    // read only: nothing of the PDF or the OCR response was written into the copy
    assert!(!dst.join("not_to_use").exists() && !dst.join("assets").join("ocr.json").exists());
    let _ = std::fs::remove_dir_all(&e.base);
}
