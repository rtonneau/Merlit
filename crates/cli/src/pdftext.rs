//! A PDF's page count and the text layer of its first pages, read with hayro (pure Rust): what the
//! duplicate checks need before any OCR is paid for (`merlit ingest scan`, the guard of
//! `merlit ocr`). It replaces the pypdfium2 reads of the former `tools/base/dedup.py`
//! (`pdf_page_count`, `pdf_text`) and the page count of the ingest skill's `scan.py`.
//!
//! The text of a page is its glyphs in content order, with a space where the gap to the previous
//! glyph on the line is wider than a fifth of the font size (or a space glyph is drawn) and a line
//! break where the baseline moves. It is not pypdfium2's text to the byte, but it keeps what the
//! checks read: a DOI ends at a gap or a line end, and titles are compared without spaces or case
//! (`merlit_core::dedup`). A scanned page gives an empty text.
//!
//! When hayro cannot open a PDF, the page count falls back to `scan.py`'s heuristic: the largest
//! `/Count` of a `/Type /Pages` node, else the number of `/Type /Page` objects, in the file and in
//! its Flate-compressed object streams.

use std::io::Read;
use std::path::Path;
use std::sync::{Arc, OnceLock};

use hayro::hayro_interpret::font::GlyphRun;
use hayro::hayro_interpret::kurbo::{Affine, BezPath, Point, Rect, Shape, Vec2};
use hayro::hayro_interpret::{
    interpret_page, BlendMode, ClipPath, Context, Device, DrawMode, DrawProps, Image, ImageDrawProps, InterpreterCache,
    InterpreterSettings, SoftMask,
};
use hayro::hayro_syntax::{LoadPdfError, Pdf};
use regex::bytes::Regex;

/// Pages read by the duplicate checks.
pub const PROBE_PAGES: usize = 3;

/// Why a PDF's text or page count cannot be read (the former `dedup.NoText`).
fn unreadable(e: &LoadPdfError) -> String {
    let kind = match e {
        LoadPdfError::Decryption(_) => "Decryption",
        LoadPdfError::Invalid => "Invalid",
        #[allow(unreachable_patterns)]
        _ => "Error",
    };
    format!("unreadable PDF ({kind})")
}

/// Runs a hayro call; a panic in it (a malformed PDF) becomes that PDF's error instead of ending
/// the caller (a scan, or a Dashboard request), as the former subprocess's crash was.
fn guarded<T>(f: impl FnOnce() -> T) -> Result<T, String> {
    std::panic::catch_unwind(std::panic::AssertUnwindSafe(f)).map_err(|_| "unreadable PDF (Panic)".to_string())
}

fn open(path: &Path) -> Result<Pdf, String> {
    let data = std::fs::read(path).map_err(|e| format!("unreadable PDF ({})", io_kind(&e)))?;
    open_bytes(data)
}

fn open_bytes(data: Vec<u8>) -> Result<Pdf, String> {
    guarded(|| Pdf::new(Arc::new(data)))?.map_err(|e| unreadable(&e))
}

fn io_kind(e: &std::io::Error) -> String {
    format!("{:?}", e.kind())
}

/// The number of pages of a PDF (the former `dedup.pdf_page_count`); Err is the reason.
pub fn page_count(path: &Path) -> Result<usize, String> {
    let pdf = open(path)?;
    guarded(|| pdf.pages().len())
}

/// The text layer of the first `pages` pages (the former `dedup.pdf_text`); Err is the reason.
pub fn text(path: &Path, pages: usize) -> Result<Vec<String>, String> {
    let pdf = open(path)?;
    let all = guarded(|| pdf.pages())?;
    let mut out = Vec::new();
    for page in all.iter().take(pages) {
        out.push(guarded(|| page_text(page))?);
    }
    Ok(out)
}

/// One glyph as the text needs it: where it starts and ends on the page, its font size, its text.
struct Placed {
    start: Point,
    end: Point,
    size: f64,
    text: String,
}

#[derive(Default)]
struct Collector {
    glyphs: Vec<Placed>,
    /// (glyph count, first glyph's transform) of the last filled run: a fill-and-stroke text is
    /// drawn twice, the stroke right after the fill.
    last_fill: Option<(usize, [f64; 6])>,
}

impl<'a> Device<'a> for Collector {
    fn draw_path(&mut self, _: &BezPath, _: DrawProps<'a>, _: &DrawMode) {}
    fn push_clip_path(&mut self, _: &ClipPath) {}
    fn push_transparency_group(&mut self, _: f32, _: Option<SoftMask<'a>>, _: BlendMode) {}
    fn draw_image(&mut self, _: Image<'a, '_>, _: ImageDrawProps<'a>) {}
    fn pop_clip(&mut self) {}
    fn pop_transparency_group(&mut self) {}

    fn draw_glyph_run(&mut self, run: &GlyphRun<'_, 'a>, props: DrawProps<'a>, mode: &DrawMode) {
        let glyphs = run.glyphs();
        let signature = (glyphs.len(), glyphs.first().map(|g| g.transform().as_coeffs()).unwrap_or_default());
        match mode {
            DrawMode::Stroke(_) if self.last_fill == Some(signature) => {
                self.last_fill = None;
                return;
            }
            DrawMode::Fill(_) => self.last_fill = Some(signature),
            _ => self.last_fill = None,
        }
        for glyph in glyphs {
            let m: Affine = props.transform * glyph.transform();
            let text = match glyph.as_unicode() {
                Some(hayro::hayro_interpret::hayro_cmap::BfString::Char(c)) => c.to_string(),
                Some(hayro::hayro_interpret::hayro_cmap::BfString::String(s)) => s,
                None => continue,
            };
            // glyph space is 1000 units per em
            let size = (m * Vec2::new(0.0, 1000.0).to_point()).distance(m * Point::ORIGIN);
            let right = match &**glyph {
                hayro::hayro_interpret::font::Glyph::Outline(o) => match o.advance_width().map(f64::from) {
                    Some(a) if a > 0.0 => a,
                    _ => o.outline().bounding_box().x1.max(0.0),
                },
                hayro::hayro_interpret::font::Glyph::Type3(t) => t.advance_width().map(f64::from).unwrap_or(500.0),
            };
            self.glyphs.push(Placed { start: m * Point::ORIGIN, end: m * Point::new(right, 0.0), size, text });
        }
    }
}

/// The text of one page: glyphs in content order, a space at a wide gap, a line break where the
/// baseline moves.
fn page_text(page: &hayro::hayro_syntax::page::Page<'_>) -> String {
    let (w, h) = page.render_dimensions();
    let cache = InterpreterCache::new();
    let mut ctx = Context::new(
        Affine::IDENTITY,
        Rect::new(0.0, 0.0, f64::from(w), f64::from(h)),
        &cache,
        page.xref(),
        InterpreterSettings::default(),
    );
    let mut device = Collector::default();
    interpret_page(page, &mut ctx, &mut device);
    assemble(&device.glyphs)
}

fn assemble(glyphs: &[Placed]) -> String {
    let mut out = String::new();
    let mut prev: Option<&Placed> = None;
    for g in glyphs {
        if let Some(p) = prev {
            let size = p.size.max(g.size).max(1e-6);
            let same_line = (g.start.y - p.start.y).abs() <= 0.5 * size;
            let gap = g.start.x - p.end.x;
            if !same_line || gap < -size {
                if !out.ends_with('\n') {
                    out.push('\n');
                }
            } else if gap > 0.2 * size
                && !out.ends_with(char::is_whitespace)
                && !g.text.starts_with(char::is_whitespace)
            {
                out.push(' ');
            }
        }
        out.push_str(&g.text);
        prev = Some(g);
    }
    out
}

// ---- the page-count heuristic (scan.py) ----

fn stream_re() -> &'static Regex {
    static RE: OnceLock<Regex> = OnceLock::new();
    RE.get_or_init(|| Regex::new(r"(?s-u)<<(.{0,400}?)>>\s*stream\r?\n").expect("stream pattern"))
}

fn pages_count_re() -> &'static Regex {
    static RE: OnceLock<Regex> = OnceLock::new();
    RE.get_or_init(|| {
        Regex::new(r"(?s-u)/Type\s*/Pages\b[^>]*?/Count\s+(\d+)|/Count\s+(\d+)[^>]*?/Type\s*/Pages\b")
            .expect("count pattern")
    })
}

fn page_re() -> &'static Regex {
    static RE: OnceLock<Regex> = OnceLock::new();
    RE.get_or_init(|| Regex::new(r"(?-u)/Type\s*/Page").expect("page pattern"))
}

/// Python's `/Type\s*/Page(?!s)\b`: the match is not followed by a word character.
fn page_objects(text: &[u8]) -> usize {
    page_re()
        .find_iter(text)
        .filter(|m| text.get(m.end()).is_none_or(|b| !(b.is_ascii_alphanumeric() || *b == b'_')))
        .count()
}

/// The decompressed bodies of the Flate-compressed object streams (/ObjStm), where page objects
/// often hide.
fn object_streams(data: &[u8]) -> Vec<Vec<u8>> {
    let mut out = Vec::new();
    for m in stream_re().captures_iter(data) {
        let head = &m[1];
        let has = |needle: &[u8]| head.windows(needle.len()).any(|w| w == needle);
        if !has(b"/ObjStm") || !has(b"/FlateDecode") {
            continue;
        }
        let start = m.get(0).map_or(0, |g| g.end());
        let end = data[start..].windows(9).position(|w| w == b"endstream").map_or(data.len(), |p| start + p);
        let mut body = Vec::new();
        // zlib.decompressobj().decompress(): what decodes before an error or the end is kept
        let mut decoder = flate2::read::ZlibDecoder::new(&data[start..end]);
        match decoder.read_to_end(&mut body) {
            Ok(_) => out.push(body),
            Err(_) if !body.is_empty() => out.push(body),
            Err(_) => {}
        }
    }
    out
}

/// `scan.py`'s page count without a PDF library: (pages, method) or (None, reason).
pub fn heuristic_page_count(data: &[u8]) -> (Option<usize>, &'static str) {
    if !data.starts_with(b"%PDF") {
        return (None, "not a PDF");
    }
    let streams = object_streams(data);
    let texts: Vec<&[u8]> = std::iter::once(data).chain(streams.iter().map(Vec::as_slice)).collect();
    let counts: Vec<usize> = texts
        .iter()
        .flat_map(|t| pages_count_re().captures_iter(t))
        .filter_map(|c| {
            let digits = c.get(1).or_else(|| c.get(2))?;
            std::str::from_utf8(digits.as_bytes()).ok()?.parse().ok()
        })
        .collect();
    if let Some(max) = counts.into_iter().max() {
        return (Some(max), "page tree");
    }
    let pages: usize = texts.iter().map(|t| page_objects(t)).sum();
    if pages > 0 {
        (Some(pages), "page objects")
    } else {
        (None, "page count not found")
    }
}

/// The page count `ingest scan` shows: hayro's, else the heuristic's; (pages, reason when None).
pub fn scan_page_count(path: &Path) -> (Option<usize>, String) {
    if let Ok(n) = page_count(path) {
        if n > 0 {
            return (Some(n), String::new());
        }
    }
    match std::fs::read(path) {
        Ok(data) => {
            let (pages, how) = heuristic_page_count(&data);
            (pages, if pages.is_some() { String::new() } else { how.to_string() })
        }
        Err(e) => (None, format!("unreadable ({})", io_kind(&e))),
    }
}

/// A small valid PDF with one line of Helvetica text per page (tests: the text layer without a
/// PDF writer). `(`, `)` and `\` in the text are escaped.
#[doc(hidden)]
pub fn minimal_pdf(pages: &[&str]) -> Vec<u8> {
    let n = pages.len();
    // objects: 1 catalog, 2 pages, 3 font, then (page, content) per page
    let mut objects: Vec<String> = vec![
        "<< /Type /Catalog /Pages 2 0 R >>".into(),
        format!(
            "<< /Type /Pages /Count {n} /Kids [{}] >>",
            (0..n).map(|i| format!("{} 0 R", 4 + 2 * i)).collect::<Vec<_>>().join(" ")
        ),
        "<< /Type /Font /Subtype /Type1 /BaseFont /Helvetica /Encoding /WinAnsiEncoding >>".into(),
    ];
    for (i, text) in pages.iter().enumerate() {
        let escaped = text.replace('\\', "\\\\").replace('(', "\\(").replace(')', "\\)");
        let stream = format!("BT /F1 12 Tf 72 720 Td ({escaped}) Tj ET");
        objects.push(format!(
            "<< /Type /Page /Parent 2 0 R /MediaBox [0 0 612 792] /Resources << /Font << /F1 3 0 R >> >> /Contents {} 0 R >>",
            5 + 2 * i
        ));
        objects.push(format!("<< /Length {} >>\nstream\n{stream}\nendstream", stream.len()));
    }
    let mut out = b"%PDF-1.4\n".to_vec();
    let mut offsets = Vec::new();
    for (i, body) in objects.iter().enumerate() {
        offsets.push(out.len());
        out.extend(format!("{} 0 obj\n{body}\nendobj\n", i + 1).as_bytes());
    }
    let xref = out.len();
    out.extend(format!("xref\n0 {}\n0000000000 65535 f \n", objects.len() + 1).as_bytes());
    for o in offsets {
        out.extend(format!("{o:010} 00000 n \n").as_bytes());
    }
    out.extend(
        format!("trailer\n<< /Size {} /Root 1 0 R >>\nstartxref\n{xref}\n%%EOF\n", objects.len() + 1).as_bytes(),
    );
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn placed(x: f64, y: f64, w: f64, text: &str) -> Placed {
        Placed { start: Point::new(x, y), end: Point::new(x + w, y), size: 10.0, text: text.into() }
    }

    #[test]
    fn gaps_become_spaces_and_baselines_line_breaks() {
        let glyphs = [
            placed(0.0, 0.0, 5.0, "d"),
            placed(5.2, 0.0, 5.0, "o"),
            placed(10.2, 0.0, 5.0, "i"),
            placed(18.0, 0.0, 5.0, "x"),
            placed(0.0, 12.0, 5.0, "y"),
        ];
        assert_eq!(assemble(&glyphs), "doi x\ny");
    }

    #[test]
    fn the_heuristic_counts_the_page_tree_then_the_page_objects() {
        assert_eq!(heuristic_page_count(b"nope"), (None, "not a PDF"));
        assert_eq!(heuristic_page_count(b"%PDF-1.4 << /Type /Pages /Count 7 >>"), (Some(7), "page tree"));
        assert_eq!(
            heuristic_page_count(b"%PDF-1.4 << /Type /Page >> << /Type /Page/X >> << /Type /Pages >>"),
            (Some(2), "page objects")
        );
        assert_eq!(heuristic_page_count(b"%PDF-1.4 x"), (None, "page count not found"));
    }

    #[test]
    fn the_heuristic_reads_compressed_object_streams() {
        use std::io::Write;
        let mut z = flate2::write::ZlibEncoder::new(Vec::new(), flate2::Compression::default());
        z.write_all(b"<< /Type /Pages /Count 12 /Kids [] >>").unwrap();
        let body = z.finish().unwrap();
        let mut pdf = b"%PDF-1.5\n<< /Type /ObjStm /Filter /FlateDecode /N 1 >>\nstream\n".to_vec();
        pdf.extend(&body);
        pdf.extend(b"\nendstream\n");
        assert_eq!(heuristic_page_count(&pdf), (Some(12), "page tree"));
    }

    #[test]
    fn the_text_layer_and_page_count_of_a_small_pdf() {
        let dir = std::env::temp_dir().join(format!("merlit-pdftext-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let p = dir.join("t.pdf");
        std::fs::write(&p, minimal_pdf(&["Water radiolysis (pulsed) doi:10.1000/abc", "Page two", "three", "four"]))
            .unwrap();
        assert_eq!(page_count(&p), Ok(4));
        assert_eq!(scan_page_count(&p), (Some(4), String::new()));
        let pages = text(&p, PROBE_PAGES).unwrap();
        assert_eq!(pages.len(), 3);
        assert!(pages[0].contains("Water radiolysis (pulsed) doi:10.1000/abc"), "{pages:?}");
        assert!(pages[1].contains("Page two"), "{pages:?}");
        std::fs::write(&p, b"%PDF-1.4 broken").unwrap();
        assert!(text(&p, 3).unwrap_err().starts_with("unreadable PDF"));
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn a_panic_in_hayro_is_the_pdfs_error() {
        assert_eq!(guarded(|| 3), Ok(3));
        let caught: Result<usize, String> = guarded(|| panic!("malformed"));
        assert_eq!(caught, Err("unreadable PDF (Panic)".to_string()));
        // opening goes through the guard: garbage bytes are an error, never a crash
        assert!(open_bytes(b"not a pdf at all".to_vec()).err().is_some_and(|e| e.starts_with("unreadable PDF")));
    }
}
