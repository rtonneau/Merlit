//! `merlit figures prepare <folder|Key> [<id>...]`: the Working project of a paper, the digiplot
//! Project folder `digiplot/<folder>.digiplot/` in the state folder (ADR 0014) that the digiplot window opens.
//!
//! It holds one digiplot Figure per tagged image of the paper's `figures.yaml` (one per panel when
//! the entry lists `panels`, named `<name> <panel>`), in the file's order. The Figure's slug, and so
//! its folder `figures/<slug>/`, is that of the image id (`img-3`, `img-3-a`, `si-img-3`), which is
//! unique and does not change when the name is edited in digiplot; a Figure is "already there" when
//! its slug is.
//!
//! The Figure's image is the PDF page rendered at 300 dpi and cut to the OCR bounding box of the
//! image plus a small margin (the OCR page `dimensions` give the scale; the supplement uses
//! `ocr.si.json` and the SI PDF). When the PDF or the box is missing, the OCR image
//! `assets/<id>` is used instead, with a warning. Its metadata is pre-filled: paper (the card key),
//! page, source, figure name and, when the hint names a record type, that type.
//!
//! Re-running adds only the missing Figures. An existing Figure, which the user may have edited in
//! digiplot, is never rewritten, and the save is digiplot's checked one: when the folder changed
//! since it was read (the window saved meanwhile), nothing is written. The one exception is a
//! blank Figure (no Calibration point and no Point: nobody worked on it) whose entry now has a
//! `digitised` block, as when the Working project was made before that Digitisation reached this
//! checkout: it is replaced by the seed below, image included.
//! A missing Figure whose entry already has a `digitised` block (for its panel) is not made from
//! the page but seeded from the block's `figure.json` and crop image under `digitised/`, so
//! re-opening shows the earlier Calibration and Points. `prepare` writes nothing into `papers/`.
//!
//! `merlit figures import <folder|Key> <id> [--panel P]` (see [`import`]) is the way back: it
//! reads the saved Figure from the Working project, makes its Export (the WebPlotDigitizer JSON
//! subset `merlit digitise` reads) and Overlay with digiplot-core, and stores them in
//! `papers/<folder>/digitised/` with the Figure's `figure.json` and crop image, all named after
//! the Export (`<export>.json`, `<export>.overlay.png`, `<export>.figure.json`,
//! `<export>.<png|jpg>`). When the Figure's metadata names a record type, the points become
//! unverified records in records.yaml (through the code of `merlit digitise`), and a
//! `digitised` block of figures.yaml records the Digitisation: method, who, the digiplot version,
//! the date, the axes, the files and the record IDs. Then records.sql and records.sqlite are
//! rebuilt. A repeated import of the same points changes nothing; a changed one replaces the block
//! and its records: the old IDs go to the list's `retired:` and the new records are numbered above
//! them, so no number is reused. That replacement is refused while an old record is `verified` or
//! cited by a `synthesis/` page, unless `--force`. Nothing is written unless figures.yaml and
//! records.yaml are valid with the new files.
//!
//! [`verify`] (the Dashboard's Mark verified) sets `verified` on a Digitisation and its records. It
//! has no command: a human compared the Overlay with the PDF page, so only their click calls it.

use std::collections::{BTreeMap, HashMap};
use std::fs;
use std::path::{Path, PathBuf};

use digiplot_core::{
    checked_image_bytes, decode_image_bytes, export::slug, export_name, export_wpd, overlay_file_name_for,
    overlay_png_bytes, render_overlay, Figure, IoError, Metadata, Project, ProjectFile, RecordType, Source,
};
use hayro::hayro_syntax::Pdf;
use merlit_core::figures::{self as list, Axis, Digitisation, FigureList, FIGURES_NAME};
use merlit_core::records::{self, plain_get, PlainDoc, PlainRecord, Value as RecordValue};
use merlit_core::{citation_ref, digitise as core, FileSource};
use serde_json::Value;

use crate::build::lite::ocr_json_path;
use crate::build::{card_key, paper_file};
use crate::digitise::{checked_text, load_doc, paper_by_key, paper_pages};
use crate::source::DiskSource;
use crate::{page, settings};

/// The Working projects: `digiplot/` in the state folder of the Data root (`working_dir`).
pub const WORKING_DIR: &str = "digiplot";

pub fn working_dir(root: &Path) -> PathBuf {
    crate::dataroot::state_path(root, WORKING_DIR)
}
/// The resolution of the crops.
const DPI: f32 = 300.0;
/// The resolution of a PDF's user space.
const PDF_DPI: f32 = 72.0;
/// The margin kept around the OCR box, in OCR page pixels.
const MARGIN: f64 = 6.0;

/// What a run did.
#[derive(Debug, Default)]
pub struct Prepared {
    /// The Working project folder.
    pub folder: PathBuf,
    /// Slugs of the Figures this run added, in order.
    pub added: Vec<String>,
    /// Slugs of the Figures that were already there.
    pub kept: Vec<String>,
    /// Slugs of the added Figures that were seeded from an earlier Digitisation.
    pub seeded: Vec<String>,
    /// Slugs of the blank Figures already there (no Calibration point, no Point) that were
    /// replaced by their earlier Digitisation.
    pub reseeded: Vec<String>,
    /// The Figures asked for as (slug, name), in order, whether added or kept.
    pub wanted: Vec<(String, String)>,
    /// Images that fell back to the OCR image, and why.
    pub warnings: Vec<String>,
}

impl Prepared {
    pub fn report(&self) -> String {
        let mut out = format!("Working project: {}\n", self.folder.display());
        out.push_str(&format!("added {} figure(s): {}\n", self.added.len(), self.added.join(", ")));
        if !self.seeded.is_empty() {
            out.push_str(&format!(
                "seeded {} figure(s) from their earlier Digitisation: {}\n",
                self.seeded.len(),
                self.seeded.join(", ")
            ));
        }
        if !self.reseeded.is_empty() {
            out.push_str(&format!(
                "reseeded {} blank figure(s) from their earlier Digitisation: {}
",
                self.reseeded.len(),
                self.reseeded.join(", ")
            ));
        }
        if !self.kept.is_empty() {
            out.push_str(&format!("kept {} figure(s) already there: {}\n", self.kept.len(), self.kept.join(", ")));
        }
        out
    }
}

/// One Figure to have in the Working project.
struct Entry {
    id: String,
    /// The panel this Figure is, when the entry lists panels.
    panel: Option<String>,
    si: bool,
    page: i64,
    name: String,
    hint: String,
    slug: String,
}

/// The slug of the digiplot Figure made from image `id` (`img-3.jpeg`) and its `panel`.
pub fn figure_slug(id: &str, panel: Option<&str>) -> String {
    let base = slug(id.strip_suffix(".jpeg").unwrap_or(id));
    panel.map_or(base.clone(), |p| format!("{base}-{}", slug(p)))
}

/// The entries of the list, for the ids asked (all when `ids` is empty; `img-3` names `img-3.jpeg`).
fn entries(figures: &list::FigureList, ids: &[String]) -> Result<Vec<Entry>, String> {
    let wanted = |id: &str| ids.is_empty() || ids.iter().any(|w| w == id || format!("{w}.jpeg") == id);
    if let Some(unknown) =
        ids.iter().find(|w| !figures.figures.iter().any(|f| f.id == **w || format!("{w}.jpeg") == f.id))
    {
        return Err(format!("no figure {unknown:?} in {FIGURES_NAME}"));
    }
    let mut out: Vec<Entry> = Vec::new();
    for f in figures.figures.iter().filter(|f| wanted(&f.id)) {
        let panels: Vec<Option<&String>> =
            if f.panels.is_empty() { vec![None] } else { f.panels.iter().map(Some).collect() };
        for panel in panels {
            let slug_ = figure_slug(&f.id, panel.map(String::as_str));
            let name = panel.map_or_else(|| f.name.clone(), |p| format!("{} {p}", f.name));
            if out.iter().any(|e| e.slug == slug_) {
                return Err(format!("{}: the panels of {} give the same Figure slug {slug_:?}", FIGURES_NAME, f.id));
            }
            out.push(Entry {
                id: f.id.clone(),
                panel: panel.cloned(),
                si: f.source == "si",
                page: f.page,
                name,
                hint: f.hint.clone(),
                slug: slug_,
            });
        }
    }
    Ok(out)
}

/// A box of the OCR page, with the page's size, all in OCR pixels.
struct OcrBox {
    x0: f64,
    y0: f64,
    x1: f64,
    y1: f64,
    page_w: f64,
    page_h: f64,
}

/// The box of image `id` on PDF page `page` (1-based) in an OCR response.
fn ocr_box(ocr: &Value, page: i64, id: &str) -> Result<OcrBox, String> {
    // The OCR page `index` is 0-based, the PDF page index 1-based.
    let p = ocr["pages"]
        .as_array()
        .and_then(|pages| pages.iter().find(|p| p["index"].as_i64() == Some(page - 1)))
        .ok_or_else(|| format!("the OCR response has no page {page}"))?;
    let img = p["images"]
        .as_array()
        .and_then(|images| images.iter().find(|i| i["id"].as_str() == Some(id)))
        .ok_or_else(|| format!("the OCR response has no image {id} on page {page}"))?;
    let n = |v: &Value, k: &str| v[k].as_f64().ok_or_else(|| format!("the OCR response has no {k} for {id}"));
    let b = OcrBox {
        x0: n(img, "top_left_x")?,
        y0: n(img, "top_left_y")?,
        x1: n(img, "bottom_right_x")?,
        y1: n(img, "bottom_right_y")?,
        page_w: n(&p["dimensions"], "width")?,
        page_h: n(&p["dimensions"], "height")?,
    };
    if b.page_w <= 0.0 || b.page_h <= 0.0 || b.x1 <= b.x0 || b.y1 <= b.y0 {
        return Err(format!("the OCR box of {id} is empty"));
    }
    Ok(b)
}

/// Page `page` of `pdf` at 300 dpi, cut to `b` plus the margin; a PNG.
fn crop_png(pdf: &Pdf, page: i64, b: &OcrBox) -> Result<Vec<u8>, String> {
    let count = pdf.pages().len();
    if page < 1 || page as usize > count {
        return Err(format!("page {page} is out of range ({count} pages)"));
    }
    let full = page::render_pixmap(pdf, page as u32, DPI / PDF_DPI);
    let (w, h) = (full.width() as f64, full.height() as f64);
    // OCR pixels to render pixels: the OCR page and the render cover the same page.
    let (sx, sy) = (w / b.page_w, h / b.page_h);
    let x0 = ((b.x0 - MARGIN) * sx).floor().clamp(0.0, w);
    let y0 = ((b.y0 - MARGIN) * sy).floor().clamp(0.0, h);
    let x1 = ((b.x1 + MARGIN) * sx).ceil().clamp(0.0, w);
    let y1 = ((b.y1 + MARGIN) * sy).ceil().clamp(0.0, h);
    let (x0, y0, cw, ch) = (x0 as usize, y0 as usize, (x1 - x0) as usize, (y1 - y0) as usize);
    if cw == 0 || ch == 0 {
        return Err("the OCR box is outside the page".into());
    }
    let mut out = hayro::vello_cpu::Pixmap::new(cw as u16, ch as u16);
    let stride = full.width() as usize;
    for row in 0..ch {
        let src = (y0 + row) * stride + x0;
        out.data_mut()[row * cw..(row + 1) * cw].copy_from_slice(&full.data()[src..src + cw]);
    }
    out.into_png().map_err(|e| format!("cannot encode the PNG: {e}"))
}

/// What one side of a paper (main text or supplement) gives the crops: its PDF and OCR response,
/// or the reason it gives none.
struct Side {
    pdf: Result<Pdf, String>,
    ocr: Result<Value, String>,
}

impl Side {
    fn load(root: &Path, folder: &str, key: &str, si: bool) -> Side {
        let pdf = page::find_pdf(root, key, si).and_then(|(_, path)| page::open_pdf(&path));
        let ocr = (|| {
            let path = ocr_json_path(root, folder, si)
                .ok_or_else(|| format!("no {} for {folder}", merlit_core::lite::ocr_name(si)))?;
            let text = std::fs::read_to_string(&path).map_err(|e| format!("cannot read {}: {e}", path.display()))?;
            serde_json::from_str(&text).map_err(|e| format!("{}: not valid JSON ({e})", path.display()))
        })();
        Side { pdf, ocr }
    }

    fn crop(&self, e: &Entry) -> Result<Vec<u8>, String> {
        let pdf = self.pdf.as_ref().map_err(String::clone)?;
        let ocr = self.ocr.as_ref().map_err(String::clone)?;
        crop_png(pdf, e.page, &ocr_box(ocr, e.page, &e.id)?)
    }
}

/// The image bytes of each entry's image id: the crop, else the OCR image with a warning.
fn images(
    root: &Path,
    folder: &str,
    key: &str,
    todo: &[&Entry],
    warnings: &mut Vec<String>,
) -> Result<HashMap<String, Vec<u8>>, String> {
    let mut sides: HashMap<bool, Side> = HashMap::new();
    let mut out: HashMap<String, Vec<u8>> = HashMap::new();
    for e in todo {
        if out.contains_key(&e.id) {
            continue;
        }
        let side = sides.entry(e.si).or_insert_with(|| Side::load(root, folder, key, e.si));
        let bytes = match side.crop(e) {
            Ok(png) => png,
            Err(why) => {
                warnings.push(format!("{}: {why}; using the OCR image assets/{} (low resolution)", e.id, e.id));
                let path = root.join("papers").join(folder).join("assets").join(&e.id);
                std::fs::read(&path).map_err(|err| {
                    format!("{}: {why}, and the OCR image {} cannot be read: {err}", e.id, path.display())
                })?
            }
        };
        out.insert(e.id.clone(), bytes);
    }
    Ok(out)
}

/// The metadata digiplot hands back to `merlit digitise`, pre-filled from the entry.
fn fill(figure: &mut Figure, key: &str, e: &Entry) {
    figure.metadata = Metadata {
        paper: Some(key.to_string()),
        page: u32::try_from(e.page).ok(),
        source: Some(if e.si { Source::Si } else { Source::Main }),
        figure: Some(e.name.clone()),
        // "none" is no record type
        record_type: e.hint.parse::<RecordType>().ok(),
        ..Metadata::default()
    };
}

/// A Figure's earlier work, read back from the `digitised/` copies its block names.
struct Seed {
    figure: Figure,
    image: Vec<u8>,
}

/// The block of the figure list that digitised the Figure `e` (the entry's panel).
fn block_of<'a>(figures: &'a FigureList, e: &Entry) -> Option<&'a Digitisation> {
    figures.figures.iter().find(|f| f.id == e.id).and_then(|f| f.digitised.iter().find(|b| b.panel == e.panel))
}

fn read_seed(dir: &Path, block: &Digitisation) -> Result<Seed, String> {
    let read =
        |name: &str| fs::read(dir.join(name)).map_err(|e| format!("cannot read {}/{name}: {e}", core::DIGITISED_DIR));
    let figure = serde_json::from_slice(&read(&block.figure_json)?)
        .map_err(|e| format!("{}/{}: {e}", core::DIGITISED_DIR, block.figure_json))?;
    Ok(Seed { figure, image: read(&block.image)? })
}

/// The Figure to add for `e`: the `made` one (its slug, image file and size), with the earlier
/// work of `seed` when there is one.
fn with_seed(made: Figure, seed: Option<&Seed>) -> Figure {
    match seed {
        Some(s) => Figure {
            slug: made.slug,
            image_file: made.image_file,
            image_width: made.image_width,
            image_height: made.image_height,
            ..s.figure.clone()
        },
        None => made,
    }
}

/// Whether nobody worked on the Figure: no Calibration point and no Point.
fn is_blank(f: &Figure) -> bool {
    let c = &f.calibration;
    [c.x1, c.x2, c.y1, c.y2].iter().all(Option::is_none) && f.datasets.iter().all(|d| d.points.is_empty())
}

/// Set the metadata of the added Figure at `index`: the earlier one of the seed, else the entry's.
fn set_metadata(project: &mut Project, index: usize, key: &str, e: &Entry, seed: Option<&Seed>) {
    // add_figure copied the Shared metadata over the Figure's: set the Figure's after it.
    match seed {
        Some(s) => project.figures[index].metadata = s.figure.metadata.clone(),
        None => fill(&mut project.figures[index], key, e),
    }
}

/// Why prepare wrote nothing: the Working project `folder` changed since it was read.
fn changed(folder: &Path) -> String {
    format!(
        "{} changed since it was read (is the digiplot window open and saved?); nothing was written, run prepare again",
        folder.display()
    )
}

fn io(e: IoError) -> String {
    e.to_string()
}

/// The paper's figures.yaml, validated for the card key `key`.
fn load_list(root: &Path, folder: &str, key: &str) -> Result<FigureList, String> {
    let path = paper_file(root, folder, FIGURES_NAME);
    let text = fs::read_to_string(&path).map_err(|e| format!("cannot read {}: {e}", path.display()))?;
    list::load(&text, Some(key)).map_err(|errors| format!("{}:\n{}", path.display(), errors.join("\n")))
}

/// The retired record IDs of a paper's figures.yaml (none when it has no list), which no new record
/// may take the number of.
pub fn retired(root: &Path, folder: &str, key: &str) -> Result<Vec<String>, String> {
    if paper_file(root, folder, FIGURES_NAME).is_file() {
        load_list(root, folder, key).map(|l| l.retired)
    } else {
        Ok(Vec::new())
    }
}

/// Build or complete the Working project of `paper` (a folder or a card key) for the figures
/// `ids` (all when empty).
pub fn prepare(root: &Path, paper: &str, ids: &[String]) -> Result<Prepared, String> {
    let folder = paper_by_key(root, paper)
        .ok_or_else(|| format!("no paper {paper:?} under papers/ (a folder name or a card key)"))?;
    let key = card_key(root, &folder).ok_or_else(|| format!("{folder}: the card has no key"))?;
    let figures = load_list(root, &folder, &key)?;
    let wanted = entries(&figures, ids)?;
    if wanted.is_empty() {
        return Err(format!("{} lists no figure", paper_file(root, &folder, FIGURES_NAME).display()));
    }

    let parent = working_dir(root);
    let project_dir = parent.join(format!("{folder}.digiplot"));
    let existing = if project_dir.is_dir() { Some(ProjectFile::open(&project_dir).map_err(io)?) } else { None };
    let has = |slug: &str| existing.as_ref().is_some_and(|(_, p)| p.figures.iter().any(|f| f.slug == slug));

    let mut done = Prepared { folder: project_dir.clone(), ..Prepared::default() };
    done.wanted = wanted.iter().map(|e| (e.slug.clone(), e.name.clone())).collect();
    let (kept, todo): (Vec<&Entry>, Vec<&Entry>) = wanted.iter().partition(|e| has(&e.slug));
    let digitised = paper_file(root, &folder, core::DIGITISED_DIR);
    // A blank Figure already there whose entry has a Digitisation is replaced by it.
    let mut reseeds: Vec<(&Entry, Seed)> = Vec::new();
    if let Some((_, p)) = &existing {
        for e in &kept {
            let blank = p.figures.iter().find(|f| f.slug == e.slug).is_some_and(is_blank);
            if let (true, Some(block)) = (blank, block_of(&figures, e)) {
                match read_seed(&digitised, block) {
                    Ok(seed) => reseeds.push((e, seed)),
                    Err(why) => done.warnings.push(format!("{}: {why}; keeping the blank Figure", e.slug)),
                }
            }
        }
    }
    done.kept =
        kept.iter().filter(|e| !reseeds.iter().any(|(r, _)| r.slug == e.slug)).map(|e| e.slug.clone()).collect();
    if todo.is_empty() && reseeds.is_empty() {
        return Ok(done);
    }
    // A Figure already digitised starts from that work, the others from a crop of the page.
    let mut seeds: HashMap<String, Seed> = HashMap::new();
    for e in &todo {
        if let Some(block) = block_of(&figures, e) {
            match read_seed(&digitised, block) {
                Ok(seed) => {
                    seeds.insert(e.slug.clone(), seed);
                }
                Err(why) => done
                    .warnings
                    .push(format!("{}: {why}; starting a new Figure instead of the earlier Digitisation", e.slug)),
            }
        }
    }
    done.seeded = todo.iter().filter(|e| seeds.contains_key(&e.slug)).map(|e| e.slug.clone()).collect();
    let fresh: Vec<&Entry> = todo.iter().copied().filter(|e| !seeds.contains_key(&e.slug)).collect();
    // Every image is made before anything is written, so a failure leaves the folder as it was.
    let pictures = images(root, &folder, &key, &fresh, &mut done.warnings)?;
    let picture = |e: &Entry| seeds.get(&e.slug).map_or_else(|| &pictures[&e.id], |s| &s.image);

    match existing {
        None => {
            let mut project = Project::new(folder.clone());
            project.figures.clear();
            project.shared.paper = Some(key.clone());
            let mut files = Vec::new();
            for e in &todo {
                let bytes = picture(e);
                let (image_file, width, height) = checked_image_bytes(bytes, Path::new(&e.id)).map_err(io)?;
                let made = Figure {
                    slug: e.slug.clone(),
                    image_file: image_file.into(),
                    image_width: width,
                    image_height: height,
                    ..Figure::default()
                };
                let figure = with_seed(made, seeds.get(&e.slug));
                files.push((figure.image_key(), bytes.clone()));
                let index = project.add_figure(figure).map_err(|er| er.to_string())?;
                set_metadata(&mut project, index, &key, e, seeds.get(&e.slug));
            }
            let mut written = project.to_bytes().map_err(io)?;
            written.files.extend(files);
            written.write_new_folder(&folder, &parent).map_err(io)?;
        }
        Some((mut file, mut project)) => {
            let mut made: Vec<Figure> = Vec::new();
            // Image files this run wrote over (path, earlier bytes), restored on failure; and the
            // earlier image files a reseed no longer names, removed on success.
            let mut overwritten: Vec<(PathBuf, Option<Vec<u8>>)> = Vec::new();
            let mut stale: Vec<PathBuf> = Vec::new();
            let result = (|| -> Result<(), String> {
                // Checked before the reseeds write their images, not only by the save.
                if file.changed_on_disk().map_err(io)? {
                    return Err(changed(file.folder()));
                }
                for (e, seed) in &reseeds {
                    let index =
                        project.figures.iter().position(|f| f.slug == e.slug).expect("a kept Figure is in the project");
                    let folder = file.figure_folder(&project.figures[index]);
                    let (image_file, width, height) = checked_image_bytes(&seed.image, Path::new(&e.id)).map_err(io)?;
                    let path = folder.join(image_file);
                    overwritten.push((path.clone(), fs::read(&path).ok()));
                    fs::write(&path, &seed.image).map_err(|er| format!("cannot write {}: {er}", path.display()))?;
                    let old = folder.join(&project.figures[index].image_file);
                    if old != path {
                        stale.push(old);
                    }
                    let blank = Figure {
                        slug: e.slug.clone(),
                        image_file: image_file.into(),
                        image_width: width,
                        image_height: height,
                        ..Figure::default()
                    };
                    project.figures[index] = with_seed(blank, Some(seed));
                }
                for e in &todo {
                    let image = decode_image_bytes(picture(e), Path::new(&e.id)).map_err(io)?.to_rgba8();
                    let figure = with_seed(
                        file.new_figure_from_image(&project, &image, &e.slug).map_err(io)?,
                        seeds.get(&e.slug),
                    );
                    made.push(figure.clone());
                    let index = project.add_figure(figure).map_err(|er| er.to_string())?;
                    set_metadata(&mut project, index, &key, e, seeds.get(&e.slug));
                }
                file.save_checked(&project).map_err(|er| match er {
                    IoError::ChangedOnDisk(f) => changed(&f),
                    other => other.to_string(),
                })
            })();
            if let Err(e) = result {
                // The image folders this run made are not in the project: remove them, so a rerun finds the same slugs.
                for f in &made {
                    let _ = std::fs::remove_dir_all(f.folder(file.folder()));
                }
                for (path, bytes) in overwritten.iter().rev() {
                    let _ = match bytes {
                        Some(b) => fs::write(path, b),
                        None => fs::remove_file(path),
                    };
                }
                return Err(e);
            }
            for path in &stale {
                let _ = fs::remove_file(path);
            }
        }
    }
    done.added = todo.iter().map(|e| e.slug.clone()).collect();
    done.reseeded = reseeds.iter().map(|(e, _)| e.slug.clone()).collect();
    Ok(done)
}

/// The port of digiplot's control server that `figures open` asks the window to listen on (the
/// `digiplot` entry of the mcp-hub attaches to it).
pub const CONTROL_PORT: &str = "7994";

/// What `figures open` did.
#[derive(Debug)]
pub struct Opened {
    pub prepared: Prepared,
    /// The Figures to pick in the window, when ids were asked.
    pub pick: Vec<(String, String)>,
}

impl Opened {
    pub fn report(&self) -> String {
        let mut out = self.prepared.report();
        out.push_str("opened in digiplot\n");
        for (slug, name) in &self.pick {
            out.push_str(&format!("pick the Figure {name:?} ({slug})\n"));
        }
        out
    }
}

/// Prepare the Working project, then start `digiplot_exe --control 7994 <project>` through `launch`
/// (the seam tests replace; `spawn::gui` in the command). The setting is checked first.
pub fn open(
    root: &Path,
    machine: &str,
    paper: &str,
    ids: &[String],
    launch: &mut dyn FnMut(&Path, &[&std::ffi::OsStr]) -> std::io::Result<()>,
) -> Result<Opened, String> {
    let file = settings::path(root, machine);
    let exe = settings::load(root, machine)?.digiplot_exe().ok_or_else(|| {
        format!("digiplot_exe is not set in {}: set it in the Dashboard Settings view or by hand", file.display())
    })?;
    if !exe.is_file() {
        return Err(format!(
            "digiplot_exe is set to {}, which is not a file; fix it in {}",
            exe.display(),
            file.display()
        ));
    }
    let prepared = prepare(root, paper, ids)?;
    launch(&exe, &["--control".as_ref(), CONTROL_PORT.as_ref(), prepared.folder.as_os_str()])
        .map_err(|e| format!("cannot start {}: {e}", exe.display()))?;
    let pick = if ids.is_empty() { Vec::new() } else { prepared.wanted.clone() };
    Ok(Opened { prepared, pick })
}

// ---- import ----

/// The options of `figures import`.
#[derive(Debug)]
pub struct ImportArgs {
    /// A paper folder under `papers/`, or its card key.
    pub paper: String,
    /// The image id of the figure (`img-3` or `img-3.jpeg`).
    pub id: String,
    /// The panel, for a figure whose entry lists panels.
    pub panel: Option<String>,
    /// `auto` or `manual`.
    pub method: String,
    /// Who digitised the figure (default `agent` for an auto import, else `user`).
    pub by: Option<String>,
    /// What the x axis is: a record condition for a Figure with a record type, any text otherwise
    /// (default: the Figure's metadata x condition).
    pub x: Option<String>,
    /// The note of the block and its records (default: the Figure's metadata note).
    pub note: Option<String>,
    /// Nominal x values the points snap to, besides the Figure's own.
    pub snap_x: Vec<f64>,
    /// Replace records of a verified or cited Digitisation, and a `digitised/` file that is not of
    /// this figure's earlier Digitisation.
    pub force: bool,
}

impl Default for ImportArgs {
    fn default() -> Self {
        ImportArgs {
            paper: String::new(),
            id: String::new(),
            panel: None,
            method: "manual".into(),
            by: None,
            x: None,
            note: None,
            snap_x: Vec::new(),
            force: false,
        }
    }
}

/// What an import did.
#[derive(Debug, Default)]
pub struct Imported {
    pub slug: String,
    /// The Export's file name under `digitised/`.
    pub export: String,
    /// The `digitised/` files this run wrote (those whose content changed).
    pub written: Vec<String>,
    /// The records of the block.
    pub records: Vec<String>,
    /// How many of them this run added.
    pub added: usize,
    /// The IDs this run retired.
    pub retired: Vec<String>,
    /// Nothing was written: the same Digitisation was already stored.
    pub unchanged: bool,
}

impl Imported {
    pub fn report(&self) -> String {
        if self.unchanged {
            return format!("{}: already imported as digitised/{}; nothing changed\n", self.slug, self.export);
        }
        let mut out = format!("imported {} as digitised/{}\n", self.slug, self.export);
        out.push_str(&format!("wrote {} file(s): {}\n", self.written.len(), self.written.join(", ")));
        if self.records.is_empty() {
            out.push_str("no records (the Figure's metadata has no record type)\n");
        } else {
            out.push_str(&format!(
                "records: {} ({} new): {}\n",
                self.records.len(),
                self.added,
                self.records.join(", ")
            ));
        }
        if !self.retired.is_empty() {
            out.push_str(&format!("retired {} record(s): {}\n", self.retired.len(), self.retired.join(", ")));
        }
        out.push_str("none is verified (set `verified` by hand after comparing the overlay with the PDF page)\n");
        out
    }
}

/// The entry of `a.id` (and `a.panel`) in the list.
fn pick(figures: &FigureList, a: &ImportArgs) -> Result<Entry, String> {
    let mut all = entries(figures, std::slice::from_ref(&a.id))?;
    let panels: Vec<String> = all.iter().filter_map(|e| e.panel.clone()).collect();
    match (&a.panel, panels.is_empty()) {
        (None, true) => Ok(all.remove(0)),
        (None, false) => Err(format!("{} has panels {}: name one with --panel", a.id, panels.join(", "))),
        (Some(p), true) => Err(format!("{} lists no panels, so --panel {p:?} does not apply", a.id)),
        (Some(p), false) => all
            .into_iter()
            .find(|e| e.panel.as_deref() == Some(p))
            .ok_or_else(|| format!("{} has no panel {p:?} (it has {})", a.id, panels.join(", "))),
    }
}

/// The records of `ids`' that pages of `synthesis/` cite: record ID to the pages, in name order.
fn cited_in_synthesis(root: &Path, ids: &[String]) -> BTreeMap<String, Vec<String>> {
    let mut out: BTreeMap<String, Vec<String>> = BTreeMap::new();
    let dir = root.join("synthesis");
    let mut names: Vec<String> = fs::read_dir(&dir)
        .into_iter()
        .flatten()
        .flatten()
        .map(|e| e.file_name().to_string_lossy().into_owned())
        .collect();
    names.retain(|n| n.ends_with(".md") && n != "README.md");
    names.sort();
    for name in names {
        let Ok(bytes) = fs::read(dir.join(&name)) else { continue };
        for id in citation_ref::cited_records(&String::from_utf8_lossy(&bytes)) {
            if ids.contains(&id) {
                out.entry(id).or_default().push(format!("synthesis/{name}"));
            }
        }
    }
    out
}

/// The base on disk with some files of one paper added or replaced: what `merlit check`
/// would read once they are written.
struct Staged<'a> {
    disk: DiskSource<'a>,
    files: BTreeMap<String, Vec<u8>>,
}

impl FileSource for Staged<'_> {
    fn read(&self, path: &str) -> std::io::Result<Vec<u8>> {
        self.files.get(path).map_or_else(|| self.disk.read(path), |b| Ok(b.clone()))
    }

    fn list_dir(&self, path: &str) -> std::io::Result<Vec<String>> {
        self.disk.list_dir(path)
    }

    fn is_file(&self, path: &str) -> bool {
        self.files.contains_key(path) || self.disk.is_file(path)
    }

    fn is_dir(&self, path: &str) -> bool {
        self.disk.is_dir(path)
    }
}

/// A record without what a new import of the same points may change: its ID and `verified`.
fn bare(records: &[PlainRecord]) -> Vec<PlainRecord> {
    records.iter().map(|r| r.iter().filter(|(k, _)| k != "id" && k != "verified").cloned().collect()).collect()
}

fn id_of(r: &PlainRecord) -> Option<&str> {
    plain_get(r, "id").and_then(RecordValue::as_text)
}

/// Import the Digitisation of one Figure of the Working project into the paper: the files under
/// `digitised/`, the records of its record type, the `digitised` block of figures.yaml, and the
/// rebuilt records database (see the module docs). Nothing is written unless it all validates.
pub fn import(root: &Path, a: &ImportArgs) -> Result<Imported, String> {
    let folder = paper_by_key(root, &a.paper)
        .ok_or_else(|| format!("no paper {:?} under papers/ (a folder name or a card key)", a.paper))?;
    let key = card_key(root, &folder).ok_or_else(|| format!("{folder}: the card has no key"))?;
    let mut figures = load_list(root, &folder, &key)?;
    let entry = pick(&figures, a)?;
    let shown = format!("Figure {} ({})", entry.slug, entry.name);

    // The saved Figure of the Working project.
    let project_dir = working_dir(root).join(format!("{folder}.digiplot"));
    if !project_dir.is_dir() {
        return Err(format!(
            "no Working project {}: run `merlit figures prepare {}` first",
            project_dir.display(),
            a.paper
        ));
    }
    let (file, project) = ProjectFile::open(&project_dir).map_err(io)?;
    let Some(fig) = project.figures.iter().find(|f| f.slug == entry.slug) else {
        return Err(format!(
            "the Working project has no {shown}: run `merlit figures prepare {} {}` first",
            a.paper, a.id
        ));
    };
    let saved = "set it in digiplot and save the project";
    if !fig.calibration.is_complete() {
        return Err(format!("{shown} has no Calibration: {saved}"));
    }
    let base = export_name(fig);
    let export = format!("{base}.json");
    let export_text = export_wpd(fig).map_err(|e| format!("{shown}: {e}"))?;
    let points = core::read_points(&export, &export_text).map_err(|e| format!("{shown}: {e}"))?;
    if points.is_empty() {
        return Err(format!("{shown} has no points: digitise some in digiplot and save the project"));
    }
    let m = &fig.metadata;
    let (Some(page), Some(source)) = (m.page, m.source) else {
        let missing: Vec<&str> = [("page", m.page.is_none()), ("source", m.source.is_none())]
            .iter()
            .filter(|(_, none)| *none)
            .map(|(n, _)| *n)
            .collect();
        return Err(format!("the metadata of {shown} has no {}: {saved}", missing.join(" and ")));
    };

    // What the axes and the records say.
    let kind = m.record_type.map(RecordType::as_str);
    let x_quantity = a.x.clone().or_else(|| m.x_condition.map(|c| c.as_str().to_string()));
    let Some(x_quantity) = x_quantity else {
        return Err(format!("{shown}: say what the x axis is: the metadata x condition ({saved}) or --x"));
    };
    if kind.is_some() && !records::CONDITIONS.contains(&x_quantity.as_str()) {
        return Err(format!(
            "{shown}: the x axis of a record is one of {}, not {x_quantity:?}",
            records::CONDITIONS.join(", ")
        ));
    }
    let unit = |u: &Option<String>, axis: &str| match (u, kind) {
        (Some(u), _) => Ok(u.clone()),
        (None, None) => Ok(String::new()),
        (None, Some(_)) => Err(format!("the metadata of {shown} has no {axis} unit: {saved}")),
    };
    let (x_unit, y_unit) = (unit(&m.x_unit, "x")?, unit(&m.y_unit, "y")?);
    let y_quantity = kind.and_then(core::type_fields).map_or("y", |(y, _)| y).to_string();
    let figure_name = m.figure.clone().unwrap_or_else(|| entry.name.clone());
    let note = a.note.clone().or_else(|| m.note.clone()).filter(|n| !n.trim().is_empty());
    let snap_x: Vec<f64> = m.snap_x.iter().chain(&a.snap_x).copied().collect();

    // The files: the Export and the Overlay made here, the figure.json and the crop as saved.
    let folder_of_fig = file.figure_folder(fig);
    let overlay = {
        let image = fig.load_image(&folder_of_fig).map_err(io)?.to_rgba8();
        overlay_png_bytes(&render_overlay(fig, &image)).map_err(io)?
    };
    let figure_json = Project::from_figure(project.name.clone(), fig.clone())
        .to_bytes()
        .map_err(io)?
        .files
        .remove(&fig.file_key("figure.json"))
        .ok_or("digiplot-core gave no figure.json")?;
    let crop = fs::read(fig.image_path(&folder_of_fig)).map_err(|e| format!("cannot read the crop of {shown}: {e}"))?;
    let ext = Path::new(&fig.image_file).extension().and_then(|e| e.to_str()).unwrap_or("png");
    let (overlay_name, json_name, image_name) =
        (overlay_file_name_for(&base), format!("{base}.figure.json"), format!("{base}.{ext}"));
    let files = [
        (export.clone(), export_text.into_bytes()),
        (overlay_name.clone(), overlay),
        (json_name.clone(), figure_json),
        (image_name.clone(), crop),
    ];

    // The records: those of an earlier Digitisation of this panel go, unless the points are unchanged.
    let doc = load_doc(root, &folder)?;
    let old = figures
        .figures
        .iter()
        .find(|f| f.id == entry.id)
        .and_then(|f| f.digitised.iter().find(|b| b.panel == entry.panel))
        .cloned();
    let old_ids: Vec<String> = old.iter().flat_map(|o| o.records.clone()).collect();
    let listed = |r: &PlainRecord| id_of(r).is_some_and(|id| old_ids.iter().any(|o| o == id));
    let old_records: Vec<PlainRecord> = doc.records.iter().filter(|r| listed(r)).cloned().collect();
    let mut fresh = PlainDoc {
        schema_version: doc.schema_version,
        records: doc.records.iter().filter(|r| !listed(r)).cloned().collect(),
    };
    let kept = fresh.records.len();
    if let Some(kind) = kind {
        let taken: Vec<String> = figures.retired.iter().chain(&old_ids).cloned().collect();
        let import = core::Import {
            key: &key,
            page: i64::from(page),
            kind,
            x_name: &x_quantity,
            x_unit: &x_unit,
            y_unit: &y_unit,
            source: source.as_str(),
            text: None,
            note: note.as_deref(),
            snap_x: &snap_x,
            retired: &taken,
        };
        core::append_points(&mut fresh, &export, &figure_name, &points, &import);
    }
    let unchanged_points = old.is_some() && bare(&old_records) == bare(&fresh.records[kept..]);
    let (doc_out, ids) = if unchanged_points {
        (doc.clone(), old_ids.clone())
    } else {
        if let Some(o) = old.as_ref().filter(|_| !a.force) {
            let blockers = list::retire_blockers(o, &doc, &cited_in_synthesis(root, &old_ids));
            if !blockers.is_empty() {
                return Err(format!(
                    "{shown}: its earlier Digitisation cannot be replaced:\n  {}\n(--force replaces it anyway: the records are retired, and a synthesis page that cites one fails `merlit check`)",
                    blockers.join("\n  ")
                ));
            }
        }
        let ids = fresh.records[kept..].iter().filter_map(|r| id_of(r).map(String::from)).collect();
        (fresh, ids)
    };

    // The block, which keeps what an import cannot know (the conditions, the date of an equal one).
    let mut block = Digitisation {
        panel: entry.panel.clone(),
        export: export.clone(),
        overlay: overlay_name,
        figure_json: json_name,
        image: image_name,
        method: a.method.clone(),
        by: a.by.clone().unwrap_or_else(|| if a.method == "auto" { "agent" } else { "user" }.to_string()),
        tool: format!("digiplot {}", digiplot_core::VERSION),
        date: chrono::Local::now().format("%Y-%m-%d").to_string(),
        x: Axis { quantity: x_quantity, unit: x_unit },
        y: Axis { quantity: y_quantity, unit: y_unit },
        conditions: old.iter().flat_map(|o| o.conditions.clone()).collect(),
        note,
        records: ids.clone(),
        verified: None,
    };
    if let Some(o) = &old {
        if unchanged_points {
            block.verified = o.verified.clone();
        }
        if (Digitisation { date: o.date.clone(), ..block.clone() }) == *o {
            block.date = o.date.clone();
        }
    }
    let before = figures.clone();
    list::set_digitisation(&mut figures, &entry.id, block)?;

    // Which files change; a file of another Digitisation is not replaced without --force.
    let dir = paper_file(root, &folder, core::DIGITISED_DIR);
    let own: Vec<&String> = old.iter().flat_map(|o| [&o.export, &o.overlay, &o.figure_json, &o.image]).collect();
    let mut to_write: Vec<(&String, &Vec<u8>)> = Vec::new();
    for (name, bytes) in &files {
        match fs::read(dir.join(name)) {
            Ok(have) if have == *bytes => {}
            Ok(_) if !a.force && !own.contains(&name) => {
                return Err(format!("{} exists with other content that is not this figure's earlier Digitisation (use --force to replace it)", dir.join(name).display()));
            }
            _ => to_write.push((name, bytes)),
        }
    }

    // Validate what would be on disk: the records, then the list against the files and the records.
    let records_text = checked_text(root, &folder, &key, &doc_out)?;
    let figures_text = list::dump(&figures);
    let reloaded = list::load(&figures_text, Some(&key))
        .map_err(|errors| format!("the new {FIGURES_NAME} is invalid, nothing written:\n  {}", errors.join("\n  ")))?;
    let new_doc = records::parse(&records_text).0;
    let staged = Staged {
        disk: DiskSource::new(root),
        files: files.iter().map(|(n, b)| (format!("papers/{folder}/{}/{n}", core::DIGITISED_DIR), b.clone())).collect(),
    };
    let (main, si) = paper_pages(root, &folder);
    let mut errors = list::file_errors(&staged, &folder, &reloaded, Some(&new_doc), main.as_ref(), &si);
    errors.extend(core::digitised_errors(&staged, &folder, &new_doc));
    if !errors.is_empty() {
        return Err(format!("the result is invalid, nothing written:\n  {}", errors.join("\n  ")));
    }

    // Write: the files, then records.yaml, then figures.yaml, then the database.
    let (records_changed, figures_changed) = (doc_out != doc, reloaded != before);
    let write = |path: PathBuf, bytes: &[u8]| fs::write(&path, bytes).map_err(|e| format!("{}: {e}", path.display()));
    if !to_write.is_empty() {
        fs::create_dir_all(&dir).map_err(|e| format!("{}: {e}", dir.display()))?;
    }
    for (name, bytes) in &to_write {
        write(dir.join(name), bytes)?;
    }
    if records_changed {
        write(paper_file(root, &folder, records::RECORDS_NAME), records_text.as_bytes())?;
    }
    if figures_changed {
        write(paper_file(root, &folder, FIGURES_NAME), figures_text.as_bytes())?;
    }
    if records_changed || figures_changed {
        let mut out = Vec::new();
        if crate::build::db::run(root, &mut out) != 0 {
            return Err(format!(
                "the files are written, but the records database was not rebuilt:\n{}",
                String::from_utf8_lossy(&out)
            ));
        }
    }
    Ok(Imported {
        slug: entry.slug,
        export,
        written: to_write.iter().map(|(n, _)| (*n).clone()).collect(),
        added: if unchanged_points { 0 } else { ids.len() },
        records: ids,
        retired: figures.retired[before.retired.len()..].to_vec(),
        unchanged: to_write.is_empty() && !records_changed && !figures_changed,
    })
}

/// The paper's validated Figure list; None when it has no figures.yaml. `paper` is a folder name
/// under `papers/` or a card key.
pub fn read_list(root: &Path, paper: &str) -> Result<Option<FigureList>, String> {
    let folder = paper_by_key(root, paper)
        .ok_or_else(|| format!("no paper {paper:?} under papers/ (a folder name or a card key)"))?;
    let key = card_key(root, &folder).ok_or_else(|| format!("{folder}: the card has no key"))?;
    if !paper_file(root, &folder, FIGURES_NAME).is_file() {
        return Ok(None);
    }
    load_list(root, &folder, &key).map(Some)
}

/// The slugs of the Figures of the paper's Working project that can be imported: a complete
/// Calibration and at least one point. Empty when there is no Working project or it cannot be read.
pub fn ready_slugs(root: &Path, folder: &str) -> std::collections::BTreeSet<String> {
    let dir = working_dir(root).join(format!("{folder}.digiplot"));
    let Ok((_, project)) = ProjectFile::open(&dir) else { return Default::default() };
    project
        .figures
        .iter()
        .filter(|f| f.calibration.is_complete() && f.datasets.iter().any(|d| !d.points.is_empty()))
        .map(|f| f.slug.clone())
        .collect()
}

/// Mark the Digitisation of one figure (and `panel`) verified today: `verified` on its block and
/// on each of its records (see [`list::mark_verified`]), after validating what would be on disk;
/// rebuilds the records database. This is the human's act (they compared the Overlay with the PDF
/// page): the Dashboard's button is its only caller, and the command line has no such command.
pub fn verify(root: &Path, paper: &str, id: &str, panel: Option<&str>) -> Result<String, String> {
    let folder = paper_by_key(root, paper)
        .ok_or_else(|| format!("no paper {paper:?} under papers/ (a folder name or a card key)"))?;
    let key = card_key(root, &folder).ok_or_else(|| format!("{folder}: the card has no key"))?;
    let id = if id.ends_with(".jpeg") { id.to_string() } else { format!("{id}.jpeg") };
    let before = load_list(root, &folder, &key)?;
    let (mut figures, doc) = (before.clone(), load_doc(root, &folder)?);
    let mut doc_out = doc.clone();
    let date = chrono::Local::now().format("%Y-%m-%d").to_string();
    let marked = list::mark_verified(&mut figures, &mut doc_out, &id, panel, &date)?;

    // Validate what would be on disk before writing.
    let records_text = checked_text(root, &folder, &key, &doc_out)?;
    let figures_text = list::dump(&figures);
    let reloaded = list::load(&figures_text, Some(&key))
        .map_err(|errors| format!("the new {FIGURES_NAME} is invalid, nothing written:\n  {}", errors.join("\n  ")))?;
    let (main, si) = paper_pages(root, &folder);
    let errors = list::file_errors(
        &DiskSource::new(root),
        &folder,
        &reloaded,
        Some(&records::parse(&records_text).0),
        main.as_ref(),
        &si,
    );
    if !errors.is_empty() {
        return Err(format!("the result is invalid, nothing written:\n  {}", errors.join("\n  ")));
    }

    let write = |name: &str, text: &str| {
        fs::write(paper_file(root, &folder, name), text.as_bytes()).map_err(|e| format!("{name}: {e}"))
    };
    if doc_out != doc {
        write(records::RECORDS_NAME, &records_text)?;
    }
    write(FIGURES_NAME, &figures_text)?;
    let mut out = Vec::new();
    if crate::build::db::run(root, &mut out) != 0 {
        return Err(format!(
            "the files are written, but the records database was not rebuilt:\n{}",
            String::from_utf8_lossy(&out)
        ));
    }
    Ok(format!("verified {id} on {date}: the block and {} record(s)\n", marked.len()))
}

// ---- list and tag ----

/// An image of the paper with what `figures list` shows.
#[derive(Debug)]
pub struct Listed {
    pub image: list::ImageInfo,
    /// The pixel size of `assets/<id>`, None when it cannot be read.
    pub size: Option<(u32, u32)>,
    pub tag: Option<list::Figure>,
}

/// The OCR images of the paper (main text, then supplement): from the OCR response when there is
/// one , else from the links of the `.lite.md`; a caption the OCR
/// blocks lack comes from the text.
fn paper_images(root: &Path, folder: &str) -> Vec<list::ImageInfo> {
    let mut out = Vec::new();
    for si in [false, true] {
        let text = fs::read_to_string(paper_file(root, folder, &merlit_core::lite::lite_name(folder, si))).ok();
        let from_text = text.map(|t| list::lite_images(&t, si)).unwrap_or_default();
        let ocr = ocr_json_path(root, folder, si)
            .and_then(|p| fs::read_to_string(p).ok())
            .and_then(|t| serde_json::from_str::<Value>(&t).ok())
            .map(|v| list::ocr_images(&v, si));
        let mut images = ocr.unwrap_or_else(|| from_text.clone());
        for i in &mut images {
            if i.caption.is_none() {
                i.caption = from_text.iter().find(|t| t.id == i.id).and_then(|t| t.caption.clone());
            }
        }
        out.extend(images);
    }
    out
}

/// The images of `paper` with their size and their tag in figures.yaml (if it has one).
pub fn list_images(root: &Path, paper: &str) -> Result<Vec<Listed>, String> {
    let folder = paper_by_key(root, paper)
        .ok_or_else(|| format!("no paper {paper:?} under papers/ (a folder name or a card key)"))?;
    let key = card_key(root, &folder).ok_or_else(|| format!("{folder}: the card has no key"))?;
    let tags = if paper_file(root, &folder, FIGURES_NAME).is_file() {
        load_list(root, &folder, &key)?.figures
    } else {
        Vec::new()
    };
    Ok(paper_images(root, &folder)
        .into_iter()
        .map(|image| {
            let size = fs::read(paper_file(root, &folder, &format!("assets/{}", image.id)))
                .ok()
                .and_then(|b| checked_image_bytes(&b, Path::new(&image.id)).ok())
                .map(|(_, w, h)| (w, h));
            let tag = tags.iter().find(|f| f.id == image.id).cloned();
            Listed { image, size, tag }
        })
        .collect())
}

/// The text of `figures list`, or its JSON.
pub fn list_report(listed: &[Listed], json: bool) -> String {
    if json {
        let items: Vec<Value> = listed
            .iter()
            .map(|l| {
                let tag = l
                    .tag
                    .as_ref()
                    .map(|t| serde_json::json!({"name": t.name, "kind": t.kind, "hint": t.hint, "panels": t.panels}));
                serde_json::json!({
                    "id": l.image.id,
                    "source": if l.image.si { "si" } else { "main" },
                    "page": l.image.page,
                    "width": l.size.map(|s| s.0),
                    "height": l.size.map(|s| s.1),
                    "caption": l.image.caption,
                    "tag": tag,
                })
            })
            .collect();
        return format!("{}\n", serde_json::to_string_pretty(&items).unwrap_or_default());
    }
    let mut out = String::new();
    for l in listed {
        let size = l.size.map_or("?".to_string(), |(w, h)| format!("{w}x{h}"));
        let tag = l.tag.as_ref().map_or("no tag".to_string(), |t| format!("{} {} hint {}", t.name, t.kind, t.hint));
        let page = format!("{}p{}", if l.image.si { "SI " } else { "" }, l.image.page);
        out.push_str(&format!("{}  {page}  {size}  {tag}\n", l.image.id));
        if let Some(c) = &l.image.caption {
            out.push_str(&format!("    {}\n", c.chars().take(160).collect::<String>()));
        }
    }
    out
}

/// What `figures tag` is asked.
#[derive(Debug, Default)]
pub struct TagArgs {
    pub paper: String,
    /// The image to tag (`img-3` or `img-3.jpeg`); None with `screened` only.
    pub id: Option<String>,
    pub name: Option<String>,
    pub kind: Option<String>,
    pub hint: Option<String>,
    pub panels: Option<Vec<String>>,
    /// `main` or `si`: the text the image belongs to (default: either).
    pub source: Option<String>,
    pub screened: bool,
}

/// Add or update the entry of one image and/or set `screened` to today, validate the list against
/// the paper's files, write figures.yaml and rebuild the records database. Returns what was done.
pub fn tag(root: &Path, a: &TagArgs) -> Result<String, String> {
    let folder = paper_by_key(root, &a.paper)
        .ok_or_else(|| format!("no paper {:?} under papers/ (a folder name or a card key)", a.paper))?;
    let key = card_key(root, &folder).ok_or_else(|| format!("{folder}: the card has no key"))?;
    if a.id.is_none() && !a.screened {
        return Err("give an image id to tag, or --screened".into());
    }
    let path = paper_file(root, &folder, FIGURES_NAME);
    let before = if path.is_file() { load_list(root, &folder, &key)? } else { FigureList::default() };
    let mut figures = before.clone();
    let mut done = Vec::new();
    if let Some(id) = &a.id {
        let (Some(name), Some(kind), Some(hint)) = (&a.name, &a.kind, &a.hint) else {
            return Err("tagging an image needs --name, --kind and --hint".into());
        };
        let id = if id.ends_with(".jpeg") { id.clone() } else { format!("{id}.jpeg") };
        let found = paper_images(root, &folder)
            .into_iter()
            .find(|i| i.id == id && a.source.as_deref().is_none_or(|s| (s == "si") == i.si))
            .ok_or_else(|| {
                format!(
                    "{folder} has no image {id:?}{}: `merlit figures list {}` shows them",
                    a.source.as_ref().map_or(String::new(), |s| format!(" in its {s} text")),
                    a.paper
                )
            })?;
        let source = if found.si { "si" } else { "main" }.to_string();
        let entry = figures.figures.iter_mut().find(|f| f.id == id);
        match entry {
            Some(f) => {
                (f.source, f.page, f.name, f.kind, f.hint) =
                    (source, found.page, name.clone(), kind.clone(), hint.clone());
                if let Some(p) = &a.panels {
                    f.panels = p.clone();
                }
            }
            None => figures.figures.push(list::Figure {
                id: id.clone(),
                source,
                page: found.page,
                name: name.clone(),
                kind: kind.clone(),
                panels: a.panels.clone().unwrap_or_default(),
                hint: hint.clone(),
                digitised: Vec::new(),
            }),
        }
        done.push(format!("tagged {id} as {name:?} ({kind}, hint {hint})"));
    }
    if a.screened {
        let today = chrono::Local::now().format("%Y-%m-%d").to_string();
        done.push(format!("screened {today}"));
        figures.screened = Some(today);
    }

    // Validate what would be on disk before writing.
    let text = list::dump(&figures);
    let reloaded = list::load(&text, Some(&key))
        .map_err(|errors| format!("the new {FIGURES_NAME} is invalid, nothing written:\n  {}", errors.join("\n  ")))?;
    let doc =
        records::parse(&fs::read_to_string(paper_file(root, &folder, records::RECORDS_NAME)).unwrap_or_default()).0;
    let (main, si) = paper_pages(root, &folder);
    let has_records = paper_file(root, &folder, records::RECORDS_NAME).is_file();
    let errors =
        list::file_errors(&DiskSource::new(root), &folder, &reloaded, has_records.then_some(&doc), main.as_ref(), &si);
    if !errors.is_empty() {
        return Err(format!("the result is invalid, nothing written:\n  {}", errors.join("\n  ")));
    }
    if reloaded == before && path.is_file() {
        return Ok(format!("{FIGURES_NAME} unchanged\n"));
    }
    fs::write(&path, text.as_bytes()).map_err(|e| format!("{}: {e}", path.display()))?;
    let mut out = Vec::new();
    if crate::build::db::run(root, &mut out) != 0 {
        return Err(format!(
            "{FIGURES_NAME} is written, but the records database was not rebuilt:\n{}",
            String::from_utf8_lossy(&out)
        ));
    }
    Ok(format!("{}\n", done.join("\n")))
}
