//! How the core reads the base: a [`FileSource`].
//!
//! A path is relative to the repository root, its parts joined with `/` (`papers/<folder>/card.md`);
//! `""` is the root itself. The core builds paths only from plain names (see
//! `issues::safe_name`) and from names a [`FileSource::list_dir`] returned.
//!
//! The Dashboard server reads the disk (its `DiskSource`); [`MemSource`] is a map of paths to
//! bytes, for the tests and the WebAssembly build.

use std::collections::{BTreeMap, BTreeSet};
use std::io;

/// Read access to the files of the base.
pub trait FileSource {
    /// The bytes of the file at `path`. A missing file is an error of kind `NotFound`; any other
    /// failure keeps its own kind and message (the server shows the message of an unreadable card).
    fn read(&self, path: &str) -> io::Result<Vec<u8>>;

    /// The names of the entries (files and folders) of the folder at `path`, in no given order.
    fn list_dir(&self, path: &str) -> io::Result<Vec<String>>;

    /// Is `path` a file (following links, as `Path::is_file`)?
    fn is_file(&self, path: &str) -> bool;

    /// Is `path` a folder (following links, as `Path::is_dir`)?
    fn is_dir(&self, path: &str) -> bool;

    /// The file at `path` as text, invalid UTF-8 replaced by U+FFFD (a BOM and CRLF line endings
    /// are kept: the parsers handle them).
    fn read_text(&self, path: &str) -> io::Result<String> {
        self.read(path).map(|b| String::from_utf8_lossy(&b).into_owned())
    }

    /// The file at `path` as text when it is valid UTF-8; `None` when it is missing, unreadable
    /// or not UTF-8.
    fn read_utf8(&self, path: &str) -> Option<String> {
        self.read(path).ok().and_then(|b| String::from_utf8(b).ok())
    }
}

/// `dir/name` (`name` alone under the root).
pub(crate) fn join(dir: &str, name: &str) -> String {
    if dir.is_empty() {
        name.to_string()
    } else {
        format!("{dir}/{name}")
    }
}

/// The last part of a path: its file name.
pub(crate) fn file_name(path: &str) -> &str {
    path.rsplit('/').next().unwrap_or(path)
}

/// A base held in memory: file paths and their bytes. A folder exists when a file lies under it;
/// there are no empty folders.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct MemSource {
    files: BTreeMap<String, Vec<u8>>,
}

impl MemSource {
    pub fn new() -> MemSource {
        MemSource::default()
    }

    /// Add or replace the file at `path` (leading and trailing `/` are dropped).
    pub fn insert(&mut self, path: &str, bytes: impl Into<Vec<u8>>) -> &mut MemSource {
        self.files.insert(path.trim_matches('/').to_string(), bytes.into());
        self
    }

    /// Remove the file at `path`; true when there was one.
    pub fn remove(&mut self, path: &str) -> bool {
        self.files.remove(path.trim_matches('/')).is_some()
    }

    /// `(path, bytes)` of every file, in path order.
    pub fn files(&self) -> impl Iterator<Item = (&str, &[u8])> {
        self.files.iter().map(|(p, b)| (p.as_str(), b.as_slice()))
    }

    /// The paths under the folder `path` (all of them for the root), with that prefix removed.
    fn under<'a>(&'a self, path: &str) -> impl Iterator<Item = &'a str> + 'a {
        let prefix = if path.is_empty() { String::new() } else { format!("{path}/") };
        let n = prefix.len();
        self.files
            .range(prefix.clone()..)
            .map(|(k, _)| k.as_str())
            .take_while(move |k| k.starts_with(&prefix))
            .map(move |k| &k[n..])
    }
}

impl<P: AsRef<str>, B: Into<Vec<u8>>> FromIterator<(P, B)> for MemSource {
    fn from_iter<I: IntoIterator<Item = (P, B)>>(iter: I) -> MemSource {
        let mut m = MemSource::new();
        for (p, b) in iter {
            m.insert(p.as_ref(), b);
        }
        m
    }
}

impl FileSource for MemSource {
    fn read(&self, path: &str) -> io::Result<Vec<u8>> {
        match self.files.get(path) {
            Some(b) => Ok(b.clone()),
            None if self.is_dir(path) => {
                Err(io::Error::new(io::ErrorKind::IsADirectory, format!("{path} is a folder")))
            }
            None => Err(io::Error::new(io::ErrorKind::NotFound, format!("{path} not found"))),
        }
    }

    fn list_dir(&self, path: &str) -> io::Result<Vec<String>> {
        if self.files.contains_key(path) {
            return Err(io::Error::new(io::ErrorKind::NotADirectory, format!("{path} is a file")));
        }
        let names: BTreeSet<&str> = self.under(path).map(|rest| rest.split('/').next().unwrap_or(rest)).collect();
        if names.is_empty() && !path.is_empty() {
            return Err(io::Error::new(io::ErrorKind::NotFound, format!("{path} not found")));
        }
        Ok(names.into_iter().map(str::to_string).collect())
    }

    fn is_file(&self, path: &str) -> bool {
        self.files.contains_key(path)
    }

    fn is_dir(&self, path: &str) -> bool {
        path.is_empty() || self.under(path).next().is_some()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn base() -> MemSource {
        [
            ("papers/a/card.md", "A"),
            ("papers/a/assets/references.md", "R"),
            ("papers/a.b/card.md", "AB"),
            ("papers/ab/card.md", "X"),
            ("/notes/n.md/", "N"),
        ]
        .into_iter()
        .collect()
    }

    #[test]
    fn files_and_folders() {
        let m = base();
        assert_eq!(m.read("notes/n.md").unwrap(), b"N");
        assert_eq!(m.read_text("papers/a/card.md").unwrap(), "A");
        assert!(m.is_file("papers/a/card.md") && !m.is_dir("papers/a/card.md"));
        for dir in ["", "papers", "papers/a", "papers/a/assets", "notes"] {
            assert!(m.is_dir(dir) && !m.is_file(dir), "{dir}");
        }
        assert!(!m.is_dir("papers/a/card") && !m.is_dir("pap") && !m.is_file("papers/a/car"));
        let mut root = m.list_dir("").unwrap();
        root.sort();
        assert_eq!(root, ["notes", "papers"]);
        assert_eq!(m.list_dir("papers").unwrap(), ["a", "a.b", "ab"]);
        assert_eq!(m.list_dir("papers/a").unwrap(), ["assets", "card.md"]);
    }

    #[test]
    fn missing_paths_are_not_found() {
        let m = base();
        assert_eq!(m.read("papers/z/card.md").unwrap_err().kind(), io::ErrorKind::NotFound);
        assert_eq!(m.read("papers/a").unwrap_err().kind(), io::ErrorKind::IsADirectory);
        assert_eq!(m.list_dir("papers/z").unwrap_err().kind(), io::ErrorKind::NotFound);
        assert_eq!(m.list_dir("notes/n.md").unwrap_err().kind(), io::ErrorKind::NotADirectory);
        assert!(MemSource::new().list_dir("").unwrap().is_empty());
    }

    #[test]
    fn text_is_lossy_or_strict() {
        let mut m = MemSource::new();
        m.insert("a.md", b"\xef\xbb\xbfok\r\n\xff".to_vec());
        assert_eq!(m.read_text("a.md").unwrap(), "\u{feff}ok\r\n\u{fffd}");
        assert_eq!(m.read_utf8("a.md"), None);
        m.insert("b.md", "\u{feff}é\r\n");
        assert_eq!(m.read_utf8("b.md").as_deref(), Some("\u{feff}é\r\n"));
        assert!(m.remove("b.md") && !m.remove("b.md"));
        assert_eq!(m.read_utf8("b.md"), None);
    }

    #[test]
    fn join_and_file_name() {
        assert_eq!(join("", "papers"), "papers");
        assert_eq!(join("papers", "a"), "papers/a");
        assert_eq!(file_name("papers/a/x.lite.md"), "x.lite.md");
        assert_eq!(file_name("x"), "x");
    }
}
