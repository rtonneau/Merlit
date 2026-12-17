//! The works the pane can cite, read from the Data root at each request, and the formatting of a document.
//!
//! shortcut: every card is read again for each request, as the Dashboard's Library does; keep the cards of
//! unchanged files when a base of some thousand papers makes the search slow.

use std::cmp::Reverse;
use std::path::Path;

use axum::http::StatusCode;
use merlit_cite::{Citation, CitedWork, Run, Style, Work};
use merlit_cli::open::Target;
use merlit_cli::references::{self as disk, Refused};
use merlit_core::authors::fold;
use merlit_core::document_citation::{DocumentWork, WorkDetails};
use merlit_core::references::{self, import, Known, Reference};
use merlit_core::{bib, dedup};
use serde::{Deserialize, Serialize};

use crate::service::Refusal;

/// Where the details of a work come from.
#[derive(Debug, Clone, Copy, PartialEq, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum Source {
    Paper,
    Listed,
    /// The copy the document carries: this base does not have the work.
    Document,
}

struct Entry {
    work: Work,
    known: Known,
    source: Source,
    /// The folder of a paper.
    folder: Option<String>,
    /// The paper with the DOI of this Listed reference, which takes over.
    paper: Option<usize>,
}

struct Library {
    /// The papers, then the Listed references.
    entries: Vec<Entry>,
    /// What could not be read, for the user.
    problems: Vec<String>,
}

impl Library {
    fn read(root: &Path) -> Library {
        let (cards, mut problems) = disk::cards_and_problems(root);
        let bib = std::fs::read(root.join("library.bib"))
            .map(|b| bib::parse(&String::from_utf8_lossy(&b)))
            .unwrap_or_default();
        let mut entries = Vec::new();
        for (card, known) in cards.iter().zip(references::known_papers(&cards)) {
            match Work::from_card(card, bib.get(&card.key())) {
                Ok(work) => entries.push(Entry {
                    work,
                    known,
                    source: Source::Paper,
                    folder: Some(card.folder.clone()),
                    paper: None,
                }),
                Err(why) => problems.push(why),
            }
        }
        match disk::read(root) {
            Ok(doc) => {
                let papers = entries.len();
                for r in doc.refs.list() {
                    let known = references::known_of(r);
                    let paper = entries[..papers].iter().position(|p| known.doi.is_some() && p.known.doi == known.doi);
                    entries.push(Entry { work: Work::from(r), known, source: Source::Listed, folder: None, paper });
                }
            }
            Err(why) => problems.push(unusable(&why)),
        }
        Library { entries, problems }
    }

    /// The work of the base that a citation names; `copy`: the details the document carries. The DOI decides
    /// first. A key alone does not when there is a copy: a document from another base can use it for another work.
    fn find(&self, key: &str, copy: Option<&Known>) -> Option<usize> {
        let doi = copy.and_then(|c| c.doi.as_ref());
        let found = doi.and_then(|d| self.entries.iter().position(|e| e.known.doi.as_ref() == Some(d)));
        let found = found.or_else(|| {
            self.entries
                .iter()
                .position(|e| e.work.key == key)
                .filter(|i| copy.is_none_or(|c| same_work(&self.entries[*i].known, c)))
        });
        found.map(|i| self.entries[i].paper.unwrap_or(i))
    }
}

/// The Listed references cannot be read: the reasons, for the user.
pub fn unusable(why: &[String]) -> String {
    format!("{} cannot be used ({}); fix the file by hand", references::FILE, why.join("; "))
}

/// Are two works of one key the same one? Details get corrected, so a title may differ a little; another DOI
/// with another title is another work.
fn same_work(a: &Known, b: &Known) -> bool {
    if a.doi.is_some() && b.doi.is_some() {
        return a.doi == b.doi || (a.title == b.title && !a.title.is_empty());
    }
    let start = |t: &str| t.chars().take(300).collect::<Vec<_>>();
    a.title.is_empty() || b.title.is_empty() || dedup::ratio(&start(&a.title), &start(&b.title)) >= 0.6
}

// ---- Search ----

#[derive(Debug, Serialize)]
pub struct Hits {
    pub hits: Vec<Hit>,
    /// The works found, also those beyond the limit.
    pub total: usize,
    pub problems: Vec<String>,
}

/// A work as the pane shows it: its key is all that [`format`] needs.
#[derive(Debug, Serialize)]
pub struct Hit {
    pub key: String,
    pub source: Source,
    /// Its BibTeX type.
    pub kind: String,
    /// As BibTeX joins them, with ` and `.
    pub authors: Option<String>,
    pub title: Option<String>,
    pub year: Option<String>,
    pub container: Option<String>,
    /// The details its type needs and it lacks, by their BibTeX names.
    pub missing: Vec<&'static str>,
}

impl Hit {
    fn of(work: &Work, source: Source) -> Hit {
        let text = |names: &[&str]| names.iter().find_map(|n| work.text(n));
        Hit {
            authors: text(&["author"]),
            title: text(&["title"]),
            year: text(&["year", "date"]),
            container: text(&["journal", "journaltitle", "booktitle", "publisher", "school", "institution"]),
            missing: missing(work),
            source,
            kind: work.kind.clone(),
            key: work.key.clone(),
        }
    }
}

/// The papers and Listed references that have every word of `q` in their key, authors, title or year, without
/// regard to case and accents: the one with this key first, then the newest first. A Listed reference with the
/// DOI of a paper is left out. No word, no hit.
pub fn search(root: &Path, q: &str, limit: usize) -> Hits {
    let words: Vec<String> = q.split_whitespace().map(fold).filter(|w| !w.is_empty()).collect();
    if words.is_empty() {
        return Hits { hits: Vec::new(), total: 0, problems: Vec::new() };
    }
    let library = Library::read(root);
    let mut hits: Vec<Hit> = Vec::new();
    for e in library.entries.into_iter().filter(|e| e.paper.is_none()) {
        let hit = Hit::of(&e.work, e.source);
        let fields = [Some(&hit.key), hit.authors.as_ref(), hit.title.as_ref(), hit.year.as_ref()];
        // word by word, so that no match runs over the end of one
        let have: Vec<String> = fields.into_iter().flatten().flat_map(|f| f.split_whitespace()).map(fold).collect();
        if words.iter().all(|w| have.iter().any(|h| h.contains(w))) {
            hits.push(hit);
        }
    }
    let asked = words.concat();
    hits.sort_by_cached_key(|h| (fold(&h.key) != asked, Reverse(h.year.clone()), h.key.clone()));
    let total = hits.len();
    hits.truncate(limit);
    Hits { hits, total, problems: library.problems }
}

/// What the App window shows for the work `key` of the base: a paper, also for the Listed reference with its DOI.
pub fn target(root: &Path, key: &str) -> Option<Target> {
    let library = Library::read(root);
    let e = &library.entries[library.find(key, None)?];
    Some(e.folder.clone().map_or_else(|| Target::Reference(e.work.key.clone()), Target::Paper))
}

/// [`Reference::missing`], where a BibLaTeX name stands for the BibTeX one.
pub fn missing(work: &Work) -> Vec<&'static str> {
    let fields: Vec<(&str, &str)> = work.fields.iter().map(|(n, v)| (n.as_str(), v.as_str())).collect();
    let other = |name: &'static str| match name {
        "year" => "date",
        "journal" => "journaltitle",
        "school" => "institution",
        name => name,
    };
    Reference::new(&work.key, &work.kind, &fields)
        .missing()
        .into_iter()
        .filter(|n| work.text(other(n)).is_none())
        .collect()
}

// ---- Formatting ----

/// A whole document, as the pane sends it.
#[derive(Debug, Deserialize)]
pub struct Document {
    /// The id of the style.
    pub style: String,
    /// All citations, in document order.
    pub citations: Vec<DocumentCitation>,
}

#[derive(Debug, Deserialize)]
pub struct DocumentCitation {
    /// As the document holds them; a work chosen in the pane has no copy of its details yet.
    pub items: Vec<DocumentWork>,
}

#[derive(Debug, Serialize)]
pub struct FormattedDocument {
    /// One per citation of the request, in the same order.
    pub citations: Vec<FormattedCitation>,
    pub bibliography: Vec<merlit_cite::BibliographyEntry>,
    pub hanging_indent: bool,
    /// The details used for each work cited, once: what the document has to carry now.
    pub works: Vec<UsedWork>,
    /// What of the base could not be read, for the user.
    pub problems: Vec<String>,
}

#[derive(Debug, Serialize)]
pub struct FormattedCitation {
    pub runs: Vec<Run>,
    /// One per work of the citation, in the order of the request: its key in `works`. It differs from the one
    /// asked when the base has the work under another key, or another work under that key.
    pub keys: Vec<String>,
}

#[derive(Debug, Serialize)]
pub struct UsedWork {
    pub key: String,
    #[serde(flatten)]
    pub work: WorkDetails,
    /// To show it, with where it comes from.
    pub shown: Hit,
}

struct Used {
    work: Work,
    known: Known,
    /// Its place in the library; None: from the document.
    base: Option<usize>,
}

/// Format a whole document. The details of a work are those of the base when it has the work (a paper before the
/// Listed reference with its DOI), else those the document carries. Err, with nothing formatted: a work with
/// neither, or what [`merlit_cite::format`] refuses.
pub fn format(root: &Path, style: &Style, citations: &[DocumentCitation]) -> Result<FormattedDocument, String> {
    let library = Library::read(root);
    let mut used: Vec<Used> = Vec::new();
    let mut cited: Vec<Citation> = Vec::new();
    for (n, citation) in citations.iter().enumerate() {
        let mut items = Vec::new();
        for item in &citation.items {
            let key = item.key.as_str();
            let copy = item.work.as_ref().map(|c| reference_of(key, c));
            let known = copy.as_ref().map(references::known_of);
            let base = library.find(key, known.as_ref());
            let i = match (base, known) {
                (Some(b), _) => used.iter().position(|u| u.base == Some(b)).unwrap_or_else(|| {
                    let e = &library.entries[b];
                    used.push(Used { work: e.work.clone(), known: e.known.clone(), base });
                    used.len() - 1
                }),
                (None, Some(known)) => {
                    used.iter().position(|u| u.base.is_none() && same_copy(u, key, &known)).unwrap_or_else(|| {
                        let mut copy = copy.expect("known is made from it");
                        let taken = |k: &str| {
                            library.entries.iter().any(|e| e.work.key == k) || used.iter().any(|u| u.work.key == k)
                        };
                        if !disk::valid_key(key) || taken(key) {
                            copy.key = copy.free_key(taken);
                        }
                        used.push(Used { work: Work::from(&copy), known, base });
                        used.len() - 1
                    })
                }
                (None, None) => {
                    return Err(format!(
                    "citation {} cites '{key}', which is not in this library, and the document has no details of it",
                    n + 1
                ))
                }
            };
            items.push(CitedWork {
                key: used[i].work.key.clone(),
                page: item.page.clone(),
                prefix: item.prefix.clone(),
                suffix: item.suffix.clone(),
                hide_author: item.hide_author,
            });
        }
        cited.push(Citation { items });
    }
    let works: Vec<Work> = used.iter().map(|u| u.work.clone()).collect();
    let text = merlit_cite::format(style, &works, &cited)?;
    let keys = cited.into_iter().map(|c| c.items.into_iter().map(|i| i.key).collect());
    Ok(FormattedDocument {
        citations: text.citations.into_iter().zip(keys).map(|(runs, keys)| FormattedCitation { runs, keys }).collect(),
        bibliography: text.bibliography,
        hanging_indent: text.hanging_indent,
        works: used
            .into_iter()
            .map(|u| UsedWork {
                work: WorkDetails::to_carry(&u.work.kind, &u.work.fields),
                shown: Hit::of(&u.work, u.base.map_or(Source::Document, |b| library.entries[b].source)),
                key: u.work.key,
            })
            .collect(),
        problems: library.problems,
    })
}

/// Add a work that only the document has to the Listed references, under the key [`format`] gave it, by which (or by
/// its DOI) its citations find it. The details come from the document, which anybody can have written: they are
/// checked as those the user types. Details its type needs may be missing, the References view says so. 422 with the
/// work the base has, when it is one.
pub fn add(root: &Path, key: &str, copy: &WorkDetails, accept_likely: bool) -> Result<String, Refusal> {
    const AGAIN: &str = "Click Update and try again";
    let cards = disk::cards(root);
    let refused = |why: String| Refusal::new(StatusCode::UNPROCESSABLE_ENTITY, why);
    let added = disk::update(root, None, |refs| {
        let copy = WorkDetails::to_carry(&copy.kind, &copy.fields);
        let fields = disk::fields_of(copy.fields.iter().map(|(n, v)| (n.as_str(), v.as_str()))).map_err(refused)?;
        let r = Reference {
            key: key.to_string(),
            kind: import::listed_kind(&copy.kind.to_lowercase()).to_string(),
            fields,
        };
        if r.field("title").is_none() {
            return Err(refused("the document has no title of this work".into()));
        }
        if let Some((found, why)) = disk::refused_duplicate(&cards, refs, &r, accept_likely) {
            return Err(Refusal { likely: !found.same_doi, ..refused(why) });
        }
        if !disk::valid_key(key) || disk::used_by_card(&cards, key) || refs.get(key).is_some() {
            return Err(refused(format!("another work has the key '{key}' now. {AGAIN}")));
        }
        refs.add(r).map_err(refused)
    });
    match added {
        Ok(_) => Ok(key.to_string()),
        Err(Refused::Change(no)) => Err(no),
        Err(Refused::Unreadable(why)) => Err(refused(unusable(&why))),
        Err(Refused::Stale(_)) => Err(refused(format!("{} changed. {AGAIN}", references::FILE))),
        Err(Refused::Failed(why)) => Err(Refusal { status: StatusCode::INTERNAL_SERVER_ERROR, ..refused(why) }),
    }
}

fn reference_of(key: &str, copy: &WorkDetails) -> Reference {
    let fields: Vec<(&str, &str)> = copy.fields.iter().map(|(n, v)| (n.as_str(), v.as_str())).collect();
    Reference::new(key, &copy.kind, &fields)
}

/// Is this copy (`key`, `known`) of a work that another citation of the document already brought?
fn same_copy(used: &Used, key: &str, known: &Known) -> bool {
    if known.doi.is_some() && known.doi == used.known.doi {
        return true;
    }
    let same_title = known.title == used.known.title && known.year == used.known.year;
    (key == used.known.key || key == used.work.key || (same_title && !known.title.is_empty()))
        && same_work(&used.known, known)
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::{json, Value};
    use std::path::PathBuf;

    /// A base with two papers and three Listed references, removed when the test ends.
    struct Base(PathBuf);

    impl Drop for Base {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }

    const LISTED: &str = "@book{Muller_2001,\n  author = {M{\\\"u}ller, Ann},\n  title = {Chemistry of {H2O}},\n  publisher = {Press},\n  note = {my own note},\n  file = {C:/me/h2o.pdf},\n  year = {2001},\n}\n\n\
        @article{Doe_2020x,\n  author = {Doe, J.},\n  title = {Old details of water},\n  journal = {J},\n  year = {2020},\n  doi = {https://doi.org/10.1/WATER},\n}\n\n\
        @misc{Roe_2005,\n  author = {Roe, R.},\n  title = {Pulse radiolysis handbook},\n  url = {http://x.example},\n  year = {2005},\n}\n";

    impl Base {
        fn new(name: &str) -> Base {
            let base = Base(std::env::temp_dir().join(format!("merlit-word-base-{name}-{}", std::process::id())));
            let _ = std::fs::remove_dir_all(&base.0);
            base.card("Doe_2020", "[Doe J.]", "Radiolysis of water", "2020", "10.1/water");
            base.card("Smith_2021", "[Smith A., Doe J.]", "Electron beams", "2021", "10.1/beams");
            base.file("references.bib", LISTED);
            base
        }

        fn file(&self, path: &str, text: &str) {
            let path = self.0.join(path);
            std::fs::create_dir_all(path.parent().unwrap()).unwrap();
            std::fs::write(path, text).unwrap();
        }

        fn card(&self, key: &str, authors: &str, title: &str, year: &str, doi: &str) {
            let text = format!("---\nkey: {key}\ntitle: \"{title}\"\nauthors: {authors}\nyear: {year}\njournal: \"Water J.\"\ndoi: {doi}\ntype: article\n---\n");
            self.file(&format!("papers/{key}/card.md"), &text);
        }

        fn keys(&self, q: &str) -> Vec<String> {
            search(&self.0, q, 50).hits.into_iter().map(|h| h.key).collect()
        }

        /// The document formatted in APA: the text of each citation, and the answer.
        fn apa(&self, citations: Value) -> (Vec<String>, Value) {
            let citations: Vec<DocumentCitation> = serde_json::from_value(citations).unwrap();
            let style = merlit_cite::styles::load(&merlit_cli::source::DiskSource::new(&self.0), "apa").unwrap();
            let done = format(&self.0, &style, &citations).unwrap();
            let text = |runs: &[Run]| runs.iter().map(|r| r.text.as_str()).collect::<String>();
            (done.citations.iter().map(|c| text(&c.runs)).collect(), serde_json::to_value(&done).unwrap())
        }
    }

    fn cite(key: &str, copy: Option<(&str, &str, &str, &str)>) -> Value {
        let work = copy.map(|(author, title, year, doi)| json!({ "kind": "article", "fields": { "author": author, "title": title, "year": year, "journal": "J", "doi": doi } }));
        json!({ "items": [{ "key": key, "work": work }] })
    }

    #[test]
    fn search_finds_by_author_title_year_and_key_and_a_paper_hides_its_listed_reference() {
        let base = Base::new("search");
        assert_eq!(base.keys("muller"), ["Muller_2001"], "author, without the accent");
        assert_eq!(base.keys("MÜLLER h2o"), ["Muller_2001"]);
        assert_eq!(base.keys("2005"), ["Roe_2005"]);
        assert_eq!(base.keys("smith_2021"), ["Smith_2021"]);
        assert_eq!(
            base.keys("doe"),
            ["Smith_2021", "Doe_2020"],
            "newest first, the Listed reference of the paper hidden"
        );
        assert_eq!(base.keys("old details"), [""; 0]);
        assert_eq!(base.keys("radiolysis"), ["Doe_2020", "Roe_2005"]);
        assert_eq!(base.keys("doe handbook"), [""; 0], "every word");
        assert_eq!(base.keys(" - "), [""; 0]);
        let one = search(&base.0, "radiolysis", 1);
        assert_eq!((one.hits.len(), one.total), (1, 2));
        let muller = &search(&base.0, "muller", 9).hits[0];
        assert_eq!(
            (muller.title.as_deref(), muller.authors.as_deref(), muller.source),
            (Some("Chemistry of H2O"), Some("Müller, Ann"), Source::Listed)
        );
    }

    // scenario: word-citations/Pane opens the paper in Merlit
    #[test]
    fn a_work_is_opened_as_its_paper_or_its_listed_reference() {
        let base = Base::new("target");
        base.file(
            "papers/2019_Poe_notes/card.md",
            "---\nkey: Poe_2019\ntitle: \"Notes\"\nauthors: [Poe E.]\nyear: 2019\n---\n",
        );
        let opened = |key| target(&base.0, key).map(|t| t.to_string());
        assert_eq!(opened("Poe_2019").as_deref(), Some("paper:2019_Poe_notes"));
        assert_eq!(opened("Muller_2001").as_deref(), Some("reference:Muller_2001"));
        assert_eq!(opened("Doe_2020x").as_deref(), Some("paper:Doe_2020"), "the paper with its DOI");
        for unknown in ["Nobody_1900", "", "2019_Poe_notes", "paper:Doe_2020", "../Doe_2020", "--data=x"] {
            assert_eq!(opened(unknown), None, "{unknown}");
        }
    }

    // scenario: word-citations/Missing detail is shown
    #[test]
    fn a_hit_says_which_details_its_type_needs_and_it_lacks() {
        let base = Base::new("missing");
        base.file("references.bib", "@article{Gap_2001,\n  author = {Gap, A.},\n  title = {Gaps},\n  year = {},\n}\n\n@article{Full_2002,\n  author = {Gap, A.},\n  title = {Gaps},\n  journaltitle = {J},\n  date = {2002-01},\n}\n");
        let found = search(&base.0, "gap", 9);
        let missing: Vec<_> = found.hits.iter().map(|h| (h.key.as_str(), h.missing.clone())).collect();
        assert_eq!(missing, [("Full_2002", vec![]), ("Gap_2001", vec!["journal", "year"])]);
        assert_eq!(search(&base.0, "smith", 9).hits[0].missing, [""; 0], "a paper");
    }

    #[test]
    fn the_details_for_the_document_hold_nothing_private_and_give_the_same_text() {
        let base = Base::new("private");
        let (texts, answer) = base.apa(json!([cite("Muller_2001", None)]));
        let work = &answer["works"][0];
        assert_eq!(
            work["fields"].as_object().unwrap().keys().collect::<Vec<_>>(),
            ["author", "publisher", "title", "year"]
        );
        std::fs::remove_file(base.0.join("references.bib")).unwrap();
        let (alone, from_copy) = base.apa(json!([{ "items": [{ "key": "Muller_2001", "work": work }] }]));
        assert_eq!((texts, &answer["bibliography"]), (alone, &from_copy["bibliography"]));
    }

    #[test]
    fn a_card_that_is_not_text_is_told_and_the_other_papers_are_found() {
        let base = Base::new("badcard");
        std::fs::create_dir_all(base.0.join("papers/Bad_2000")).unwrap();
        std::fs::write(base.0.join("papers/Bad_2000/card.md"), [0x2d, 0xff, 0xfe, 0x80]).unwrap();
        let found = search(&base.0, "radiolysis", 9);
        assert_eq!(found.hits.iter().map(|h| h.key.as_str()).collect::<Vec<_>>(), ["Doe_2020", "Roe_2005"]);
        assert!(found.problems.len() == 1 && found.problems[0].contains("Bad_2000"), "{:?}", found.problems);
        assert_eq!(disk::cards(&base.0).len(), 2);
    }

    #[test]
    fn a_change_of_the_files_shows_in_the_next_request() {
        let base = Base::new("changes");
        base.card("New_2022", "[New N.]", "Fresh paper", "2022", "10.1/new");
        assert_eq!(base.keys("fresh"), ["New_2022"]);
        base.file("references.bib", "@book{X_2000,\n  title = {Fresh book},\n  year = {2000},\n}\n");
        assert_eq!(base.keys("fresh"), ["New_2022", "X_2000"]);
        // a file that cannot be read is told, and the papers are still found
        base.file("references.bib", "@book{X_2000");
        let found = search(&base.0, "fresh", 9);
        assert!(found.hits.len() == 1 && found.problems[0].contains("references.bib cannot be used"), "{found:?}");
    }

    #[test]
    fn the_base_has_the_last_word_on_a_work_it_knows() {
        let base = Base::new("details");
        let old = Some(("Doe, J.", "Radiolisis of water", "2019", "10.1/WATER"));
        // the paper: by its key, by the DOI of the copy, and for its Listed reference
        let (texts, answer) = base.apa(json!([
            cite("Doe_2020", None),
            cite("Other_1", old),
            cite("Doe_2020x", None),
            cite("Roe_2005", None)
        ]));
        assert_eq!(texts, ["(Doe, 2020)", "(Doe, 2020)", "(Doe, 2020)", "(Roe, 2005)"]);
        assert_eq!(answer["citations"][1]["keys"], json!(["Doe_2020"]));
        let works = answer["works"].as_array().unwrap();
        assert_eq!(
            works
                .iter()
                .map(|w| (w["key"].as_str().unwrap(), w["shown"]["source"].as_str().unwrap()))
                .collect::<Vec<_>>(),
            [("Doe_2020", "paper"), ("Roe_2005", "listed")]
        );
        assert_eq!(works[0]["fields"]["title"], "Radiolysis of water");
        assert_eq!(answer["bibliography"].as_array().unwrap().len(), 2);
        // a Listed reference without DOI whose title was corrected
        let (_, answer) =
            base.apa(json!([cite("Roe_2005", Some(("Roe, R.", "Pulse radiolysis handbok", "2005", "")))]));
        assert_eq!(answer["works"][0]["shown"]["source"], "listed");
    }

    #[test]
    fn a_work_this_base_does_not_have_is_formatted_from_the_copy() {
        let base = Base::new("copies");
        let far = Some(("Far, F.", "Work from elsewhere", "1999", "10.9/far"));
        // the key of a paper, for another work: it gets a key of its own and the paper keeps its one
        let twin = Some(("Doe, Z.", "Something else entirely", "2020", "10.9/twin"));
        let (texts, answer) = base.apa(json!([
            cite("Far_1999", far),
            cite("Doe_2020", twin),
            cite("Doe_2020", None),
            cite("Doe_2020", twin),
            cite("Far", far)
        ]));
        assert!(
            texts[0] == "(Far, 1999)" && texts[0] == texts[4] && texts[1] == texts[3] && texts[1] != texts[2],
            "{texts:?}"
        );
        let keys: Vec<&Value> = answer["citations"].as_array().unwrap().iter().map(|c| &c["keys"][0]).collect();
        assert_eq!(keys, ["Far_1999", "Doe_2020a", "Doe_2020", "Doe_2020a", "Far_1999"]);
        assert_eq!(
            answer["works"].as_array().unwrap().iter().filter(|w| w["shown"]["source"] == "document").count(),
            2
        );

        // the answer given back, as the pane keeps it, changes nothing more; also in a base without any work
        let works = answer["works"].as_array().unwrap();
        let kept: Vec<Value> = keys
            .iter()
            .map(|k| json!({ "items": [{ "key": k, "work": works.iter().find(|w| w["key"] == **k) }] }))
            .collect();
        assert_eq!(base.apa(json!(kept)).1, answer);
        let empty = Base(std::env::temp_dir().join(format!("merlit-word-base-empty-{}", std::process::id())));
        std::fs::create_dir_all(&empty.0).unwrap();
        assert_eq!(empty.apa(json!(kept)).0, texts);
    }

    // scenario: word-citations/Opened without Merlit
    #[test]
    fn a_document_is_formatted_the_same_from_its_own_data_with_an_empty_base() {
        let base = Base::new("alone");
        let mut document = json!([
            { "items": [{ "key": "Smith_2021", "page": "3-5", "prefix": "see" }, { "key": "Muller_2001", "suffix": "and others" }] },
            { "items": [{ "key": "Doe_2020x", "hide_author": true }] },
            { "items": [{ "key": "Roe_2005" }] },
        ]);
        let (texts, answer) = base.apa(document.clone());
        // what the pane keeps in the document
        for (c, citation) in document.as_array_mut().unwrap().iter_mut().enumerate() {
            for (i, item) in citation["items"].as_array_mut().unwrap().iter_mut().enumerate() {
                let key = &answer["citations"][c]["keys"][i];
                item["key"] = key.clone();
                item["work"] = answer["works"].as_array().unwrap().iter().find(|w| w["key"] == *key).unwrap().clone();
            }
        }
        std::fs::remove_dir_all(&base.0).unwrap();
        std::fs::create_dir_all(&base.0).unwrap();
        let (alone, from_document) = base.apa(document);
        assert_eq!(alone, texts);
        assert_eq!(
            (&from_document["citations"], &from_document["bibliography"]),
            (&answer["citations"], &answer["bibliography"])
        );
        assert_eq!(from_document["bibliography"].as_array().unwrap().len(), 4);
        assert!(from_document["works"].as_array().unwrap().iter().all(|w| w["shown"]["source"] == "document"));
    }

    // scenario: word-citations/Changed details reach the document
    // scenario: reference-list/Ingested paper takes over
    #[test]
    fn corrected_details_and_then_the_paper_reach_a_document_that_cites_the_work() {
        let base = Base::new("ingested");
        let listed = |title: &str, year: &str| {
            format!("@article{{Late_2022,\n  author = {{Late, L.}},\n  title = {{{title}}},\n  journal = {{J}},\n  year = {{{year}}},\n  doi = {{10.1/late}},\n}}\n")
        };
        base.file("references.bib", &listed("Before", "2022"));
        let (_, answer) = base.apa(json!([cite("Late_2022", None)]));
        let held = json!([{ "items": [{ "key": "Late_2022", "work": answer["works"][0] }] }]);
        base.file("references.bib", &listed("Corrected", "2023"));
        let (texts, answer) = base.apa(held.clone());
        assert_eq!((texts[0].as_str(), &answer["works"][0]["shown"]["source"]), ("(Late, 2023)", &json!("listed")));
        assert!(answer["bibliography"][0].to_string().contains("Corrected"));
        // its paper is ingested, under another key
        base.card("Late_2024", "[Late L.]", "As published", "2024", "10.1/LATE");
        let (texts, answer) = base.apa(held);
        assert_eq!((texts[0].as_str(), &answer["citations"][0]["keys"][0]), ("(Late, 2024)", &json!("Late_2024")));
        assert_eq!(
            (&answer["works"][0]["shown"]["source"], &answer["works"][0]["fields"]["title"]),
            (&json!("paper"), &json!("As published"))
        );
        assert!(answer["bibliography"][0].to_string().contains("As published"));
    }

    // scenario: word-citations/Work unknown to this base
    #[test]
    fn a_work_of_the_document_is_added_once_and_then_found_under_its_key() {
        let base = Base::new("added");
        let details = |answer: &Value, i: usize| {
            let work = &answer["works"][i];
            (work["key"].as_str().unwrap().to_string(), serde_json::from_value::<WorkDetails>(work.clone()).unwrap())
        };
        // a key that a paper has, and one that is no key
        let cited = json!([
            cite("Doe_2020", Some(("Doe, Z.", "Something else entirely", "2020", ""))),
            cite("../x {", Some(("Far, F.", "Work from {\\\"e}lsewhere", "1999", "")))
        ]);
        let (texts, answer) = base.apa(cited);
        let held: Vec<Value> = (0..2)
            .map(|i| json!({ "items": [{ "key": answer["works"][i]["key"], "work": answer["works"][i] }] }))
            .collect();
        for (i, expected) in ["Doe_2020a", "Far_1999"].into_iter().enumerate() {
            let (key, mut work) = details(&answer, i);
            assert_eq!(key, expected);
            work.kind = "InProceedings".into();
            work.fields.insert("note".into(), "from the document".into());
            assert_eq!(add(&base.0, &key, &work, false).unwrap(), expected);
            let again = add(&base.0, &key, &work, true).unwrap_err();
            assert!(again.why.contains("has the key") && !again.likely, "{}", again.why);
        }
        let refs = disk::read(&base.0).unwrap().refs;
        let far = refs.get("Far_1999").unwrap();
        assert_eq!((far.kind.as_str(), far.field("note"), refs.list().len()), ("incollection", None, 5));
        let (after, answer) = base.apa(json!(held));
        assert!(
            after == texts && answer["works"].as_array().unwrap().iter().all(|w| w["shown"]["source"] == "listed"),
            "{answer}"
        );

        let work = |fields: &[(&str, &str)]| WorkDetails {
            kind: "misc".into(),
            fields: fields.iter().map(|(n, v)| (n.to_string(), v.to_string())).collect(),
        };
        let refused = |fields: &[(&str, &str)], accept: bool| add(&base.0, "New_1", &work(fields), accept).unwrap_err();
        let likely = refused(&[("title", "Work from {\\\"e}lsewhere"), ("year", "1999")], false);
        assert!(likely.likely && likely.why.contains("add it anyway"), "{}", likely.why);
        let same = refused(&[("title", "Other"), ("doi", "10.1/WATER")], true);
        assert!(!same.likely && same.why.contains("the DOI of the paper Doe_2020"), "{}", same.why);
        assert!(refused(&[("title", "a } @book{x,")], true).why.contains("braces"));
        assert!(refused(&[("year", "1999")], true).why.contains("no title"));
        assert_eq!(disk::read(&base.0).unwrap().refs.list().len(), 5, "nothing more was added");
    }

    #[test]
    fn a_work_without_details_fails_the_whole_document() {
        let base = Base::new("unknown");
        let citations: Vec<DocumentCitation> =
            serde_json::from_value(json!([cite("Doe_2020", None), cite("Nobody_1900", None)])).unwrap();
        let style = merlit_cite::styles::load(&merlit_cli::source::DiskSource::new(&base.0), "apa").unwrap();
        let why = format(&base.0, &style, &citations).unwrap_err();
        assert!(why.contains("citation 2") && why.contains("Nobody_1900"), "{why}");
    }
}
