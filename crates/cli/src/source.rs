//! The [`FileSource`] of the disk: the repository under its root, for the core's readers (the
//! `literarthur` commands and the Dashboard server, which re-exports it).
//!
//! A core path (`papers/<folder>/card.md`) becomes the root joined with each `/`-separated part,
//! the same `root.join("papers").join(folder).join("card.md")` the server built before the core
//! existed, so separators, links (followed, as `Path::is_file` and `fs::read` follow them) and
//! missing folders behave as they did. Bytes are passed through untouched: a BOM, CRLF line endings
//! and invalid UTF-8 reach the core's parsers as before, which decode them as the server did
//! (lossy for cards, issues and texts; strict UTF-8 for `tags.toml` and `authors.toml`).
//!
//! Two edges differ. A file name that is not valid Unicode (on Windows, only an unpaired UTF-16
//! surrogate) is listed lossily (U+FFFD), so it cannot be read back by that name. A paper folder
//! with such a name was skipped before too; an issue file, a paper's `.lite.md` or an indexed file
//! with such a name used to be read through the listed path and is now skipped. The search
//! index's "was it removed" check (`Path::exists` before) is now `!is_file && !is_dir`, which
//! differs only for a socket or device file under the base.

use std::fs;
use std::io;
use std::path::{Path, PathBuf};

use literarthur_core::FileSource;

/// The base on disk under `root`.
#[derive(Debug, Clone, Copy)]
pub struct DiskSource<'a> {
    root: &'a Path,
    /// A Batch's source Data root: the `papers/*/assets/ocr*.json` files its Staging copy leaves out are read there.
    ocr_from: Option<&'a Path>,
}

impl<'a> DiskSource<'a> {
    pub fn new(root: &'a Path) -> DiskSource<'a> {
        DiskSource { root, ocr_from: None }
    }

    /// The same source, reading a missing `papers/*/assets/ocr*.json` from `source` (read only).
    pub fn with_ocr_from(self, source: Option<&'a Path>) -> DiskSource<'a> {
        DiskSource { ocr_from: source, ..self }
    }

    /// The disk path of the OCR response `path` in the source Data root, when there is one and `path` names one.
    fn ocr_fallback(&self, path: &str) -> Option<PathBuf> {
        let from = self.ocr_from?;
        literarthur_core::tasks::glob_match("papers/*/assets/ocr*.json", path).then(|| DiskSource::new(from).path(path))
    }

    /// The disk path of the core path `rel` (`""` is the root).
    pub fn path(&self, rel: &str) -> PathBuf {
        rel.split('/').filter(|part| !part.is_empty()).fold(self.root.to_path_buf(), |p, part| p.join(part))
    }
}

impl FileSource for DiskSource<'_> {
    fn read(&self, path: &str) -> io::Result<Vec<u8>> {
        match fs::read(self.path(path)) {
            Err(e) if e.kind() == io::ErrorKind::NotFound => match self.ocr_fallback(path) {
                Some(from) => fs::read(from),
                None => Err(e),
            },
            found => found,
        }
    }

    fn list_dir(&self, path: &str) -> io::Result<Vec<String>> {
        Ok(fs::read_dir(self.path(path))?.flatten().map(|e| e.file_name().to_string_lossy().into_owned()).collect())
    }

    fn is_file(&self, path: &str) -> bool {
        self.path(path).is_file() || self.ocr_fallback(path).is_some_and(|p| p.is_file())
    }

    fn is_dir(&self, path: &str) -> bool {
        self.path(path).is_dir()
    }
}

