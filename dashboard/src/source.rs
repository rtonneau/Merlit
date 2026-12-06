//! The server's [`FileSource`](literarthur_core::FileSource), [`DiskSource`]: the repository on disk, under its root. It lives
//! in the CLI library (`literarthur_cli::source`), which the `literarthur` commands share; this
//! module re-exports it and keeps the tests that compare it with the memory source.

pub use literarthur_cli::source::DiskSource;

#[cfg(test)]
mod tests {
    use std::fs;
    use std::io;
    use std::path::{Path, PathBuf};

    use super::*;
    use literarthur_core::FileSource;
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
