//! Document citations: what Merlit keeps in a Word document for each citation, so that the document is complete
//! without Merlit. A citation is a Word field of type `ADDIN` whose code starts with [`DocumentField::Citation`],
//! whose result is the visible text and whose data is a [`DocumentCitation`] as JSON.
//!
//! This is the one definition of the format; the pane reads it through the generated TypeScript
//! (`dashboard/src/dto.rs`). A change that an older Merlit cannot read raises [`VERSION`]: a Merlit leaves the data of
//! a newer version as it is.

use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};

/// The version of the format this Merlit writes, and the newest it reads.
pub const VERSION: u32 = 1;

/// The fields Merlit puts in a document, by the first word of their code after `ADDIN`.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(tsify::Tsify))]
pub enum DocumentField {
    #[serde(rename = "MERLIT.CITE")]
    Citation,
}

/// The data of one citation.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(tsify::Tsify))]
pub struct DocumentCitation {
    /// [`VERSION`] of the Merlit that wrote it.
    #[cfg_attr(feature = "ts", tsify(type = "1"))]
    pub version: u32,
    /// The visible text as Merlit wrote it: another text in the document was changed by hand.
    pub text: String,
    /// What the style made of the whole text, such as superscript. Any other formatting of the whole text is the
    /// user's and stays when the citation is written again.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub look: Vec<Look>,
    /// What of `look` the text had from the user already: it stays when the style no longer asks for it.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub user_look: Vec<Look>,
    /// The text changed by hand that the user chose to keep: it is not asked about again and not written over.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub kept: Option<String>,
    /// At least one.
    pub items: Vec<DocumentWork>,
}

/// A formatting of text that a style asks for.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(tsify::Tsify))]
#[serde(rename_all = "snake_case")]
pub enum Look {
    Italic,
    Bold,
    Superscript,
    SmallCaps,
}

/// A work inside a citation.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(tsify::Tsify))]
pub struct DocumentWork {
    pub key: String,
    /// The page or pages, without `p.`
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub page: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub prefix: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub suffix: Option<String>,
    #[serde(default)]
    pub hide_author: bool,
    /// The copy of its details. Always there in a document; only a work just chosen in the pane has none yet.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub work: Option<WorkDetails>,
}

/// The details of a work that a document carries.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(tsify::Tsify))]
pub struct WorkDetails {
    /// Its BibTeX type, lower case.
    pub kind: String,
    /// BibTeX text without the outer braces.
    pub fields: BTreeMap<String, String>,
}

/// The details a document carries: those a citation style can show. The reader of a document gets them, so the
/// user's own (`note`, `file`, `keywords`, `abstract`, ...) stay out.
const FIELDS: [&str; 26] = [
    "address",
    "author",
    "booktitle",
    "date",
    "doi",
    "edition",
    "editor",
    "howpublished",
    "institution",
    "isbn",
    "issn",
    "issue",
    "journal",
    "journaltitle",
    "location",
    "month",
    "number",
    "organization",
    "pages",
    "publisher",
    "school",
    "series",
    "title",
    "type",
    "volume",
    "year",
];

impl WorkDetails {
    /// What of these details goes into a document: see [`FIELDS`], and a `url` of the web, not of a local file.
    pub fn to_carry(kind: &str, fields: &BTreeMap<String, String>) -> WorkDetails {
        let shown = |name: &str, value: &str| {
            let value = value.to_lowercase();
            FIELDS.contains(&name) && !value.contains("file:")
                || name == "url"
                    && ["http://", "https://"].iter().any(|s| value.trim_start_matches("\\url{").starts_with(s))
        };
        let fields = fields.iter().filter(|(n, v)| shown(n, v)).map(|(n, v)| (n.clone(), v.clone())).collect();
        WorkDetails { kind: kind.to_string(), fields }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn the_data_of_a_citation_is_read_back_as_written() {
        // what documents hold: a change here needs a new version
        let data = json!({ "version": 1, "text": "(see Doe, 2020, p. 3)", "look": ["small_caps", "italic"], "user_look": ["italic"], "kept": "(Doe)", "items": [
            { "key": "Doe_2020", "page": "3", "prefix": "see", "hide_author": false, "work": { "kind": "article", "fields": { "author": "Doe, J.", "year": "2020" } } },
        ] });
        let read: DocumentCitation = serde_json::from_value(data.clone()).unwrap();
        assert_eq!((read.version, read.items[0].page.as_deref(), &read.items[0].suffix), (VERSION, Some("3"), &None));
        assert_eq!(serde_json::to_value(&read).unwrap(), data);
        let plain = json!({ "version": 1, "text": "1", "items": [] });
        assert_eq!(
            serde_json::to_value(serde_json::from_value::<DocumentCitation>(plain.clone()).unwrap()).unwrap(),
            plain
        );
        assert_eq!(serde_json::to_value(DocumentField::Citation).unwrap(), json!("MERLIT.CITE"));
    }

    #[test]
    fn a_document_carries_no_private_detail() {
        let kept = |fields: &[(&str, &str)]| {
            let fields = fields.iter().map(|(n, v)| (n.to_string(), v.to_string())).collect();
            WorkDetails::to_carry("misc", &fields).fields.into_keys().collect::<Vec<_>>()
        };
        assert_eq!(
            kept(&[
                ("title", "T"),
                ("note", "ask Ann"),
                ("file", "C:/me/x.pdf"),
                ("keywords", "k"),
                ("abstract", "a"),
                ("owner", "me")
            ]),
            ["title"]
        );
        for local in ["file:///C:/me/x.pdf", "C:\\me\\x.pdf", "\\url{file://server/x}"] {
            assert_eq!(kept(&[("url", local)]), [""; 0], "{local}");
        }
        assert_eq!(kept(&[("url", "\\url{https://x.example/a}")]), ["url"]);
        assert_eq!(kept(&[("url", "http://x.example"), ("howpublished", "FILE:///C:/x")]), ["url"]);
    }
}
