//! The server's [`FileSource`]: the repository on disk, under its root.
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
}

impl<'a> DiskSource<'a> {
    pub fn new(root: &'a Path) -> DiskSource<'a> {
        DiskSource { root }
    }

    /// The disk path of the core path `rel` (`""` is the root).
    pub fn path(&self, rel: &str) -> PathBuf {
        rel.split('/').filter(|part| !part.is_empty()).fold(self.root.to_path_buf(), |p, part| p.join(part))
    }
}

impl FileSource for DiskSource<'_> {
    fn read(&self, path: &str) -> io::Result<Vec<u8>> {
        fs::read(self.path(path))
    }

    fn list_dir(&self, path: &str) -> io::Result<Vec<String>> {
        Ok(fs::read_dir(self.path(path))?.flatten().map(|e| e.file_name().to_string_lossy().into_owned()).collect())
    }

    fn is_file(&self, path: &str) -> bool {
        self.path(path).is_file()
    }

    fn is_dir(&self, path: &str) -> bool {
        self.path(path).is_dir()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use literarthur_core::{authors, issues, papers, search, tags, MemSource};
    use serde_json::{json, Value};

    fn tmp(name: &str) -> PathBuf {
        let p = std::env::temp_dir().join(format!("disksource-{name}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&p);
        fs::create_dir_all(&p).unwrap();
        p
    }

    #[test]
    fn reads_lists_and_reports_missing_files_as_the_disk_does() {
        let root = tmp("basic");
        fs::create_dir_all(root.join("papers/a/assets")).unwrap();
        fs::write(root.join("papers/a/card.md"), b"\xef\xbb\xbf---\r\nkey: A\r\n---\r\n\xff").unwrap();
        fs::write(root.join("papers/loose.pdf"), b"%PDF").unwrap();
        let src = DiskSource::new(&root);
        assert_eq!(src.path("papers/a/card.md"), root.join("papers").join("a").join("card.md"));
        assert_eq!(src.path(""), root);
        // bytes untouched: BOM, CRLF and invalid UTF-8 reach the parsers
        assert_eq!(src.read("papers/a/card.md").unwrap(), b"\xef\xbb\xbf---\r\nkey: A\r\n---\r\n\xff");
        assert_eq!(src.read_text("papers/a/card.md").unwrap(), "\u{feff}---\r\nkey: A\r\n---\r\n\u{fffd}");
        assert_eq!(src.read_utf8("papers/a/card.md"), None);
        assert_eq!(src.read("papers/b/card.md").unwrap_err().kind(), io::ErrorKind::NotFound);
        assert_eq!(src.list_dir("nope").unwrap_err().kind(), io::ErrorKind::NotFound);
        let mut names = src.list_dir("papers").unwrap();
        names.sort();
        assert_eq!(names, ["a", "loose.pdf"]);
        assert!(src.is_dir("") && src.is_dir("papers/a") && !src.is_dir("papers/loose.pdf"));
        assert!(src.is_file("papers/loose.pdf") && !src.is_file("papers/a") && !src.is_file("papers/none"));
        let _ = fs::remove_dir_all(&root);
    }

    /// Every file under `dir`, as a memory base.
    fn load(dir: &Path) -> MemSource {
        fn walk(dir: &Path, rel: &str, out: &mut MemSource) {
            for e in fs::read_dir(dir).unwrap().flatten() {
                let name = e.file_name().to_string_lossy().into_owned();
                let r = if rel.is_empty() { name } else { format!("{rel}/{name}") };
                if e.path().is_dir() {
                    walk(&e.path(), &r, out);
                } else {
                    out.insert(&r, fs::read(e.path()).unwrap());
                }
            }
        }
        let mut m = MemSource::new();
        walk(dir, "", &mut m);
        m
    }

    /// The answers of every read the server makes, from one source, as JSON; `folders` are the
    /// paper folders asked for.
    fn answers(src: &dyn FileSource, folders: &[String]) -> Value {
        let lib = papers::scan(src);
        let paper = |f: &str| {
            let detail = match papers::detail(src, f) {
                None => json!(null),
                Some(Ok(d)) => json!(d),
                Some(Err(e)) => json!({ "error": e }),
            };
            let pages: Vec<Value> = (0..6)
                .flat_map(|p| [false, true].map(|si| json!(papers::page(src, f, si, p))))
                .collect();
            let texts = [false, true].map(|si| json!(papers::full_text(src, f, si)));
            json!({ "folder": f, "detail": detail, "pages": pages, "texts": texts, "lite": papers::lite_path(src, f) })
        };
        let list = issues::list(src);
        let mut ids: Vec<String> = list.issues.iter().map(|i| i.id.clone()).collect();
        ids.extend(["README", "nope", ".."].map(String::from));
        let issue = |id: &str| {
            let got = issues::get(src, id).map(|i| {
                let ctx = issues::context(src, &i);
                json!({ "issue": i, "context": ctx })
            });
            json!({ "id": id, "exists": issues::exists(src, id), "file": issues::issue_file(src, id), "got": got })
        };
        let index = search::SearchIndex::build(src);
        let queries = ["mylar", "2 µm", "synthetic", "page 2", "e aq", "zebra", "needle", "@Mathauthor", ""];
        json!({
            "library": lib,
            "papers": folders.iter().map(|f| paper(f)).collect::<Vec<_>>(),
            "issues": list,
            "issue": ids.iter().map(|i| issue(i)).collect::<Vec<_>>(),
            "tags": tags::list(src),
            "authors": authors::list(src),
            "search": queries.iter().map(|q| index.search(q, 500)).collect::<Vec<_>>(),
            "indexed": index.file_count(),
        })
    }

    /// The golden corpus (tests/fixture + web/test/fixture-extra) read from disk and from memory:
    /// the core answers the same, so the wasm build (a memory source) answers as the server does.
    #[test]
    fn memory_and_disk_sources_give_the_same_answers() {
        let root = crate::golden::corpus();
        let mut folders: Vec<String> = DiskSource::new(&root).list_dir("papers").unwrap();
        folders.sort();
        folders.extend(["nope", "..", ".hiddenpaper", ""].map(String::from));
        let disk = answers(&DiskSource::new(&root), &folders);
        let memory = answers(&load(&root), &folders);
        let _ = fs::remove_dir_all(&root);
        assert!(disk["library"]["papers"].as_array().unwrap().len() > 3, "{disk}");
        assert!(disk["issues"]["issues"].as_array().unwrap().len() > 3);
        assert!(disk["search"][0]["total"].as_u64().unwrap() > 0);
        for (k, v) in disk.as_object().unwrap() {
            assert_eq!(&memory[k], v, "{k} differs");
        }
    }
}
