//! `merlit page KEY PAGE [--si] [--png]`: locate (and optionally render) one page of a
//! paper's PDF in its `not_to_use/` folder.
//!
//! KEY is the paper's key from its card. PAGE is the PDF page index, 1-based: the same
//! "PDF p. N" convention as the `<!-- page N -->` markers of the `.lite.md` files. With `si` the
//! PDF is the supplement (`not_to_use/<stem>.si.pdf`), else the main one. The renderer is hayro
//! (pure Rust, CPU only).

use std::path::{Path, PathBuf};
use std::sync::Arc;

use hayro::hayro_interpret::InterpreterSettings;
use hayro::hayro_syntax::Pdf;
use hayro::vello_cpu::color::palette::css::WHITE;
use hayro::vello_cpu::Pixmap;
use hayro::{render, PixmapSettings, RenderCache, RenderSettings};
use merlit_core::frontmatter::{self, Value};

const PAPERS_DIR: &str = "papers";
/// 72 dpi * 2: the scale of `merlit page --png`.
const RENDER_SCALE: f32 = 2.0;

/// What `merlit page` prints, line by line.
pub struct Located {
    pub pdf: PathBuf,
    pub si: bool,
    pub page: u32,
    pub count: usize,
    pub png: Option<PathBuf>,
}

impl Located {
    pub fn report(&self) -> String {
        let mut out = format!(
            "PDF: {}\n{} p. {} of {}\n",
            self.pdf.display(),
            if self.si { "SI" } else { "PDF" },
            self.page,
            self.count
        );
        if let Some(p) = &self.png {
            out.push_str(&format!("PNG: {}\n", p.display()));
        }
        out
    }
}

/// The folder of the card whose `key` is `key` (the first in folder order).
fn folder_of(root: &Path, key: &str) -> Result<String, String> {
    let papers = root.join(PAPERS_DIR);
    let mut cards: Vec<PathBuf> = std::fs::read_dir(&papers)
        .map(|rd| rd.filter_map(|e| e.ok()).map(|e| e.path().join("card.md")).filter(|p| p.is_file()).collect())
        .unwrap_or_default();
    cards.sort();
    for card in cards {
        let Ok(doc) = std::fs::read_to_string(&card) else { continue };
        let (fm, _) = frontmatter::parse(&doc);
        if matches!(fm.get("key"), Some(Value::Text(k)) if k == key) {
            return Ok(card.parent().and_then(|p| p.file_name()).unwrap_or_default().to_string_lossy().into_owned());
        }
    }
    Err(format!("no paper with key {key:?} in {}", papers.display()))
}

/// The folder and the PDF path in the paper's `not_to_use/` for a card key: the main PDF, or with `si` the
/// supplement (`*.si.pdf`; the main PDF is the one that is not a `*.si.pdf`).
///
/// A Batch's Staging copy leaves the PDFs out: when `root` has none, the same folder of the source
/// Data root (`MERLIT_SOURCE_DATA`) is read instead, never written.
pub fn find_pdf(root: &Path, key: &str, si: bool) -> Result<(String, PathBuf), String> {
    let folder = folder_of(root, key)?;
    let pdf_dir = root.join(PAPERS_DIR).join(&folder).join("not_to_use");
    let pdfs_in = |dir: &Path| -> Vec<PathBuf> {
        let mut pdfs: Vec<PathBuf> = std::fs::read_dir(dir)
            .map(|rd| {
                rd.filter_map(|e| e.ok())
                    .map(|e| e.path())
                    .filter(|p| {
                        let n = p.file_name().unwrap_or_default().to_string_lossy().to_lowercase();
                        n.ends_with(".pdf") && n.ends_with(".si.pdf") == si
                    })
                    .collect()
            })
            .unwrap_or_default();
        pdfs.sort();
        pdfs
    };
    let mut pdfs = pdfs_in(&pdf_dir);
    if pdfs.is_empty() {
        if let Some(source) = crate::dataroot::source_data() {
            pdfs = pdfs_in(&source.join(PAPERS_DIR).join(&folder).join("not_to_use"));
        }
    }
    let what = if si { "supplement PDF" } else { "PDF" };
    match pdfs.len() {
        0 => Err(format!("no {what} for {key} in {}", pdf_dir.display())),
        1 => Ok((folder, pdfs.remove(0))),
        _ => Err(format!("several {what}s for {key} in {}", pdf_dir.display())),
    }
}

fn png_path(key: &str, page: u32, si: bool) -> PathBuf {
    let safe: String =
        key.chars().map(|c| if c.is_ascii_alphanumeric() || matches!(c, '_' | '.' | '-') { c } else { '_' }).collect();
    std::env::temp_dir().join(format!("merlit_{safe}{}_p{page}.png", if si { "_si" } else { "" }))
}

/// Page `page` (1-based) of `pdf` rendered on white at `scale` times its size in points (2.0 is
/// 144 dpi, 300 / 72 is 300 dpi). The caller checks the page number.
pub fn render_pixmap(pdf: &Pdf, page: u32, scale: f32) -> Pixmap {
    let pages = pdf.pages();
    let cache = RenderCache::new();
    render(
        &pages[page as usize - 1],
        &cache,
        &InterpreterSettings::default(),
        &RenderSettings::default(),
        &PixmapSettings { x_scale: scale, y_scale: scale, bg_color: WHITE },
    )
}

/// The PDF at `path`, opened.
pub fn open_pdf(path: &Path) -> Result<Pdf, String> {
    let data = std::fs::read(path).map_err(|e| format!("cannot read {}: {e}", path.display()))?;
    Pdf::new(Arc::new(data)).map_err(|e| format!("cannot open {}: {e:?}", path.display()))
}

fn render_png(pdf: &Pdf, page: u32, key: &str, si: bool) -> Result<PathBuf, String> {
    let out = png_path(key, page, si);
    let bytes = render_pixmap(pdf, page, RENDER_SCALE).into_png().map_err(|e| format!("cannot encode the PNG: {e}"))?;
    std::fs::write(&out, bytes).map_err(|e| format!("cannot write {}: {e}", out.display()))?;
    Ok(out)
}

pub fn run(root: &Path, key: &str, page: u32, png: bool, si: bool) -> Result<Located, String> {
    let (_, pdf_path) = find_pdf(root, key, si)?;
    let pdf = open_pdf(&pdf_path)?;
    let count = pdf.pages().len();
    let name = pdf_path.file_name().unwrap_or_default().to_string_lossy();
    if page < 1 || page as usize > count {
        return Err(format!("page {page} out of range: {name} has {count} pages (PDF page index 1-{count})"));
    }
    let png = if png { Some(render_png(&pdf, page, key, si)?) } else { None };
    Ok(Located { pdf: pdf_path, si, page, count, png })
}
