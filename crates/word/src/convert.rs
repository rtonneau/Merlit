//! The conversion of an EndNote document as the pane asks for it ([`endnote`] does the work): first a preview, which
//! writes nothing, then, when the user confirms it, the copy. Both get the Word file itself and nothing is kept between
//! them: the id of the preview tells whether the same conversion would still be made.

use std::path::Path;

use axum::http::StatusCode;
use base64::engine::general_purpose::STANDARD;
use base64::Engine;
use merlit_cite::Work;
use merlit_cli::references::{self as disk, Refused};
use merlit_core::references::{Reference, FILE};
use serde::Serialize;

use crate::endnote::{self, Conversion, Left};
use crate::library::{missing, unusable};
use crate::service::Refusal;

/// What a conversion would do.
#[derive(Debug, Serialize)]
pub struct Preview {
    /// Stands for the file and all that is told here.
    id: String,
    #[serde(flatten)]
    report: Report,
}

#[derive(Debug, Serialize)]
struct Report {
    /// The number of citations converted.
    converted: usize,
    matched: Vec<MatchedWork>,
    to_add: Vec<NewWork>,
    left: Vec<Left>,
    asks: Vec<String>,
    list_kept: Option<String>,
    /// What of the base could not be read: a work of it may be among those to add.
    problems: Vec<String>,
}

#[derive(Debug, Serialize)]
struct MatchedWork {
    key: String,
    /// As the document has it.
    title: String,
    /// A paper of the base; else a Listed reference.
    paper: bool,
    /// Matched by its DOI; else by its title and year.
    same_doi: bool,
}

/// A work that the conversion adds to the Listed references.
#[derive(Debug, Serialize)]
struct NewWork {
    key: String,
    kind: String,
    /// Every detail that is added, by its BibTeX name, as plain text.
    fields: Vec<(String, String)>,
    /// The details its type needs and the document does not have.
    missing: Vec<&'static str>,
}

impl NewWork {
    fn of(r: &Reference) -> NewWork {
        let work = Work::from(r);
        let fields = r.fields.iter().filter_map(|(name, _)| Some((name.clone(), work.text(name)?))).collect();
        NewWork { key: r.key.clone(), kind: r.kind.clone(), fields, missing: missing(&work) }
    }
}

#[derive(Debug, Serialize)]
pub struct Copy {
    /// The converted Word file, in base64 as Word takes it.
    document: String,
}

fn refused(why: String) -> Refusal {
    Refusal::new(StatusCode::UNPROCESSABLE_ENTITY, why)
}

/// The conversion, its preview, and the version of `references.bib` it was made with.
fn made(root: &Path, file: &[u8]) -> Result<(Conversion, Preview, String), Refusal> {
    let (cards, problems) = disk::cards_and_problems(root);
    let doc = disk::read(root).map_err(|why| refused(unusable(&why)))?;
    let conversion = endnote::convert(file, &cards, &doc.refs).map_err(refused)?;
    let matched = conversion.matched.iter().map(|m| MatchedWork {
        key: m.work.key.clone(),
        title: m.title.clone(),
        paper: m.work.paper.is_some(),
        same_doi: m.work.same_doi,
    });
    let report = Report {
        converted: conversion.converted,
        matched: matched.collect(),
        to_add: conversion.to_add.iter().map(NewWork::of).collect(),
        left: conversion.left.clone(),
        asks: conversion.asks.clone(),
        list_kept: conversion.list_kept.clone(),
        problems,
    };
    let told =
        serde_json::to_string(&report).map_err(|e| Refusal::new(StatusCode::INTERNAL_SERVER_ERROR, e.to_string()))?;
    let id = disk::version_of(format!("{}{told}", disk::version_of(file)).as_bytes());
    Ok((conversion, Preview { id, report }, doc.version))
}

/// What [`confirm`] would do with this Word file. 422: why it cannot be converted.
pub fn preview(root: &Path, file: &[u8]) -> Result<Preview, Refusal> {
    made(root, file).map(|(_, preview, _)| preview)
}

/// Make the copy that the preview `id` told of and, when that worked, add its new works to the Listed references in
/// one write. 409, with nothing done: it would no longer be the same conversion.
pub fn confirm(root: &Path, file: &[u8], id: &str) -> Result<Copy, Refusal> {
    let changed =
        || Refusal::new(StatusCode::CONFLICT, "your library or the document changed since the preview".into());
    let (Conversion { document, to_add, .. }, preview, version) = made(root, file)?;
    if preview.id != id {
        return Err(changed());
    }
    if !to_add.is_empty() {
        disk::update(root, Some(&version), |refs| to_add.into_iter().try_for_each(|r| refs.add(r))).map_err(
            |e| match e {
                Refused::Stale(_) => changed(),
                Refused::Unreadable(why) => refused(unusable(&why)),
                Refused::Change(why) => refused(format!("{FILE} cannot take the works ({why}); nothing was added")),
                Refused::Failed(why) => Refusal::new(StatusCode::INTERNAL_SERVER_ERROR, why),
            },
        )?;
    }
    Ok(Copy { document: STANDARD.encode(document) })
}

#[cfg(test)]
pub mod tests {
    use super::*;
    use std::io::{Cursor, Write};
    use std::path::PathBuf;

    /// A Word file with one citation of `doe.xml` and one that cannot be read, when `unread`.
    pub fn document(unread: bool) -> Vec<u8> {
        let field = |code: &str, shown: &str| {
            let code = code.replace('&', "&amp;").replace('<', "&lt;");
            format!("<w:p><w:r><w:fldChar w:fldCharType=\"begin\"/></w:r><w:r><w:instrText> ADDIN EN.CITE {code}</w:instrText></w:r><w:r><w:fldChar w:fldCharType=\"separate\"/></w:r><w:r><w:t>{shown}</w:t></w:r><w:r><w:fldChar w:fldCharType=\"end\"/></w:r></w:p>")
        };
        let mut body = field(include_str!("../tests/data/doe.xml"), "(see Doe and Roe, 2019, p. 12-14 for details)");
        if unread {
            body += &field("<EndNote><Cite/></EndNote>", "[9]");
        }
        let mut zip = zip::ZipWriter::new(Cursor::new(Vec::new()));
        let types = "<Types xmlns=\"http://schemas.openxmlformats.org/package/2006/content-types\"><Override PartName=\"/word/document.xml\" ContentType=\"application/vnd.openxmlformats-officedocument.wordprocessingml.document.main+xml\"/></Types>";
        let text = format!("<w:document xmlns:w=\"http://schemas.openxmlformats.org/wordprocessingml/2006/main\"><w:body>{body}</w:body></w:document>");
        for (name, part) in [("[Content_Types].xml", types), ("word/document.xml", &text)] {
            zip.start_file(name, zip::write::SimpleFileOptions::default()).unwrap();
            zip.write_all(part.as_bytes()).unwrap();
        }
        zip.finish().unwrap().into_inner()
    }

    /// An empty Data root of the test.
    pub fn base(name: &str) -> PathBuf {
        let root = std::env::temp_dir().join(format!("merlit-word-convert-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        std::fs::create_dir_all(&root).unwrap();
        root
    }

    // scenario: word-citations/Preview before converting
    // scenario: word-citations/Confirmed conversion
    // scenario: word-citations/Cancelled conversion
    #[test]
    fn a_preview_writes_nothing_and_names_every_detail_that_confirming_adds() {
        let root = base("confirm");
        let file = document(true);
        let seen = preview(&root, &file).unwrap();
        let told = &seen.report;
        assert_eq!((told.converted, told.matched.len(), told.to_add.len(), told.left.len()), (1, 0, 1, 1));
        assert!(told.left[0].text == "[9]" && !told.left[0].why.is_empty(), "{:?}", told.left);
        assert!(!root.join(FILE).exists(), "a preview that is not confirmed leaves nothing");

        let copy = confirm(&root, &file, &seen.id).unwrap();
        assert!(STANDARD.decode(copy.document).unwrap().starts_with(b"PK"));
        let refs = disk::read(&root).unwrap().refs;
        let added = refs.get("Doe_2019").unwrap();
        let new = &told.to_add[0];
        assert_eq!((new.key.as_str(), new.kind.as_str(), refs.list().len()), ("Doe_2019", added.kind.as_str(), 1));
        assert_eq!(
            new.fields.iter().map(|f| &f.0).collect::<Vec<_>>(),
            added.fields.iter().map(|f| &f.0).collect::<Vec<_>>()
        );
        assert!(
            new.fields.contains(&("author".into(), "Doe, Jane and Roe, R.".into())) && new.missing.is_empty(),
            "{new:?}"
        );

        // again: the work is now in the base, and is not added a second time
        let again = preview(&root, &file).unwrap();
        let matched = &again.report.matched[0];
        assert!(
            again.report.to_add.is_empty() && matched.key == "Doe_2019" && matched.same_doi && !matched.paper,
            "{again:?}"
        );
        confirm(&root, &file, &again.id).unwrap();
        assert_eq!(disk::read(&root).unwrap().refs, refs);
        std::fs::remove_dir_all(&root).unwrap();
    }

    #[test]
    fn what_was_not_previewed_or_fails_adds_nothing() {
        let root = base("changed");
        let file = document(false);
        let id = preview(&root, &file).unwrap().id;
        // another file, and another library
        assert_eq!(confirm(&root, &document(true), &id).unwrap_err().status, StatusCode::CONFLICT);
        assert!(!root.join(FILE).exists());
        let mine = "@misc{Doe_2019,\n  title = {Another one},\n  year = {2019},\n}\n";
        std::fs::write(root.join(FILE), mine).unwrap();
        let no = confirm(&root, &file, &id).unwrap_err();
        assert!(no.status == StatusCode::CONFLICT && no.why.contains("changed since the preview"), "{}", no.why);
        // a change that the conversion does not touch is none
        let id = preview(&root, &file).unwrap().id;
        std::fs::write(root.join(FILE), format!("{mine}\n@misc{{Other_1,\n  title = {{Other}},\n}}\n")).unwrap();
        confirm(&root, &file, &id).unwrap();
        assert!(std::fs::read_to_string(root.join(FILE)).unwrap().contains("@article{Doe_2019a,"));

        std::fs::write(root.join(FILE), "@misc{").unwrap();
        for no in [confirm(&root, &file, &id).unwrap_err(), preview(&root, &file).unwrap_err()] {
            assert!(
                no.status == StatusCode::UNPROCESSABLE_ENTITY && no.why.contains("fix the file by hand"),
                "{}",
                no.why
            );
        }
        std::fs::remove_file(root.join(FILE)).unwrap();
        assert!(preview(&root, b"no document").is_err() && confirm(&root, b"no document", &id).is_err());
        assert!(!root.join(FILE).exists());
        std::fs::remove_dir_all(&root).unwrap();
    }
}
