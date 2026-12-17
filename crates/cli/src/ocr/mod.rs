//! `merlit ocr` and `merlit trim-md`: scientific PDFs to Markdown with the Mistral OCR API
//! (the port of tools/ocr/mistral-ocr.py and mistral-trim-md.py; the text pipeline itself is the
//! core's `lite` and `mdtrim`).
//!
//! `merlit ocr PDF [PDF ...]` writes, for each PDF, the folder DIR (`<pdf-stem>/` next to the
//! PDF, or `PARENT/<pdf-stem>/` with `-o PARENT`):
//!
//! ```text
//! <stem>.lite.md          the text to read (page markers, no furniture or back matter)
//! not_to_use/<stem>.pdf   the original PDF, moved there (also with -o)
//! not_to_use/<stem>.md    the full text (--no-lite: <stem>.md at DIR's root)
//! assets/img-*            figures cropped by the OCR
//! assets/references.md    the reference list, one anchor per entry
//! assets/references.bib   BibTeX resolved on Crossref (--no-resolve skips it; --no-cache)
//! assets/ocr.json         the raw OCR response; --from-json rebuilds from it for free
//! ```
//!
//! After a conversion the PDF, DIR and `<stem>` take the name `<year>_<Author>_<keywords>`
//! (`--no-rename` keeps the original, `--keywords N`); the name comes from Crossref when page 1
//! prints the paper's own DOI, else from the first heading, the names under it and the first year.
//! A second run on a converted PDF does nothing but tidy an older layout (`--force` redoes the OCR,
//! `--from-json --force` rebuilds for free). `--si` converts a supplement into its paper's folder
//! (`<stem>.si.lite.md`, `assets/ocr.si.json`, its figures with the `si-` prefix,
//! `not_to_use/<stem>.si.pdf`). The duplicate guard ([`guard`]) OCRs the first pages of a full
//! conversion into a papers/ folder with cards and stops (exit 3) when the paper is in the base.
//! Nothing is billed before every check passes (a real PDF of at most 50 MiB, a writable output
//! folder, an accepted key); the paid response is saved next to the PDF at once, and an error after
//! that names the `--from-json` command that rebuilds without a new call. `--dry-run` previews
//! every action with no network and no write. The converted PDF stays in the paper's
//! `not_to_use/`.
//!
//! Exit codes: 0 ok, 1 a PDF failed, 2 usage error, 3 a duplicate (a failure outranks it).
//! Differences from the script: output is always plain (`--no-color` is accepted and changes
//! nothing); Ctrl-C ends the process without the script's "Interrupted" message (the paid response,
//! once saved, stays where it is); `assets/ocr.json` holds the API's JSON re-indented (the script
//! wrote the SDK's model dump of it).

pub mod bib;
pub mod guard;
pub mod mistral;
pub mod naming;

use std::io::Write;
use std::path::{Component, Path, PathBuf};
use std::time::Duration;

use merlit_core::lite::{self, Conversion};
use merlit_core::{mdtrim, pytext};
use regex::Regex;

use self::bib::Biblio;
use self::guard::{Duplicate, EXIT_DUPLICATE, PROBE_PAGES};
use self::mistral::{api_error, Mistral, Pages};
use self::naming::{paper_identity, paper_stem, KEYWORDS_MAX, STEM_MAX};
use crate::pyjson::Value;

pub const DEFAULT_MODEL: &str = "mistral-ocr-latest";
/// DIR/not_to_use/ keeps the PDF and the full Markdown out of the way.
pub const ORIGINALS: &str = "not_to_use";
/// Mistral's upload limit for OCR documents.
pub const PDF_MAX_BYTES: u64 = 50 * 1024 * 1024;

// ---------------------------------------------------------------- terminal output

/// Action lines, warnings and summary tables, as the script printed them without colour.
pub struct Ui<'a> {
    out: &'a mut dyn Write,
    err: &'a mut dyn Write,
    /// This PDF's warnings (its summary counts them).
    pub warnings: Vec<String>,
}

impl<'a> Ui<'a> {
    pub fn new(out: &'a mut dyn Write, err: &'a mut dyn Write) -> Ui<'a> {
        Ui { out, err, warnings: Vec::new() }
    }

    fn line(&mut self, mark: &str, text: &str) {
        let _ = writeln!(self.out, "{mark} {text}");
        let _ = self.out.flush();
    }

    pub fn ok(&mut self, text: &str) {
        self.line("✔", text);
    }

    pub fn plan(&mut self, text: &str) {
        self.line("·", text);
    }

    pub fn warn(&mut self, text: &str) {
        self.warnings.push(text.to_string());
        self.line("⚠", text);
    }

    pub fn error(&mut self, text: &str) {
        let _ = writeln!(self.err, "Error: {text}");
        let _ = self.err.flush();
    }

    pub fn header(&mut self, text: &str) {
        let _ = writeln!(self.out, "\n== {text}");
    }

    pub fn status(&mut self, text: &str) {
        self.line("…", text);
    }

    pub fn summary(&mut self, title: &str, rows: &[(String, String)]) {
        let _ = writeln!(self.out, "{title}");
        let width = rows.iter().map(|(k, _)| k.chars().count()).max().unwrap_or(0);
        for (key, value) in rows {
            let pad = " ".repeat(width - key.chars().count());
            let _ = writeln!(self.out, "  {key}{pad}  {value}");
        }
        let _ = self.out.flush();
    }

    /// `ok` in a run, `plan` in a dry run.
    fn done(&mut self, dry_run: bool, text: &str) {
        if dry_run {
            self.plan(text)
        } else {
            self.ok(text)
        }
    }
}

// ---------------------------------------------------------------- arguments

/// The options of `merlit ocr` (mistral-ocr.py's).
#[derive(clap::Args, Debug, Clone)]
pub struct Args {
    /// PDF file, wildcard pattern (e.g. "papers/*.pdf", expanded by the command) or folder (its *.pdf files, not subfolders)
    #[arg(required = true, value_name = "PDF")]
    pub inputs: Vec<String>,
    /// Parent folder of the outputs: each PDF goes to DIR/<name>/ (default: <name>/ next to the PDF)
    #[arg(short = 'o', long = "output", value_name = "DIR")]
    pub output: Option<PathBuf>,
    /// Do not write <stem>.lite.md; the full <stem>.md then stays at DIR's root instead of DIR/not_to_use/
    #[arg(long = "no-lite", overrides_with = "lite")]
    pub no_lite: bool,
    /// Write <stem>.lite.md (the default; kept for old commands)
    #[arg(long = "lite", overrides_with = "no_lite")]
    pub lite: bool,
    /// 0-based pages to OCR, e.g. 0-5 or 0,2-4 (default: all)
    #[arg(long, value_name = "SPEC")]
    pub pages: Option<String>,
    /// OCR model
    #[arg(long, default_value = DEFAULT_MODEL)]
    pub model: String,
    /// Do not look references up on Crossref (no references.bib)
    #[arg(long)]
    pub no_resolve: bool,
    /// Ask Crossref again instead of reusing its answers cached in the state folder (cache/crossref/)
    #[arg(long)]
    pub no_cache: bool,
    /// Rebuild from a saved OCR response instead of calling Mistral (default PATH: DIR/assets/ocr.json; an explicit PATH needs a single PDF)
    #[arg(long, value_name = "PATH", num_args = 0..=1, default_missing_value = "")]
    pub from_json: Option<String>,
    /// Replace an existing output folder (it is moved to DIR.bak.<timestamp>)
    #[arg(long)]
    pub force: bool,
    /// Convert even when the paper looks already in the base (no first-pages check)
    #[arg(long)]
    pub allow_duplicate: bool,
    /// Keep the PDF name (default: rename it, the output folder and the markdown to <year>_<Author>_<keywords>)
    #[arg(long)]
    pub no_rename: bool,
    /// Title keywords in the new name, 1-12
    #[arg(long, value_name = "N", default_value_t = KEYWORDS_MAX as i64, allow_negative_numbers = true)]
    pub keywords: i64,
    /// Show what would happen; no network, no writes
    #[arg(long)]
    pub dry_run: bool,
    /// The PDF is the supplementary information of the paper whose folder holds it: write <stem>.si.lite.md and assets/ocr.si.json there
    #[arg(long)]
    pub si: bool,
    /// Plain output (always plain; kept for old commands)
    #[arg(long)]
    pub no_color: bool,
}

impl Args {
    fn write_lite(&self) -> bool {
        !self.no_lite
    }

    /// `--pages` without spaces, None when not given (or empty).
    fn pages_spec(&self) -> Option<String> {
        self.pages.as_deref().map(|p| p.replace(' ', "")).filter(|p| !p.is_empty())
    }
}

// ---------------------------------------------------------------- services

/// What a conversion asks outside the files: Mistral, the PDF's page count, Crossref (fakes in tests).
pub trait Services {
    /// A Mistral client whose key the server accepts (prints the key check).
    fn connect(&mut self, ui: &mut Ui) -> Result<Box<dyn Mistral>, String>;
    /// The PDF's page count, read locally; Err is why it could not be read.
    fn page_count(&mut self, pdf: &Path) -> Result<usize, String>;
    /// The Crossref client.
    fn biblio(&mut self) -> &mut dyn Biblio;
}

/// The real services: the Mistral key of this machine, hayro for the page count, the repository's
/// Crossref client.
pub struct System {
    crossref: bib::Crossref,
}

impl System {
    /// `root` the repository (Crossref's settings and cache); `cache` false for `--no-cache`.
    pub fn new(root: &Path, cache: bool) -> System {
        System { crossref: bib::Crossref::new(root, cache) }
    }
}

impl Services for System {
    fn connect(&mut self, ui: &mut Ui) -> Result<Box<dyn Mistral>, String> {
        let key = crate::apikeys::Keys::system().mistral();
        if key.is_empty() {
            return Err(mistral::MISSING.to_string());
        }
        let client = mistral::Https::new(&key)?;
        ui.status("Checking the Mistral API key…");
        client.check_key().map_err(|e| api_error(e, "Checking the Mistral API key"))?;
        ui.ok("Mistral API key accepted");
        Ok(Box::new(client))
    }

    fn page_count(&mut self, pdf: &Path) -> Result<usize, String> {
        crate::pdftext::page_count(pdf)
    }

    fn biblio(&mut self) -> &mut dyn Biblio {
        &mut self.crossref
    }
}

// ---------------------------------------------------------------- paths and small helpers

/// The same folder in the source Data root (`MERLIT_SOURCE_DATA`) of a batch's Staging copy:
/// `folder` is below the Data root this process runs on (`MERLIT_DATA`, as the batch's agents
/// and `done` commands have it). None outside a batch.
pub(crate) fn in_source(folder: &Path) -> Option<PathBuf> {
    let source = crate::dataroot::source_data()?;
    let data = resolve(&crate::dataroot::resolve(None).ok()?);
    Some(source.join(folder.strip_prefix(&data).ok()?))
}

/// The `ocr.json` of a converted paper folder: its own, else (a batch's Staging copy leaves it out)
/// the one in `source_folder`, the same folder of the source Data root, read only.
pub(crate) fn ocr_json_of(folder: &Path, source_folder: Option<&Path>) -> Option<PathBuf> {
    [Some(folder), source_folder].into_iter().flatten().map(|f| f.join("assets").join("ocr.json")).find(|p| p.is_file())
}

/// A path as Python's `sorted` orders them here (case-insensitive on Windows).
pub(crate) fn sort_key(p: &Path) -> String {
    let s = p.to_string_lossy().into_owned();
    if cfg!(windows) {
        s.to_lowercase()
    } else {
        s
    }
}

/// `Path.expanduser`.
pub fn expanduser(text: &str) -> PathBuf {
    let home = || std::env::var_os(if cfg!(windows) { "USERPROFILE" } else { "HOME" }).map(PathBuf::from);
    if text == "~" {
        if let Some(h) = home() {
            return h;
        }
    }
    if let Some(rest) = text.strip_prefix("~/").or_else(|| if cfg!(windows) { text.strip_prefix("~\\") } else { None })
    {
        if let Some(h) = home() {
            return h.join(rest);
        }
    }
    PathBuf::from(text)
}

/// `Path.resolve()` (not strict): absolute, `.` and `..` folded, the existing part canonical.
pub fn resolve(path: &Path) -> PathBuf {
    let absolute =
        if path.is_absolute() { path.to_path_buf() } else { std::env::current_dir().unwrap_or_default().join(path) };
    let mut lexical = PathBuf::new();
    for c in absolute.components() {
        match c {
            Component::CurDir => {}
            Component::ParentDir => {
                lexical.pop();
            }
            other => lexical.push(other.as_os_str()),
        }
    }
    let mut existing = lexical.clone();
    let mut rest = Vec::new();
    loop {
        if let Ok(real) = std::fs::canonicalize(&existing) {
            let mut out = plain(&real);
            for part in rest.iter().rev() {
                out.push(part);
            }
            return out;
        }
        match (existing.file_name().map(|n| n.to_os_string()), existing.parent().map(Path::to_path_buf)) {
            (Some(name), Some(parent)) => {
                rest.push(name);
                existing = parent;
            }
            _ => return lexical,
        }
    }
}

/// A canonical Windows path without its `\\?\` prefix (`\\?\UNC\server` -> `\\server`).
fn plain(path: &Path) -> PathBuf {
    let s = path.to_string_lossy();
    if let Some(rest) = s.strip_prefix(r"\\?\UNC\") {
        PathBuf::from(format!(r"\\{rest}"))
    } else if let Some(rest) = s.strip_prefix(r"\\?\") {
        PathBuf::from(rest)
    } else {
        path.to_path_buf()
    }
}

/// `base / rel` with `rel` written with `/`.
pub fn join_rel(base: &Path, rel: &str) -> PathBuf {
    rel.split('/').fold(base.to_path_buf(), |p, part| p.join(part))
}

fn name_of(p: &Path) -> String {
    p.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default()
}

fn stem_of(p: &Path) -> String {
    p.file_stem().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default()
}

fn is_pdf_name(p: &Path) -> bool {
    p.extension().is_some_and(|e| e.to_string_lossy().eq_ignore_ascii_case("pdf"))
}

/// `os.path.samefile`, false when either is missing.
fn same_file(a: &Path, b: &Path) -> bool {
    match (std::fs::canonicalize(a), std::fs::canonicalize(b)) {
        (Ok(a), Ok(b)) => a == b,
        _ => false,
    }
}

/// The UTC time stamp of the file names the command writes (`20261206T101112123456Z`).
pub fn stamp() -> String {
    chrono::Utc::now().format("%Y%m%dT%H%M%S%6fZ").to_string()
}

/// `human_size`: B, then KiB and MiB with one decimal.
pub fn human_size(n: u64) -> String {
    if n < 1024 {
        return format!("{n} B");
    }
    let kib = n as f64 / 1024.0;
    if kib < 1024.0 {
        return format!("{kib:.1} KiB");
    }
    format!("{:.1} MiB", kib / 1024.0)
}

/// `<path>.bak.<stamp>`, a counter added while taken.
pub fn backup_path(path: &Path) -> PathBuf {
    let name = name_of(path);
    let mut candidate = path.with_file_name(format!("{name}.bak.{}", stamp()));
    let mut counter = 1;
    while candidate.exists() {
        candidate = path.with_file_name(format!("{name}.bak.{}.{counter}", stamp()));
        counter += 1;
    }
    candidate
}

/// A file held by another process: access denied, or (Windows) a sharing or lock violation (32, 33),
/// which Python's `PermissionError` also covered.
fn held(e: &std::io::Error) -> bool {
    e.kind() == std::io::ErrorKind::PermissionDenied || matches!(e.raw_os_error(), Some(32 | 33))
}

/// `rename`, retried on Windows while a sync client or antivirus holds a file inside `src`.
pub fn rename(src: &Path, dst: &Path) -> std::io::Result<()> {
    let tries = 10;
    for attempt in 0.. {
        match std::fs::rename(src, dst) {
            Err(e) if cfg!(windows) && held(&e) && attempt < tries - 1 => {
                std::thread::sleep(Duration::from_secs(1));
            }
            other => return other,
        }
    }
    unreachable!()
}

/// A rename refused because the two paths are on different drives.
fn crosses_drives(e: &std::io::Error) -> bool {
    e.kind() == std::io::ErrorKind::CrossesDevices || e.raw_os_error() == Some(if cfg!(windows) { 17 } else { 18 })
}

/// Move a folder to `dst`, also to another drive; never onto an existing path.
pub fn move_dir(src: &Path, dst: &Path) -> Result<(), String> {
    move_dir_with(src, dst, rename)
}

/// [`move_dir`] with its first rename given (the tests have no second drive). On another drive the
/// folder is copied under a partial name, compared file by file and put in place; `src` is
/// removed only after that, so a failure before leaves it whole and nothing at `dst`.
fn move_dir_with(src: &Path, dst: &Path, first: impl Fn(&Path, &Path) -> std::io::Result<()>) -> Result<(), String> {
    if dst.exists() {
        return Err(format!("{} already exists", dst.display()));
    }
    match first(src, dst) {
        Ok(()) => return Ok(()),
        Err(e) if crosses_drives(&e) => {}
        Err(e) => return Err(io_text(&e)),
    }
    let partial = dst.with_file_name(format!(".{}.partial-{}", name_of(dst), stamp()));
    copy_dir_checked(src, &partial).and_then(|()| rename(&partial, dst)).map_err(|e| {
        let _ = std::fs::remove_dir_all(&partial);
        format!("cannot copy {} to {}: {}", src.display(), dst.display(), io_text(&e))
    })?;
    let tries = 10;
    for attempt in 1.. {
        match std::fs::remove_dir_all(src) {
            Err(e) if cfg!(windows) && held(&e) && attempt < tries => std::thread::sleep(Duration::from_secs(1)),
            Err(e) => {
                return Err(format!(
                    "{} is copied to {}, but the original cannot be removed ({}): delete it by hand",
                    src.display(),
                    dst.display(),
                    io_text(&e)
                ))
            }
            Ok(()) => break,
        }
    }
    Ok(())
}

/// Copy the folder `src` to the new folder `dst`, and compare each copy with its original.
fn copy_dir_checked(src: &Path, dst: &Path) -> std::io::Result<()> {
    std::fs::create_dir(dst)?;
    for entry in std::fs::read_dir(src)? {
        let entry = entry?;
        let (from, to) = (entry.path(), dst.join(entry.file_name()));
        if from.is_dir() {
            copy_dir_checked(&from, &to)?;
        } else {
            std::fs::copy(&from, &to)?;
            if crate::dedup::digest(&from)? != crate::dedup::digest(&to)? {
                return Err(std::io::Error::other(format!("the copy of {} differs", from.display())));
            }
        }
    }
    Ok(())
}

/// Move a file to `dst`, also to another drive; never onto an existing file.
pub fn move_file(src: &Path, dst: &Path) -> std::io::Result<()> {
    if dst.exists() {
        return Err(std::io::Error::new(
            std::io::ErrorKind::AlreadyExists,
            format!("{} already exists", dst.display()),
        ));
    }
    match rename(src, dst) {
        Ok(()) => Ok(()),
        Err(e) if crosses_drives(&e) => {
            std::fs::copy(src, dst)?;
            std::fs::remove_file(src)
        }
        Err(e) => Err(e),
    }
}

/// An I/O error as the script showed it: its text, without Rust's "(os error N)".
fn io_text(e: &std::io::Error) -> String {
    let s = e.to_string();
    match s.rfind(" (os error ") {
        Some(at) => s[..at].to_string(),
        None => s,
    }
}

/// A text file written with `\n` line ends, through a partial file and a rename.
fn write_atomic(target: &Path, content: &[u8]) -> std::io::Result<()> {
    let partial = target.with_file_name(format!(".{}.partial-{}", name_of(target), stamp()));
    std::fs::write(&partial, content)?;
    std::fs::rename(&partial, target).inspect_err(|_| {
        let _ = std::fs::remove_file(&partial);
    })
}

/// The Markdown with its assets/ links made relative to DIR/not_to_use/.
pub fn from_originals(markdown: &str) -> String {
    mdtrim::strip_markers(markdown).replace("](assets/", "](../assets/")
}

fn pages_re() -> &'static Regex {
    static RE: std::sync::OnceLock<Regex> = std::sync::OnceLock::new();
    RE.get_or_init(|| Regex::new(r"^\d+(-\d+)?(,\d+(-\d+)?)*\z").expect("pages"))
}

/// `--pages` well formed (spaces ignored); Python's `\d` takes any Unicode digit.
fn pages_ok(spec: &str) -> bool {
    pages_re().is_match(&spec.replace(' ', ""))
}

// ---------------------------------------------------------------- inputs

/// `glob.has_magic`.
fn has_magic(text: &str) -> bool {
    text.contains(['*', '?', '['])
}

/// `fnmatch` of one name (case-insensitive on Windows).
fn fnmatch_re(pattern: &str) -> Option<Regex> {
    let chars: Vec<char> = pattern.chars().collect();
    let mut re = String::from(if cfg!(windows) { "(?is)^" } else { "(?s)^" });
    let mut i = 0;
    while i < chars.len() {
        match chars[i] {
            '*' => re.push_str(".*"),
            '?' => re.push('.'),
            '[' => {
                let mut j = i + 1;
                if j < chars.len() && chars[j] == '!' {
                    j += 1;
                }
                if j < chars.len() && chars[j] == ']' {
                    j += 1;
                }
                while j < chars.len() && chars[j] != ']' {
                    j += 1;
                }
                if j >= chars.len() {
                    re.push_str(r"\[");
                } else {
                    let inner: String = chars[i + 1..j].iter().collect();
                    let (neg, inner) = match inner.strip_prefix('!') {
                        Some(rest) => (true, rest.to_string()),
                        None => (false, inner),
                    };
                    let escaped: String = inner
                        .chars()
                        .map(|c| {
                            if matches!(c, '\\' | '[' | ']' | '^' | '&' | '~') {
                                format!("\\{c}")
                            } else {
                                c.to_string()
                            }
                        })
                        .collect();
                    re.push('[');
                    if neg {
                        re.push('^');
                    }
                    re.push_str(&escaped);
                    re.push(']');
                    i = j;
                }
            }
            c => re.push_str(&regex::escape(&c.to_string())),
        }
        i += 1;
    }
    re.push('$');
    Regex::new(&re).ok()
}

/// `glob.glob(pattern)` (not recursive; names starting with `.` only for a pattern that does).
pub fn glob(pattern: &Path) -> Vec<PathBuf> {
    let mut bases = vec![PathBuf::new()];
    for c in pattern.components() {
        let part = c.as_os_str().to_string_lossy().into_owned();
        let magic = matches!(c, Component::Normal(_)) && has_magic(&part);
        if !magic {
            bases = bases.into_iter().map(|b| b.join(c.as_os_str())).collect();
            continue;
        }
        let Some(re) = fnmatch_re(&part) else { return Vec::new() };
        let mut next = Vec::new();
        for base in bases {
            let dir = if base.as_os_str().is_empty() { PathBuf::from(".") } else { base.clone() };
            let Ok(entries) = std::fs::read_dir(&dir) else { continue };
            for e in entries.flatten() {
                let name = e.file_name().to_string_lossy().into_owned();
                if name.starts_with('.') && !part.starts_with('.') {
                    continue;
                }
                if re.is_match(&name) {
                    next.push(base.join(&name));
                }
            }
        }
        bases = next;
    }
    bases.into_iter().filter(|p| p.exists() || p.symlink_metadata().is_ok()).collect()
}

/// (PDF paths, [(argument, reason)]) from files, wildcard patterns and folders: a folder gives the
/// *.pdf files directly inside it, a pattern the .pdf files it matches (both sorted); anything
/// else is taken as a file and checked later. A PDF named twice is kept once.
pub fn expand_inputs(inputs: &[String]) -> (Vec<PathBuf>, Vec<(String, String)>) {
    let (mut pdfs, mut failures, mut seen) = (Vec::new(), Vec::new(), std::collections::HashSet::new());
    for text in inputs {
        let path = expanduser(text);
        let found: Vec<PathBuf> = if path.is_dir() {
            let mut found: Vec<PathBuf> = std::fs::read_dir(&path)
                .map(|it| it.flatten().map(|e| e.path()).filter(|p| p.is_file() && is_pdf_name(p)).collect())
                .unwrap_or_default();
            found.sort_by_key(|p| sort_key(p));
            if found.is_empty() {
                let kept = !glob(&path.join("*").join(ORIGINALS).join("*.pdf")).is_empty();
                let hint = if kept {
                    format!(
                        "; its papers are already converted, re-run them with \"{}\"",
                        path.join("*").join(ORIGINALS).join("*.pdf").display()
                    )
                } else {
                    String::new()
                };
                failures.push((text.clone(), format!("No PDF in folder {}{hint}", path.display())));
            }
            found
        } else if !path.exists() && has_magic(text) {
            let mut found: Vec<PathBuf> = glob(&path).into_iter().filter(|p| p.is_file() && is_pdf_name(p)).collect();
            found.sort_by_key(|p| sort_key(p));
            if found.is_empty() {
                failures.push((text.clone(), format!("No PDF matches {text}")));
            }
            found
        } else {
            vec![path]
        };
        for pdf in found {
            if seen.insert(sort_key(&resolve(&pdf))) {
                pdfs.push(pdf);
            }
        }
    }
    (pdfs, failures)
}

// ---------------------------------------------------------------- pre-flight

/// Refuse an empty, oversized or non-PDF file before it is uploaded.
pub fn check_pdf(pdf: &Path) -> Result<(), String> {
    let size = std::fs::metadata(pdf).map_err(|e| io_text(&e))?.len();
    if size == 0 {
        return Err(format!("The PDF is empty: {}", pdf.display()));
    }
    if size > PDF_MAX_BYTES {
        return Err(format!(
            "The PDF is {}; Mistral accepts at most {}. Split it or use --pages on a smaller copy.",
            human_size(size),
            human_size(PDF_MAX_BYTES)
        ));
    }
    let mut head = Vec::with_capacity(1024);
    use std::io::Read;
    std::fs::File::open(pdf).and_then(|f| f.take(1024).read_to_end(&mut head)).map_err(|e| io_text(&e))?;
    if !head.windows(5).any(|w| w == b"%PDF-") {
        return Err(format!("Not a PDF (no %PDF header): {}", pdf.display()));
    }
    Ok(())
}

/// Write and remove a probe as deep as the deepest output path in each folder, so that a
/// path-length, permission or sync-client problem shows up before the OCR is paid for.
pub fn check_writable(folders: &[PathBuf], name_len: usize, ui: &mut Ui) -> Result<(), String> {
    for folder in folders {
        if !folder.is_dir() {
            return Err(format!("Output parent folder does not exist: {}", folder.display()));
        }
        let mut name = format!(".merlit-ocr-probe-{}", stamp());
        while name.chars().count() < name_len + 32 {
            name.push('x');
        }
        let probe = folder.join(name);
        let target = probe.join("assets").join(format!("{}.lite.md", "x".repeat(name_len)));
        let result =
            std::fs::create_dir_all(target.parent().expect("parent")).and_then(|()| std::fs::write(&target, b"probe"));
        let _ = std::fs::remove_dir_all(&probe); // only the probe created just above
        if let Err(e) = result {
            return Err(format!(
                "Cannot write the output in {} ({}). Use -o with a shorter or writable folder.",
                folder.display(),
                io_text(&e)
            ));
        }
    }
    ui.ok("Output folder is writable");
    Ok(())
}

// ---------------------------------------------------------------- the OCR call

/// Why a conversion stopped.
enum Stop {
    Failed(String),
    Duplicate(Duplicate),
}

impl From<String> for Stop {
    fn from(s: String) -> Stop {
        Stop::Failed(s)
    }
}

/// One OCR request on an uploaded file.
fn request_ocr(
    client: &mut dyn Mistral,
    file_id: &str,
    model: &str,
    pages: Option<&Pages>,
    ui: &mut Ui,
) -> Result<Value, String> {
    ui.status(&format!("Running OCR ({model})… this can take a minute"));
    let data = client.ocr(file_id, model, pages)?;
    let n = data.get("pages").and_then(Value::as_arr).map_or(0, Vec::len);
    ui.ok(&format!("OCR done: {n} page(s)"));
    Ok(data)
}

/// Upload the PDF, run the OCR, delete the upload; the response. With `guard` (the page count):
/// OCR the first pages, run the duplicate check, then OCR the remaining pages and join the two.
fn run_ocr(
    client: &mut dyn Mistral,
    pdf: &Path,
    model: &str,
    pages: Option<String>,
    ui: &mut Ui,
    guard: Option<(usize, &Path)>,
    biblio: &mut dyn Biblio,
) -> Result<Value, Stop> {
    let name = name_of(pdf);
    ui.status(&format!("Uploading {name} to Mistral…"));
    let data = std::fs::read(pdf).map_err(|e| io_text(&e))?;
    let file_id = client.upload(&name, &data).map_err(|e| api_error(e, "Upload to Mistral"))?;
    ui.ok(&format!("Uploaded {name} ({})", human_size(data.len() as u64)));
    let result = (|| -> Result<Value, Stop> {
        let Some((total, out)) = guard else {
            return Ok(request_ocr(client, &file_id, model, pages.map(Pages::Spec).as_ref(), ui)?);
        };
        let first: Vec<usize> = (0..PROBE_PAGES.min(total)).collect();
        let data = request_ocr(client, &file_id, model, Some(&Pages::List(first.clone())), ui)?;
        guard::check(out, &data, biblio).map_err(Stop::Duplicate)?;
        ui.ok("No duplicate in the base from the first pages");
        if total > first.len() {
            let rest = request_ocr(client, &file_id, model, Some(&Pages::List((first.len()..total).collect())), ui)?;
            return Ok(mistral::merge_responses(&data, &rest));
        }
        Ok(data)
    })();
    if client.delete(&file_id).is_err() {
        ui.warn(&format!("Could not delete the uploaded file {file_id} from Mistral; remove it in Mistral Studio."));
    }
    result
}

// ---------------------------------------------------------------- conversion

/// The core conversion, its warnings shown.
fn convert(doc: &Value, ui: &mut Ui) -> Result<Conversion, String> {
    convert_serde(&doc.to_serde(), ui)
}

fn convert_serde(doc: &serde_json::Value, ui: &mut Ui) -> Result<Conversion, String> {
    let conv = lite::convert(doc)?;
    for w in &conv.warnings {
        ui.warn(w);
    }
    Ok(conv)
}

/// A file of the output: text or bytes.
enum Content {
    Text(String),
    Bytes(Vec<u8>),
}

impl Content {
    fn bytes(&self) -> &[u8] {
        match self {
            Content::Text(t) => t.as_bytes(),
            Content::Bytes(b) => b,
        }
    }
}

/// Where the Markdown goes, relative to DIR.
fn markdown_paths(stem: &str, lite: bool) -> Vec<String> {
    if lite {
        vec![format!("{stem}.lite.md"), format!("{ORIGINALS}/{stem}.md")]
    } else {
        vec![format!("{stem}.md")]
    }
}

/// Write the files into a staging folder, back up an existing `out`, then swap. The backup, if any.
fn write_tree(out: &Path, files: &[(String, Content)], force: bool, ui: &mut Ui) -> Result<Option<PathBuf>, String> {
    let staging = out.with_file_name(format!(".{}.partial-{}", name_of(out), stamp()));
    let result = (|| -> Result<Option<PathBuf>, String> {
        for (rel, content) in files {
            let target = join_rel(&staging, rel);
            std::fs::create_dir_all(target.parent().expect("parent")).map_err(|e| io_text(&e))?;
            std::fs::write(&target, content.bytes()).map_err(|e| io_text(&e))?;
        }
        let mut backup = None;
        if out.exists() {
            if !force {
                return Err(format!("Output exists: {}. Pass --force to back it up and rewrite.", out.display()));
            }
            let b = backup_path(out);
            rename(out, &b).map_err(|e| io_text(&e))?;
            ui.ok(&format!("Backed up: {} -> {}", out.display(), name_of(&b)));
            backup = Some(b);
        }
        rename(&staging, out).map_err(|e| io_text(&e))?;
        Ok(backup)
    })();
    if result.is_err() {
        // only the staging folder made by this run is removed; user files are never touched
        let _ = std::fs::remove_dir_all(&staging);
    }
    let backup = result?;
    for (rel, _) in files {
        ui.ok(&format!("Wrote: {}", join_rel(out, rel).display()));
    }
    Ok(backup)
}

/// Bring a conversion made before not_to_use/ to that layout, without any API call. False when
/// already tidy.
fn tidy(pdf: &Path, out: &Path, ui: &mut Ui, dry_run: bool) -> bool {
    let kept = out.join(ORIGINALS);
    let out_name = name_of(out);
    let full = kept.join(format!("{out_name}.md"));
    let mut moves: Vec<(PathBuf, PathBuf)> = Vec::new();
    if pdf.is_file() && pdf.parent() != Some(kept.as_path()) {
        moves.push((pdf.to_path_buf(), kept.join(name_of(pdf))));
    }
    let root_full = out.join(format!("{out_name}.md"));
    if root_full.is_file() && out.join(format!("{out_name}.lite.md")).is_file() {
        moves.push((root_full, full.clone()));
    }
    // the full Markdown as it will be once moved: read it where it is now
    let text_at =
        moves.iter().find(|(_, dst)| *dst == full && !dst.exists()).map_or(full.clone(), |(src, _)| src.clone());
    let text = if text_at.is_file() {
        std::fs::read_to_string(&text_at).ok().map(|t| pytext::universal_newlines(&t))
    } else {
        None
    };
    let relink = text.as_ref().is_some_and(|t| from_originals(t) != *t);
    if moves.is_empty() && !relink {
        return false;
    }
    ui.done(
        dry_run,
        &format!(
            "Already converted: {}. {} it to the {ORIGINALS}/ layout (no API call).",
            out.display(),
            if dry_run { "Would tidy" } else { "Tidying" }
        ),
    );
    for (src, dst) in &moves {
        if dst.exists() {
            ui.warn(&format!("{} already exists; {} is left where it is.", dst.display(), src.display()));
        } else if dry_run {
            ui.plan(&format!("Would move: {} -> {}", src.display(), dst.display()));
        } else {
            match std::fs::create_dir_all(&kept).and_then(|()| move_file(src, dst)) {
                Ok(()) => ui.ok(&format!("Moved: {} -> {}", src.display(), dst.display())),
                Err(e) => {
                    ui.warn(&format!("Could not move {} ({}); it stays where it is.", src.display(), io_text(&e)))
                }
            }
        }
    }
    if relink && dry_run {
        ui.plan(&format!("Would fix links: {} (assets/ -> ../assets/)", full.display()));
    } else if relink && full.is_file() {
        let fixed = std::fs::read_to_string(&full).map(|t| from_originals(&pytext::universal_newlines(&t)));
        match fixed.and_then(|t| write_atomic(&full, t.as_bytes())) {
            Ok(()) => ui.ok(&format!("Fixed links: {} (assets/ -> ../assets/)", full.display())),
            Err(e) => ui.warn(&format!("Could not fix the links of {} ({})", full.display(), io_text(&e))),
        }
    }
    true
}

/// (stem, output folder, new PDF path or None) from the paper's year and title. The original names
/// are kept when renaming is off, the PDF is missing, the title or year is unknown, or the new
/// output folder is taken.
fn choose_name(
    pdf: &Path,
    out: &Path,
    args: &Args,
    doc: &Value,
    ui: &mut Ui,
    biblio: &mut dyn Biblio,
) -> (String, PathBuf, Option<PathBuf>) {
    let keep = (stem_of(pdf), out.to_path_buf(), None);
    if args.no_rename || !pdf.is_file() {
        return keep;
    }
    let identity = paper_identity(doc, !args.dry_run, biblio);
    for w in biblio.drain_warnings() {
        ui.warn(&w);
    }
    let Some((title, year, author)) = identity else {
        ui.warn(&format!("Title or year not found on the first page; kept the name {}.", name_of(pdf)));
        return keep;
    };
    let stem = paper_stem(&title, year, author.as_deref(), args.keywords.max(0) as usize);
    if stem.is_empty() || stem == stem_of(pdf) {
        return keep;
    }
    let new_out = out.with_file_name(&stem); // the output folder always follows the paper's name
    let new_pdf = new_out.join(ORIGINALS).join(format!("{stem}.pdf"));
    if new_out != out && new_out.exists() && !same_file(&new_out, out) && (!args.force || !new_out.is_dir()) {
        let tail = if new_out.is_dir() { " (pass --force to replace it)." } else { "." };
        ui.warn(&format!("{} already exists; kept the name {}{tail}", new_out.display(), name_of(pdf)));
        return keep;
    }
    (stem, new_out, Some(new_pdf))
}

/// Convert an OCR response, name the paper and write the output (or preview it with --dry-run).
fn finish(
    pdf: &Path,
    out: &Path,
    args: &Args,
    ui: &mut Ui,
    doc: &Value,
    raw: &str,
    services: &mut dyn Services,
) -> Result<String, String> {
    let conv = convert(doc, ui)?;
    let old_out = out.to_path_buf();
    let (stem, out, new_pdf) = choose_name(pdf, out, args, doc, ui, services.biblio());
    let target = out.join(ORIGINALS).join(format!("{stem}.pdf")); // where the PDF ends, renamed or not
    let mut named = if pdf.is_file() { target.clone() } else { pdf.to_path_buf() };
    ui.done(
        args.dry_run,
        &format!(
            "{}: {stem}{}",
            if args.dry_run { "Would name" } else { "Name" },
            if new_pdf.is_some() { "" } else { " (unchanged)" }
        ),
    );
    let resolved = if args.dry_run {
        None
    } else {
        bib::resolve(&conv, ui, !args.no_resolve, services.biblio(), Duration::from_millis(100))
    };
    let lite_text = mdtrim::trim(&conv.markdown).text;
    let mut files: Vec<(String, Content)> = Vec::new();
    if args.write_lite() {
        files.push((format!("{stem}.lite.md"), Content::Text(lite_text.clone())));
        files.push((format!("{ORIGINALS}/{stem}.md"), Content::Text(from_originals(&conv.markdown))));
    } else {
        files.push((format!("{stem}.md"), Content::Text(conv.markdown.clone())));
    }
    for (name, blob) in &conv.images {
        files.push((format!("assets/{name}"), Content::Bytes(blob.clone())));
    }
    if !conv.references.is_empty() {
        let dois = resolved.as_ref().map(|r| r.dois.as_slice()).unwrap_or_default();
        files.push((
            "assets/references.md".into(),
            Content::Text(bib::references_markdown(&conv, dois, &name_of(&named))),
        ));
    }
    if let Some(r) = &resolved {
        files.push(("assets/references.bib".into(), Content::Text(r.bib.clone())));
    }
    files.push(("assets/ocr.json".into(), Content::Text(raw.to_string())));
    // with --force, the old output folder is replaced by the renamed one: back it up too
    let retire = (out != old_out && old_out.exists() && !same_file(&old_out, &out)).then(|| old_out.clone());

    if args.dry_run {
        if !conv.references.is_empty() && !args.no_resolve {
            ui.plan(&format!("Would look {} references up on Crossref", conv.references.len()));
            files.push(("assets/references.bib".into(), Content::Text(String::new())));
        }
        if out.exists() {
            ui.plan(&if args.force {
                format!("Would back up: {} -> {}", out.display(), name_of(&backup_path(&out)))
            } else {
                format!("Would refuse: {} exists (pass --force)", out.display())
            });
        }
        for (rel, _) in &files {
            ui.plan(&format!("Would write: {}", join_rel(&out, rel).display()));
        }
        if let Some(retire) = &retire {
            ui.plan(&if args.force {
                format!("Would back up: {} -> {}", retire.display(), name_of(&backup_path(retire)))
            } else {
                format!("Would refuse: {} exists (pass --force)", retire.display())
            });
        }
        if pdf.is_file() {
            let backed_up = pdf.starts_with(&old_out) || pdf.starts_with(&out);
            ui.plan(&format!(
                "Would move: {}{} -> {}",
                pdf.display(),
                if backed_up { " (from the backup)" } else { "" },
                target.display()
            ));
        }
        return Ok(format!("would be {stem}"));
    }

    let mut replaced = vec![(out.clone(), write_tree(&out, &files, args.force, ui)?)];
    if let Some(retire) = &retire {
        let backup = backup_path(retire);
        rename(retire, &backup).map_err(|e| io_text(&e))?;
        ui.ok(&format!("Backed up: {} -> {}", retire.display(), name_of(&backup)));
        replaced.push((retire.clone(), Some(backup)));
    }
    let mut source = pdf.to_path_buf();
    for (folder, backup) in &replaced {
        // a PDF inside a replaced DIR is now in its backup
        if let (Some(backup), Ok(rest)) = (backup, pdf.strip_prefix(folder)) {
            source = backup.join(rest);
        }
    }
    if source.is_file() {
        let parent = target.parent().expect("parent").to_path_buf();
        let created = !parent.exists();
        let moved =
            (if created { std::fs::create_dir(&parent) } else { Ok(()) }).and_then(|()| move_file(&source, &target));
        match moved {
            Ok(()) => ui.ok(&format!("Moved: {} -> {}", source.display(), target.display())),
            Err(e) => {
                named = pdf.to_path_buf();
                if created {
                    let _ = std::fs::remove_dir(&parent); // only the empty folder made just above
                }
                ui.warn(&format!(
                    "Could not move {} to {} ({}); it stays in {} and the output is written as {stem}.",
                    name_of(&source),
                    target.display(),
                    io_text(&e),
                    source.parent().unwrap_or(Path::new("")).display()
                ));
            }
        }
    }
    let references = format!(
        "{}{}",
        conv.references.len(),
        if conv.numbered || conv.references.is_empty() { "" } else { " (unnumbered)" }
    );
    let bibtex = if args.no_resolve {
        "skipped (--no-resolve)".to_string()
    } else if let Some(r) = &resolved {
        format!("{}/{} resolved on Crossref", r.counts.0, r.counts.1)
    } else {
        "—".to_string()
    };
    let mut rows: Vec<(String, String)> = vec![
        ("Pages".into(), conv.pages.to_string()),
        ("Figures".into(), conv.images.len().to_string()),
        ("Tables".into(), conv.tables.to_string()),
        ("References".into(), references),
        ("Citations linked".into(), conv.citations.to_string()),
        ("BibTeX".into(), bibtex),
        (format!("{stem}.md"), human_size(conv.markdown.len() as u64)),
    ];
    if args.write_lite() {
        let (full, short) = (conv.markdown.chars().count() as i64, lite_text.chars().count() as i64);
        let saved = (100 * (full - short)).div_euclid(full.max(1));
        rows.push((format!("{stem}.lite.md"), format!("{} ({saved}% smaller)", human_size(lite_text.len() as u64))));
    }
    if !ui.warnings.is_empty() {
        rows.push(("Warnings".into(), ui.warnings.len().to_string()));
    }
    ui.summary(&format!("Converted {} -> {}", name_of(&named), out.display()), &rows);
    Ok(format!("{} -> {}", name_of(&named), out.display()))
}

/// The paper folder of an SI PDF: its folder, or the parent of its not_to_use/.
fn si_folder(pdf: &Path) -> PathBuf {
    let parent = pdf.parent().unwrap_or(Path::new(""));
    if name_of(parent) == ORIGINALS {
        parent.parent().unwrap_or(Path::new("")).to_path_buf()
    } else {
        parent.to_path_buf()
    }
}

/// The run of one PDF: the Mistral client (made once per batch) and the paid response's copy.
struct Run<'s> {
    services: &'s mut dyn Services,
    client: Option<Result<Box<dyn Mistral>, String>>,
    cache: Option<PathBuf>,
}

impl Run<'_> {
    /// The Mistral client; its key check is made once per batch.
    fn client(&mut self, ui: &mut Ui) -> Result<&mut Box<dyn Mistral>, String> {
        if self.client.is_none() {
            self.client = Some(self.services.connect(ui));
        }
        match self.client.as_mut().expect("set above") {
            Ok(c) => Ok(c),
            Err(e) => Err(e.clone()),
        }
    }

    /// OCR a PDF with the batch's client; the response and its JSON text, saved in `folder` at once.
    fn ocr(
        &mut self,
        pdf: &Path,
        args: &Args,
        ui: &mut Ui,
        guard: Option<(usize, &Path)>,
        folder: &Path,
    ) -> Result<(Value, String), Stop> {
        let mut client = match self.client(ui) {
            Ok(_) => self.client.take().expect("set").expect("ok"),
            Err(e) => return Err(Stop::Failed(e)),
        };
        let guard = match guard {
            Some((_, out)) => match self.services.page_count(pdf) {
                Ok(total) => Some((total, out)),
                Err(reason) => {
                    ui.warn(&format!("Duplicate check before the full OCR skipped: {reason}."));
                    None
                }
            },
            None => None,
        };
        let result = run_ocr(client.as_mut(), pdf, &args.model, args.pages_spec(), ui, guard, self.services.biblio());
        self.client = Some(Ok(client));
        let doc = result?;
        let raw = doc.dumps_indent();
        let cache = folder.join(format!("{}.ocr-{}.json", stem_of(pdf), stamp()));
        std::fs::write(&cache, raw.as_bytes()).map_err(|e| io_text(&e))?;
        self.cache = Some(cache);
        Ok((doc, raw))
    }
}

/// Read a saved OCR response.
fn load_response(args: &Args, default: PathBuf, ui: &mut Ui) -> Result<(Value, String), String> {
    let source = match args.from_json.as_deref() {
        Some(p) if !p.is_empty() => resolve(&expanduser(p)),
        _ => default,
    };
    let loaded = std::fs::read_to_string(&source).map_err(|e| io_text(&e)).and_then(|raw| {
        let raw = pytext::universal_newlines(&raw);
        Value::parse(&raw).map(|doc| (doc, raw))
    });
    match loaded {
        Ok(found) => {
            ui.ok(&format!("Loaded saved OCR response: {}", source.display()));
            Ok(found)
        }
        Err(e) => Err(format!("Cannot read OCR response {}: {e}", source.display())),
    }
}

/// Convert an SI PDF into its paper's folder. (status, detail, exit code)
fn convert_si(pdf: &Path, args: &Args, ui: &mut Ui, run: &mut Run) -> Result<(&'static str, String, u8), Stop> {
    let out = si_folder(pdf);
    let stem = name_of(&out);
    let (lite_rel, ocr_rel, kept_rel) =
        (format!("{stem}.si.lite.md"), "assets/ocr.si.json".to_string(), format!("{ORIGINALS}/{stem}.si.pdf"));
    if !out.join(format!("{stem}.lite.md")).is_file() {
        return Err(format!(
            "--si needs the PDF inside an existing paper folder holding {stem}.lite.md; {} has none.",
            out.display()
        )
        .into());
    }
    if args.output.is_some() || args.pages.as_deref().is_some_and(|p| !p.is_empty() && !pages_ok(p)) {
        return Err("--si takes no -o, and --pages must look like 0-5 or 0,2-4.".to_string().into());
    }
    if args.from_json.is_none() && !args.force && join_rel(&out, &ocr_rel).is_file() {
        ui.ok(&format!(
            "SI already converted: {} exists. Nothing to do (--force redoes the OCR, --from-json --force rebuilds for free).",
            join_rel(&out, &ocr_rel).display()
        ));
        return Ok(("already done", String::new(), 0));
    }
    if args.from_json.is_some() && !args.force && out.join(&lite_rel).exists() && !args.dry_run {
        return Err(format!("{} exists. Pass --force to rewrite the SI files.", out.join(&lite_rel).display()).into());
    }
    let (doc, raw) = if args.from_json.is_some() {
        load_response(args, join_rel(&out, &ocr_rel), ui)?
    } else {
        if !pdf.is_file() {
            return Err(format!("PDF does not exist: {}", pdf.display()).into());
        }
        if !is_pdf_name(pdf) {
            return Err(format!("Not a .pdf file: {}", pdf.display()).into());
        }
        if args.dry_run {
            ui.plan(&format!(
                "Would upload {} ({}) to Mistral and run {}{} as the SI of {stem}",
                name_of(pdf),
                human_size(std::fs::metadata(pdf).map(|m| m.len()).unwrap_or(0)),
                args.model,
                args.pages.as_deref().filter(|p| !p.is_empty()).map(|p| format!(" on pages {p}")).unwrap_or_default()
            ));
            for rel in [lite_rel.as_str(), ocr_rel.as_str(), "assets/<image> (names still free)"] {
                let p = join_rel(&out, rel);
                ui.plan(&format!("Would {}: {}", if p.exists() { "replace" } else { "write" }, p.display()));
            }
            ui.plan(&format!("Would move: {} -> {}", pdf.display(), join_rel(&out, &kept_rel).display()));
            return Ok(("previewed", String::new(), 0));
        }
        check_pdf(pdf)?;
        check_writable(std::slice::from_ref(&out), stem.chars().count() + ".si.lite.md".len(), ui)?;
        run.ocr(pdf, args, ui, None, &out)?
    };
    let conv = convert_serde(&lite::prefix_si_images(&doc.to_serde()), ui)?;
    let lite_text = mdtrim::trim(&conv.markdown).text;
    let mut files: Vec<(String, Content)> =
        vec![(lite_rel.clone(), Content::Text(lite_text.clone())), (ocr_rel.clone(), Content::Text(raw))];
    let mut taken = Vec::new();
    for (name, blob) in &conv.images {
        let existing = out.join("assets").join(name);
        if existing.exists() && std::fs::read(&existing).ok().as_ref() != Some(blob) {
            taken.push(name.clone()); // never overwrite a file that is not this SI's own
        } else {
            files.push((format!("assets/{name}"), Content::Bytes(blob.clone())));
        }
    }
    if !taken.is_empty() {
        ui.warn(&format!(
            "{} SI figure(s) not written, their names are already used: {}",
            taken.len(),
            taken.join(", ")
        ));
    }
    if args.dry_run {
        for (rel, _) in &files {
            let p = join_rel(&out, rel);
            ui.plan(&format!("Would {}: {}", if p.exists() { "replace" } else { "write" }, p.display()));
        }
        return Ok(("previewed", String::new(), 0));
    }
    for (rel, content) in &files {
        let target = join_rel(&out, rel);
        std::fs::create_dir_all(target.parent().expect("parent")).map_err(|e| io_text(&e))?;
        write_atomic(&target, content.bytes()).map_err(|e| io_text(&e))?;
        ui.ok(&format!("Wrote: {}", target.display()));
    }
    let destination = join_rel(&out, &kept_rel);
    if pdf.is_file() && pdf != destination {
        if destination.exists() {
            ui.warn(&format!("{} already exists; {} is left where it is.", destination.display(), pdf.display()));
        } else {
            std::fs::create_dir_all(destination.parent().expect("parent")).map_err(|e| io_text(&e))?;
            move_file(pdf, &destination).map_err(|e| io_text(&e))?;
            ui.ok(&format!("Moved: {} -> {}", pdf.display(), destination.display()));
        }
    }
    if let Some(cache) = run.cache.take() {
        let _ = std::fs::remove_file(cache);
    }
    if out.join("corrections.yaml").is_file() {
        ui.warn(&format!(
            "{stem} has a corrections.yaml: run `merlit build lite {stem}` so its SI corrections are applied."
        ));
    }
    ui.summary(
        &format!("Converted SI of {stem}"),
        &[
            ("Pages".into(), conv.pages.to_string()),
            ("Figures".into(), conv.images.len().to_string()),
            (lite_rel, human_size(lite_text.len() as u64)),
        ],
    );
    Ok(("converted", format!("SI -> {}", out.display()), 0))
}

/// Check, convert and write one PDF. (status, detail, exit code)
fn convert_one(pdf: &Path, args: &Args, ui: &mut Ui, run: &mut Run) -> (&'static str, String, u8) {
    ui.warnings.clear(); // each PDF's summary counts its own warnings
    run.cache = None;
    let pdf = resolve(&expanduser(&pdf.to_string_lossy()));
    let result = if args.si { convert_si(&pdf, args, ui, run) } else { convert_main(pdf.clone(), args, ui, run) };
    match result {
        Ok(done) => done,
        Err(Stop::Duplicate(found)) => {
            ui.warn(&format!(
                "Duplicate: {} is {}. Stopped after the first pages: {} page(s) billed, nothing written, the PDF is left where it is. \
                 If it is another paper or edition, run again with --allow-duplicate.",
                name_of(&pdf),
                found.message,
                found.billed
            ));
            ("duplicate", found.message, EXIT_DUPLICATE)
        }
        Err(Stop::Failed(error)) => {
            ui.error(&error);
            if let Some(cache) = &run.cache {
                let output = args.output.as_ref().map(|o| format!(" -o \"{}\"", o.display())).unwrap_or_default();
                ui.warn(&format!(
                    "The paid OCR response is saved in {}. Rebuild without a new API call:\n  merlit ocr \"{}\"{output}{} --from-json \"{}\"",
                    cache.display(),
                    pdf.display(),
                    if args.si { " --si" } else { "" },
                    cache.display()
                ));
            }
            ("failed", error, 1)
        }
    }
}

fn convert_main(mut pdf: PathBuf, args: &Args, ui: &mut Ui, run: &mut Run) -> Result<(&'static str, String, u8), Stop> {
    let stem = stem_of(&pdf);
    let parent = pdf.parent().unwrap_or(Path::new("")).to_path_buf();
    let out = if let Some(o) = &args.output {
        let parent = resolve(&expanduser(&o.to_string_lossy()));
        if parent.exists() && !parent.is_dir() {
            return Err(format!("-o is not a folder: {}", parent.display()).into());
        }
        parent.join(&stem)
    } else if name_of(&parent) == ORIGINALS && parent.parent().map(name_of).as_deref() == Some(stem.as_str()) {
        parent.parent().expect("checked").to_path_buf() // a PDF already kept in DIR/not_to_use/
    } else {
        pdf.with_extension("")
    };
    if !pdf.is_file() && out.join(ORIGINALS).join(name_of(&pdf)).is_file() {
        pdf = out.join(ORIGINALS).join(name_of(&pdf)); // named by its old place: it was moved into DIR
    }
    if args.from_json.is_none() && !pdf.is_file() {
        return Err(format!("PDF does not exist: {}", pdf.display()).into());
    }
    if args.from_json.is_none() && !is_pdf_name(&pdf) {
        return Err(format!("Not a .pdf file: {}", pdf.display()).into());
    }
    if out == pdf || (pdf.starts_with(&out) && pdf.parent() != Some(out.join(ORIGINALS).as_path())) {
        return Err(format!("Output folder would contain or replace the PDF: {}", out.display()).into());
    }
    if out.exists() && !out.is_dir() {
        return Err(format!("Output path exists and is not a folder: {}", out.display()).into());
    }
    if let Some(p) = args.pages.as_deref().filter(|p| !p.is_empty()) {
        if !pages_ok(p) {
            return Err(format!("Bad --pages value {}; use e.g. 0-5 or 0,2-4.", pytext::repr_str(p)).into());
        }
    }
    if args.from_json.is_none()
        && !args.force
        && out.is_dir()
        && ocr_json_of(&out, in_source(&out).as_deref()).is_some()
    {
        // a second run on the same PDF: at most a tidy of an older layout, nothing billed
        if tidy(&pdf, &out, ui, args.dry_run) {
            return Ok(("already done", if args.dry_run { "would tidy" } else { "tidied" }.into(), 0));
        }
        ui.ok(&format!(
            "Already converted: {}. Nothing to do (--force to redo the OCR, --from-json --force to rebuild for free).",
            out.display()
        ));
        return Ok(("already done", String::new(), 0));
    }
    if out.exists() && !args.force && !args.dry_run {
        return Err(format!("Output exists: {}. Pass --force to back it up and rewrite.", out.display()).into());
    }
    if !(1..=12).contains(&args.keywords) {
        return Err(format!("Bad --keywords value {}; use 1 to 12.", args.keywords).into());
    }
    if args.from_json.is_none() {
        check_pdf(&pdf)?;
    }
    let out_parent = out.parent().unwrap_or(Path::new("")).to_path_buf();
    if args.output.is_some() && !args.dry_run && !out_parent.exists() {
        std::fs::create_dir_all(&out_parent).map_err(|e| io_text(&e))?;
        ui.ok(&format!("Created folder: {}", out_parent.display()));
    }

    if args.from_json.is_some() {
        let (doc, raw) = load_response(args, out.join("assets").join("ocr.json"), ui)?;
        let detail = finish(&pdf, &out, args, ui, &doc, &raw, run.services)?;
        return Ok((if args.dry_run { "previewed" } else { "converted" }, detail, 0));
    }
    let is_guarded = guard::guarded(&out, args.allow_duplicate, args.pages.as_deref());
    if args.dry_run {
        ui.plan(&format!(
            "Would upload {} ({}) to Mistral and run {}{}",
            name_of(&pdf),
            human_size(std::fs::metadata(&pdf).map(|m| m.len()).unwrap_or(0)),
            args.model,
            args.pages.as_deref().filter(|p| !p.is_empty()).map(|p| format!(" on pages {p}")).unwrap_or_default()
        ));
        if is_guarded {
            ui.plan(&format!(
                "Would OCR the first {PROBE_PAGES} pages first, and stop there if the paper is already in the base"
            ));
        }
        if !args.no_resolve {
            ui.plan("Would look the references up on Crossref");
        }
        ui.plan("Would check the output folder is writable and the API key is accepted, before uploading");
        if args.no_rename {
            ui.plan(&format!("Would move: {} -> {}", pdf.display(), out.join(ORIGINALS).join(name_of(&pdf)).display()));
        } else {
            ui.plan(&format!(
                "Would move {} to {} and rename it, the output folder and the markdown to <year>_<Author>_<keywords> once the OCR gives the title",
                name_of(&pdf),
                out.join(ORIGINALS).display()
            ));
        }
        if args.output.is_some() && !out_parent.exists() {
            ui.plan(&format!("Would create folder: {}", out_parent.display()));
        }
        if out.exists() {
            ui.plan(&if args.force {
                format!("Would back up: {} -> {}", out.display(), name_of(&backup_path(&out)))
            } else {
                format!("Would refuse: {} exists (pass --force)", out.display())
            });
        }
        let mut rels = markdown_paths(&stem, args.write_lite());
        rels.extend(["assets/img-*".to_string(), "assets/references.md".to_string()]);
        if !args.no_resolve {
            rels.push("assets/references.bib".into());
        }
        rels.push("assets/ocr.json".into());
        for rel in rels {
            ui.plan(&format!("Would write: {}", join_rel(&out, &rel).display()));
        }
        return Ok(("previewed", String::new(), 0));
    }
    // the PDF leaves its folder for DIR/not_to_use/ (its folder after the not_to_use swap above)
    let mut folders = vec![out_parent.clone(), pdf.parent().unwrap_or(Path::new("")).to_path_buf()];
    folders.sort_by_key(|p| sort_key(p));
    folders.dedup_by_key(|p| sort_key(p));
    let name_len = name_of(&out).chars().count().max(stem.chars().count()).max(STEM_MAX);
    check_writable(&folders, name_len, ui)?;
    // never inside DIR: with --force, DIR is backed up before the saved copy is removed
    let cache_folder =
        if pdf.starts_with(&out) { out_parent } else { pdf.parent().unwrap_or(Path::new("")).to_path_buf() };
    let guard = is_guarded.then_some((0, out.as_path()));
    let (doc, raw) = run.ocr(&pdf, args, ui, guard, &cache_folder)?;
    let detail = finish(&pdf, &out, args, ui, &doc, &raw, run.services)?;
    if let Some(cache) = run.cache.take() {
        let _ = std::fs::remove_file(cache); // this run's own copy; the response is now in assets/ocr.json
    }
    Ok(("converted", detail, 0))
}

/// `merlit ocr`: every PDF of the arguments; the exit code.
pub fn run(args: &Args, services: &mut dyn Services, out: &mut dyn Write, err: &mut dyn Write) -> u8 {
    let mut ui = Ui::new(out, err);
    let (pdfs, failures) = expand_inputs(&args.inputs);
    let batch = pdfs.len() + failures.len() > 1;
    if args.from_json.as_deref().is_some_and(|p| !p.is_empty()) && batch {
        ui.error("--from-json PATH reads one saved response: give a single PDF, or a bare --from-json to read each output folder's assets/ocr.json.");
        return 2;
    }
    let mut run = Run { services, client: None, cache: None };
    let mut results: Vec<(String, &str, String)> = Vec::new();
    for (name, reason) in &failures {
        ui.error(reason);
        results.push((name.clone(), "failed", reason.clone()));
    }
    let mut code = if failures.is_empty() { 0 } else { 1 };
    for (i, pdf) in pdfs.iter().enumerate() {
        if batch {
            ui.header(&format!("[{}/{}] {}", i + 1, pdfs.len(), name_of(pdf)));
        }
        let (status, detail, result) = convert_one(pdf, args, &mut ui, &mut run);
        results.push((name_of(pdf), status, detail));
        if result == 1 || code == 0 {
            code = result; // a failure outranks a duplicate
        }
    }
    if batch {
        let kinds = ["converted", "previewed", "already done", "duplicate", "failed"];
        let title = kinds
            .iter()
            .map(|k| (k, results.iter().filter(|(_, s, _)| s == k).count()))
            .filter(|(k, n)| *n > 0 || **k == "converted" || **k == "failed")
            .map(|(k, n)| format!("{n} {k}"))
            .collect::<Vec<_>>()
            .join(", ");
        let rows: Vec<(String, String)> = results
            .iter()
            .map(|(name, status, detail)| {
                (name.clone(), if detail.is_empty() { status.to_string() } else { format!("{status}: {detail}") })
            })
            .collect();
        ui.summary(&format!("Batch: {title}"), &rows);
    }
    code
}

// ---------------------------------------------------------------- trim-md

/// `merlit trim-md FILE...`: `<name>_lite.md` next to each Markdown file (mistral-trim-md.py),
/// with a line of statistics each. The file is written with the platform's line ends, as the
/// script's `write_text` did.
pub fn trim_md(paths: &[PathBuf], out: &mut dyn Write) -> Result<(), String> {
    for p in paths {
        let text = std::fs::read_to_string(p).map_err(|e| format!("cannot read {}: {}", p.display(), io_text(&e)))?;
        let text = pytext::universal_newlines(&text);
        let trimmed = mdtrim::trim(&text);
        let target = p.with_file_name(format!("{}_lite.md", stem_of(p)));
        let written = if cfg!(windows) { trimmed.text.replace('\n', "\r\n") } else { trimmed.text.clone() };
        std::fs::write(&target, written).map_err(|e| format!("cannot write {}: {}", target.display(), io_text(&e)))?;
        let (n, m) = (text.chars().count() as i64, trimmed.text.chars().count() as i64);
        if n == 0 {
            return Err(format!("{} is empty", p.display()));
        }
        let saved = (100 * (n - m)).div_euclid(n);
        let name: String = name_of(p).chars().take(50).collect();
        let _ = writeln!(out, "{name}: {n} -> {m} ({saved}% smaller)");
        let cut = trimmed.cut.iter().map(|c| pytext::repr_str(c)).collect::<Vec<_>>().join(", ");
        let _ = writeln!(out, "    cut sections: [{cut}]");
        let mut removed = trimmed.removed.clone();
        removed.sort_by_key(|a| std::cmp::Reverse(a.1)); // stable: Counter.most_common keeps first-seen order on ties
        for (s, c) in removed.iter().take(8) {
            let _ = writeln!(out, "    x{c}  {}", s.chars().take(80).collect::<String>());
        }
    }
    Ok(())
}

#[cfg(test)]
pub(crate) mod tests;
