//! `literarthur figures prepare <folder|Key> [<id>...]`: the Working project of a paper, the digiplot
//! Project folder `.scratch/digiplot/<folder>.digiplot/` (ADR 0014) that the digiplot window opens.
//!
//! It holds one digiplot Figure per tagged image of the paper's `figures.yaml` (one per panel when
//! the entry lists `panels`, named `<name> <panel>`), in the file's order. The Figure's slug, and so
//! its folder `figures/<slug>/`, is that of the image id (`img-3`, `img-3-a`, `si-img-3`), which is
//! unique and does not change when the name is edited in digiplot; a Figure is "already there" when
//! its slug is.
//!
//! The Figure's image is the PDF page rendered at 300 dpi and cut to the OCR bounding box of the
//! image plus a small margin (the OCR page `dimensions` give the scale; the supplement uses
//! `ocr.si.json` and the SI PDF). When the PDF store, the PDF or the box is missing, the OCR image
//! `assets/<id>` is used instead, with a warning. Its metadata is pre-filled: paper (the card key),
//! page, source, figure name and, when the hint names a record type, that type.
//!
//! Re-running adds only the missing Figures. An existing Figure, which the user may have edited in
//! digiplot, is never read back or rewritten, and the save is digiplot's checked one: when the
//! folder changed since it was read (the window saved meanwhile), nothing is written.
//! Nothing here writes into `papers/`.

use std::collections::HashMap;
use std::path::{Path, PathBuf};

use digiplot_core::{
    checked_image_bytes, decode_image_bytes, export::slug, Figure, IoError, Metadata, Project, ProjectFile, RecordType, Source,
};
use hayro::hayro_syntax::Pdf;
use literarthur_core::figures::{self as list, FIGURES_NAME};
use serde_json::Value;

use crate::build::card_key;
use crate::build::lite::ocr_json_path;
use crate::digitise::paper_by_key;
use crate::{page, settings};

/// The Working projects, under the repository root (gitignored with `.scratch/`).
pub const WORKING_DIR: &str = ".scratch/digiplot";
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
    /// The Figures asked for as (slug, name), in order, whether added or kept.
    pub wanted: Vec<(String, String)>,
    /// Images that fell back to the OCR image, and why.
    pub warnings: Vec<String>,
}

impl Prepared {
    pub fn report(&self) -> String {
        let mut out = format!("Working project: {}\n", self.folder.display());
        out.push_str(&format!("added {} figure(s): {}\n", self.added.len(), self.added.join(", ")));
        if !self.kept.is_empty() {
            out.push_str(&format!("kept {} figure(s) already there: {}\n", self.kept.len(), self.kept.join(", ")));
        }
        out
    }
}

/// One Figure to have in the Working project.
struct Entry {
    id: String,
    si: bool,
    page: i64,
    name: String,
    hint: String,
    slug: String,
}

/// The entries of the list, for the ids asked (all when `ids` is empty; `img-3` names `img-3.jpeg`).
fn entries(figures: &list::FigureList, ids: &[String]) -> Result<Vec<Entry>, String> {
    let wanted = |id: &str| ids.is_empty() || ids.iter().any(|w| w == id || format!("{w}.jpeg") == id);
    if let Some(unknown) = ids.iter().find(|w| !figures.figures.iter().any(|f| f.id == **w || format!("{w}.jpeg") == f.id)) {
        return Err(format!("no figure {unknown:?} in {FIGURES_NAME}"));
    }
    let mut out: Vec<Entry> = Vec::new();
    for f in figures.figures.iter().filter(|f| wanted(&f.id)) {
        let base = slug(f.id.strip_suffix(".jpeg").unwrap_or(&f.id));
        let panels: Vec<Option<&String>> = if f.panels.is_empty() { vec![None] } else { f.panels.iter().map(Some).collect() };
        for panel in panels {
            let (name, slug_) = match panel {
                None => (f.name.clone(), base.clone()),
                Some(p) => (format!("{} {p}", f.name), format!("{base}-{}", slug(p))),
            };
            if out.iter().any(|e| e.slug == slug_) {
                return Err(format!("{}: the panels of {} give the same Figure slug {slug_:?}", FIGURES_NAME, f.id));
            }
            out.push(Entry { id: f.id.clone(), si: f.source == "si", page: f.page, name, hint: f.hint.clone(), slug: slug_ });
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
    fn load(root: &Path, machine: &str, folder: &str, key: &str, si: bool) -> Side {
        let pdf = page::find_pdf(root, machine, key, si).and_then(|(_, path)| page::open_pdf(&path));
        let ocr = (|| {
            let store = settings::load(root, machine)?.pdf_store();
            let path = ocr_json_path(root, folder, store.as_deref(), si)
                .ok_or_else(|| format!("no {} for {folder}, locally or in the PDF store", literarthur_core::lite::ocr_name(si)))?;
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
fn images(root: &Path, machine: &str, folder: &str, key: &str, todo: &[&Entry], warnings: &mut Vec<String>) -> Result<HashMap<String, Vec<u8>>, String> {
    let mut sides: HashMap<bool, Side> = HashMap::new();
    let mut out: HashMap<String, Vec<u8>> = HashMap::new();
    for e in todo {
        if out.contains_key(&e.id) {
            continue;
        }
        let side = sides.entry(e.si).or_insert_with(|| Side::load(root, machine, folder, key, e.si));
        let bytes = match side.crop(e) {
            Ok(png) => png,
            Err(why) => {
                warnings.push(format!("{}: {why}; using the OCR image assets/{} (low resolution)", e.id, e.id));
                let path = root.join("papers").join(folder).join("assets").join(&e.id);
                std::fs::read(&path).map_err(|err| format!("{}: {why}, and the OCR image {} cannot be read: {err}", e.id, path.display()))?
            }
        };
        out.insert(e.id.clone(), bytes);
    }
    Ok(out)
}

/// The metadata digiplot hands back to `literarthur digitise`, pre-filled from the entry.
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

fn io(e: IoError) -> String {
    e.to_string()
}

/// Build or complete the Working project of `paper` (a folder or a card key) for the figures
/// `ids` (all when empty).
pub fn prepare(root: &Path, machine: &str, paper: &str, ids: &[String]) -> Result<Prepared, String> {
    let folder = paper_by_key(root, paper).ok_or_else(|| format!("no paper {paper:?} under papers/ (a folder name or a card key)"))?;
    let key = card_key(root, &folder).ok_or_else(|| format!("{folder}: the card has no key"))?;
    let path = root.join("papers").join(&folder).join(FIGURES_NAME);
    let text = std::fs::read_to_string(&path).map_err(|e| format!("cannot read {}: {e}", path.display()))?;
    let figures = list::load(&text, Some(&key)).map_err(|errors| format!("{}:\n{}", path.display(), errors.join("\n")))?;
    let wanted = entries(&figures, ids)?;
    if wanted.is_empty() {
        return Err(format!("{} lists no figure", path.display()));
    }

    let parent = root.join(WORKING_DIR);
    let project_dir = parent.join(format!("{folder}.digiplot"));
    let existing = if project_dir.is_dir() { Some(ProjectFile::open(&project_dir).map_err(io)?) } else { None };
    let has = |slug: &str| existing.as_ref().is_some_and(|(_, p)| p.figures.iter().any(|f| f.slug == slug));

    let mut done = Prepared { folder: project_dir.clone(), ..Prepared::default() };
    done.wanted = wanted.iter().map(|e| (e.slug.clone(), e.name.clone())).collect();
    let (kept, todo): (Vec<&Entry>, Vec<&Entry>) = wanted.iter().partition(|e| has(&e.slug));
    done.kept = kept.iter().map(|e| e.slug.clone()).collect();
    if todo.is_empty() {
        return Ok(done);
    }
    // Every image is made before anything is written, so a failure leaves the folder as it was.
    let pictures = images(root, machine, &folder, &key, &todo, &mut done.warnings)?;

    match existing {
        None => {
            let mut project = Project::new(folder.clone());
            project.figures.clear();
            project.shared.paper = Some(key.clone());
            let mut files = Vec::new();
            for e in &todo {
                let bytes = &pictures[&e.id];
                let (image_file, width, height) = checked_image_bytes(bytes, Path::new(&e.id)).map_err(io)?;
                let figure = Figure { slug: e.slug.clone(), image_file: image_file.into(), image_width: width, image_height: height, ..Figure::default() };
                files.push((figure.image_key(), bytes.clone()));
                let index = project.add_figure(figure).map_err(|er| er.to_string())?;
                // add_figure copied the Shared metadata over the Figure's: set the Figure's after it.
                fill(&mut project.figures[index], &key, e);
            }
            let mut written = project.to_bytes().map_err(io)?;
            written.files.extend(files);
            written.write_new_folder(&folder, &parent).map_err(io)?;
        }
        Some((mut file, mut project)) => {
            let mut made: Vec<Figure> = Vec::new();
            let result = (|| -> Result<(), String> {
                for e in &todo {
                    let image = decode_image_bytes(&pictures[&e.id], Path::new(&e.id)).map_err(io)?.to_rgba8();
                    let figure = file.new_figure_from_image(&project, &image, &e.slug).map_err(io)?;
                    made.push(figure.clone());
                    let index = project.add_figure(figure).map_err(|er| er.to_string())?;
                    // add_figure copied the Shared metadata over the Figure's: set the Figure's after it.
                    fill(&mut project.figures[index], &key, e);
                }
                file.save_checked(&project).map_err(|er| match er {
                    IoError::ChangedOnDisk(f) => format!(
                        "{} changed since it was read (is the digiplot window open and saved?); nothing was written, run prepare again",
                        f.display()
                    ),
                    other => other.to_string(),
                })
            })();
            if let Err(e) = result {
                // The image folders this run made are not in the project: remove them, so a rerun finds the same slugs.
                for f in &made {
                    let _ = std::fs::remove_dir_all(f.folder(file.folder()));
                }
                return Err(e);
            }
        }
    }
    done.added = todo.iter().map(|e| e.slug.clone()).collect();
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
    let exe = settings::load(root, machine)?
        .digiplot_exe()
        .ok_or_else(|| format!("digiplot_exe is not set in {}: set it in the Dashboard Settings view or by hand", file.display()))?;
    if !exe.is_file() {
        return Err(format!("digiplot_exe is set to {}, which is not a file; fix it in {}", exe.display(), file.display()));
    }
    let prepared = prepare(root, machine, paper, ids)?;
    launch(&exe, &["--control".as_ref(), CONTROL_PORT.as_ref(), prepared.folder.as_os_str()])
        .map_err(|e| format!("cannot start {}: {e}", exe.display()))?;
    let pick = if ids.is_empty() { Vec::new() } else { prepared.wanted.clone() };
    Ok(Opened { prepared, pick })
}
