//! Collections: the named groups of papers the user makes, kept in `collections.toml` of the Data
//! root (ADR 0022). A Collection is hand-picked (a list of paper folders; it can contain other
//! Collections) or a Smart collection (saved Library filters a paper must all match). It only
//! refers to papers: a folder that no longer exists stays in the file and is left out of the
//! resolved papers.
//!
//! Entry points: [`load`] and [`parse`] (strict: an invalid file is refused whole, so an edit never
//! drops what it could not read), [`Collections::dump`] (the file's text), the edits of
//! [`Collections`] (a refused one changes nothing) and the papers each entry of the Side bar shows:
//! [`Collections::papers_of`], [`Collections::not_in_any`] and [`recently_added`].

use std::collections::HashSet;
use std::fmt;
use std::io;

use serde::{Deserialize, Serialize};
use toml::{Table, Value};

use crate::papers::Paper;
use crate::source::FileSource;

pub const FILE: &str = "collections.toml";

const HEADER: &str =
    "# Collections of papers: one [[collections]] table each; those with the same parent are in this order.\n\
# Fields: id (never changes), name, parent (optional: the id of the collection it is in), and either\n\
# papers (paper folders) or filters (tag, author, year, text; a paper must match all that are set).\n\
# Merlit rewrites this file at every edit: comments are not kept.\n";

/// How many days back [`recently_added`] goes.
const RECENT_DAYS: i64 = 30;

/// The saved filters of a Smart collection; None is a filter that is not set.
#[cfg_attr(feature = "ts", derive(tsify::Tsify))]
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Filters {
    pub tag: Option<String>,
    pub author: Option<String>,
    pub year: Option<i32>,
    pub text: Option<String>,
}

impl Filters {
    /// Does the paper match every filter that is set? The same rule as the filters of the Library
    /// view: the text is looked for, ignoring case, in the key, title, folder, tags and authors.
    pub fn matches(&self, p: &Paper) -> bool {
        self.tag.as_ref().is_none_or(|t| p.tags.contains(t))
            && self.author.as_ref().is_none_or(|a| p.authors.contains(a))
            && self.year.is_none_or(|y| p.year == Some(y))
            && self.text.as_ref().is_none_or(|text| {
                let needle = text.trim().to_lowercase();
                [&p.key, &p.title, &p.folder]
                    .into_iter()
                    .chain(&p.tags)
                    .chain(&p.authors)
                    .any(|field| field.to_lowercase().contains(&needle))
            })
    }

    /// The filters trimmed, an empty one counting as not set; Err when none is set.
    fn cleaned(self) -> Result<Filters, String> {
        let clean = |v: Option<String>| v.map(|v| v.trim().to_string()).filter(|v| !v.is_empty());
        let f = Filters { tag: clean(self.tag), author: clean(self.author), year: self.year, text: clean(self.text) };
        if f == Filters::default() {
            return Err("a smart collection needs at least one filter (tag, author, year or text)".into());
        }
        Ok(f)
    }
}

/// What a Collection holds.
#[derive(Debug, Clone, PartialEq)]
pub enum Content {
    /// A hand-picked Collection: the paper folders the user added.
    Papers(Vec<String>),
    /// A Smart collection.
    Filters(Filters),
}

#[derive(Debug, Clone, PartialEq)]
pub struct Collection {
    pub id: String,
    pub name: String,
    /// The id of the hand-picked Collection it is in; None at the top level.
    pub parent: Option<String>,
    pub content: Content,
}

impl Collection {
    pub fn is_smart(&self) -> bool {
        matches!(self.content, Content::Filters(_))
    }

    /// The papers the user added to it (none for a Smart collection).
    fn own_papers(&self) -> &[String] {
        match &self.content {
            Content::Papers(p) => p,
            Content::Filters(_) => &[],
        }
    }
}

/// Why an edit was not made.
#[derive(Debug, Clone, PartialEq)]
pub enum EditError {
    /// No Collection has this id.
    Unknown(String),
    /// The reason the edit is refused.
    Refused(String),
}

impl fmt::Display for EditError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            EditError::Unknown(id) => write!(f, "no collection has the id '{id}'"),
            EditError::Refused(reason) => f.write_str(reason),
        }
    }
}

fn refused<T>(reason: String) -> Result<T, EditError> {
    Err(EditError::Refused(reason))
}

/// The folders, each one once.
fn once(papers: impl IntoIterator<Item = String>) -> Vec<String> {
    let mut seen = HashSet::new();
    papers.into_iter().filter(|p| seen.insert(p.clone())).collect()
}

/// The name an edit gives: trimmed, not empty.
fn new_name(name: &str) -> Result<String, EditError> {
    match name.trim() {
        "" => refused("a collection needs a name".into()),
        name => Ok(name.to_string()),
    }
}

/// The Collections of a valid `collections.toml`, in file order: ids are unique, and a parent is a
/// hand-picked Collection that is not inside its own child.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Collections {
    list: Vec<Collection>,
}

/// The Collections of the Data root; none when it has no `collections.toml`. Err as [`parse`], also
/// when the file cannot be read.
pub fn load(src: &dyn FileSource) -> Result<Collections, Vec<String>> {
    match src.read(FILE) {
        Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(Collections::default()),
        Err(e) => Err(vec![format!("cannot read it ({e})")]),
        Ok(bytes) => parse(&String::from_utf8(bytes).map_err(|_| vec!["not UTF-8 text".to_string()])?),
    }
}

/// The Collections of a `collections.toml` text, or every reason it is invalid, each naming the
/// Collection it is about.
pub fn parse(text: &str) -> Result<Collections, Vec<String>> {
    let doc = text.parse::<Table>().map_err(|e| vec![format!("not valid TOML ({})", e.message())])?;
    known_fields(&doc, &["collections"]).map_err(|e| vec![e])?;
    let entries = match doc.get("collections") {
        None => &[][..],
        Some(Value::Array(a)) => a,
        Some(_) => return Err(vec!["collections must be [[collections]] tables".into()]),
    };
    let (mut list, mut errors) = (vec![], vec![]);
    for (i, entry) in entries.iter().enumerate() {
        match read_collection(entry) {
            Ok(c) => list.push(c),
            Err(e) => {
                let label = ["name", "id"].iter().find_map(|f| entry.get(f)?.as_str().filter(|s| !s.trim().is_empty()));
                let label = label.map_or(format!("{} of the file", i + 1), |l| format!("'{l}'"));
                errors.push(format!("collection {label}: {e}"));
            }
        }
    }
    let collections = Collections { list };
    // with a Collection missing from the list, its children would be reported for nothing
    if errors.is_empty() {
        errors = collections.tree_errors();
    }
    if errors.is_empty() {
        Ok(collections)
    } else {
        Err(errors)
    }
}

/// Err names the fields of `table` that are not in `allowed`: an edit would lose them.
fn known_fields(table: &Table, allowed: &[&str]) -> Result<(), String> {
    let unknown: Vec<&str> = table.keys().map(String::as_str).filter(|f| !allowed.contains(f)).collect();
    if unknown.is_empty() {
        return Ok(());
    }
    Err(format!("unknown field(s) {} (allowed: {})", unknown.join(", "), allowed.join(", ")))
}

fn text_field(table: &Table, field: &str) -> Result<Option<String>, String> {
    table
        .get(field)
        .map(|v| v.as_str().map(str::to_string).ok_or_else(|| format!("{field} must be a string")))
        .transpose()
}

fn read_collection(entry: &Value) -> Result<Collection, String> {
    let table = entry.as_table().ok_or("must be a [[collections]] table")?;
    known_fields(table, &["id", "name", "parent", "papers", "filters"])?;
    let required = |field: &str| {
        text_field(table, field)?.filter(|v| !v.trim().is_empty()).ok_or_else(|| format!("it has no {field}"))
    };
    let (id, name, parent) = (required("id")?, required("name")?, text_field(table, "parent")?);
    let content = match (table.get("papers"), table.get("filters")) {
        (Some(_), Some(_)) => return Err("it has both papers and filters".into()),
        (None, None) => return Err("it has neither papers nor filters".into()),
        (Some(papers), None) => {
            let folders = papers.as_array().and_then(|a| a.iter().map(|p| p.as_str().map(str::to_string)).collect());
            Content::Papers(folders.ok_or("papers must be a list of paper folders")?)
        }
        (None, Some(filters)) => Content::Filters(read_filters(filters)?),
    };
    Ok(Collection { id, name, parent, content })
}

fn read_filters(filters: &Value) -> Result<Filters, String> {
    let table = filters.as_table().ok_or("filters must be a table")?;
    known_fields(table, &["tag", "author", "year", "text"])?;
    let year = match table.get("year") {
        None => None,
        Some(y) => Some(y.as_integer().and_then(|y| i32::try_from(y).ok()).ok_or("year must be a whole number")?),
    };
    Filters {
        tag: text_field(table, "tag")?,
        author: text_field(table, "author")?,
        year,
        text: text_field(table, "text")?,
    }
    .cleaned()
}

impl Collections {
    /// Every Collection, in file order: those with the same parent are in the order the user gave them.
    pub fn list(&self) -> &[Collection] {
        &self.list
    }

    pub fn get(&self, id: &str) -> Option<&Collection> {
        self.list.iter().find(|c| c.id == id)
    }

    /// Everything inside a Collection, at any depth, each one before what it contains.
    pub fn inside(&self, id: &str) -> Vec<&Collection> {
        let mut out = vec![];
        for child in self.list.iter().filter(|c| c.parent.as_deref() == Some(id)) {
            out.push(child);
            out.extend(self.inside(&child.id));
        }
        out
    }

    /// Is `id` the Collection `outer`, or inside it? Ends on the parent loops of an invalid file too.
    fn is_within(&self, id: &str, outer: &str) -> bool {
        let mut at = Some(id);
        for _ in 0..=self.list.len() {
            match at {
                None => return false,
                Some(a) if a == outer => return true,
                Some(a) => at = self.get(a).and_then(|c| c.parent.as_deref()),
            }
        }
        false
    }

    /// What breaks the tree: an id used twice, a parent that is missing, smart or inside its own child.
    fn tree_errors(&self) -> Vec<String> {
        let mut errors = vec![];
        for (i, c) in self.list.iter().enumerate() {
            if let Some(other) = self.list[..i].iter().find(|o| o.id == c.id) {
                errors.push(format!("collections '{}' and '{}' share the id '{}'", other.name, c.name, c.id));
            }
            let Some(parent) = &c.parent else { continue };
            let reason = match self.get(parent) {
                None => format!("its parent '{parent}' does not exist"),
                Some(p) if p.is_smart() => {
                    format!("its parent '{}' is a smart collection, which contains no other collection", p.name)
                }
                Some(_) if self.is_within(parent, &c.id) => "its parent is itself or inside it".to_string(),
                Some(_) => continue,
            };
            errors.push(format!("collection '{}': {reason}", c.name));
        }
        errors
    }

    /// The text of `collections.toml`; [`parse`] reads the same Collections back.
    pub fn dump(&self) -> String {
        if self.list.is_empty() {
            return HEADER.to_string();
        }
        let text = |s: &String| Value::String(s.clone());
        let entry = |c: &Collection| {
            let mut t = Table::new();
            t.insert("id".into(), text(&c.id));
            t.insert("name".into(), text(&c.name));
            if let Some(p) = &c.parent {
                t.insert("parent".into(), text(p));
            }
            match &c.content {
                Content::Papers(papers) => t.insert("papers".into(), Value::Array(papers.iter().map(text).collect())),
                Content::Filters(f) => {
                    let set = [
                        ("tag", f.tag.as_ref().map(text)),
                        ("author", f.author.as_ref().map(text)),
                        ("year", f.year.map(Value::from)),
                        ("text", f.text.as_ref().map(text)),
                    ];
                    t.insert(
                        "filters".into(),
                        Value::Table(set.into_iter().filter_map(|(k, v)| Some((k.to_string(), v?))).collect()),
                    )
                }
            };
            Value::Table(t)
        };
        let doc = Table::from_iter([("collections".to_string(), Value::Array(self.list.iter().map(entry).collect()))]);
        format!("{HEADER}\n{}", toml::to_string_pretty(&doc).expect("strings and integers are TOML values"))
    }

    // ---- edits: an Err has changed nothing ----

    fn index(&self, id: &str) -> Result<usize, EditError> {
        self.list.iter().position(|c| c.id == id).ok_or_else(|| EditError::Unknown(id.to_string()))
    }

    /// Err unless the Collection `id` exists and can contain others.
    fn check_parent(&self, id: &str) -> Result<(), EditError> {
        let parent = &self.list[self.index(id)?];
        if parent.is_smart() {
            return refused(format!("'{}' is a smart collection, which contains no other collection", parent.name));
        }
        Ok(())
    }

    /// Add a Collection as the last one of its parent. The caller makes its id.
    pub fn create(&mut self, new: Collection) -> Result<(), EditError> {
        if new.id.trim().is_empty() {
            return refused("a collection needs an id".into());
        }
        if let Some(c) = self.get(&new.id) {
            return refused(format!("the id '{}' is already that of the collection '{}'", c.id, c.name));
        }
        if let Some(p) = &new.parent {
            self.check_parent(p)?;
        }
        let name = new_name(&new.name)?;
        let content = match new.content {
            Content::Papers(p) => Content::Papers(once(p)),
            Content::Filters(f) => Content::Filters(f.cleaned().map_err(EditError::Refused)?),
        };
        self.list.push(Collection { id: new.id, name, parent: new.parent, content });
        Ok(())
    }

    pub fn rename(&mut self, id: &str, name: &str) -> Result<(), EditError> {
        let i = self.index(id)?;
        self.list[i].name = new_name(name)?;
        Ok(())
    }

    /// Move a Collection, with everything inside it, into `parent` (None: the top level), at
    /// `position` among the others there, counted without it from 0; past the end is last.
    pub fn move_to(&mut self, id: &str, parent: Option<&str>, position: usize) -> Result<(), EditError> {
        let i = self.index(id)?;
        if let Some(p) = parent {
            self.check_parent(p)?;
            if self.is_within(p, id) {
                let into = if p == id { "itself" } else { "a collection inside it" };
                return refused(format!("'{}' cannot be moved into {into}", self.list[i].name));
            }
        }
        let mut moved = self.list.remove(i);
        moved.parent = parent.map(str::to_string);
        let at = self
            .list
            .iter()
            .enumerate()
            .filter(|(_, c)| c.parent == moved.parent)
            .nth(position)
            .map_or(self.list.len(), |(i, _)| i);
        self.list.insert(at, moved);
        Ok(())
    }

    /// Delete a Collection and everything inside it. The papers stay in the base.
    pub fn delete(&mut self, id: &str) -> Result<(), EditError> {
        self.index(id)?;
        let mut gone: HashSet<String> = self.inside(id).into_iter().map(|c| c.id.clone()).collect();
        gone.insert(id.to_string());
        self.list.retain(|c| !gone.contains(&c.id));
        Ok(())
    }

    /// The papers of a hand-picked Collection, to edit them.
    fn papers_mut(&mut self, id: &str) -> Result<&mut Vec<String>, EditError> {
        let i = self.index(id)?;
        let Collection { name, content, .. } = &mut self.list[i];
        match content {
            Content::Papers(p) => Ok(p),
            Content::Filters(_) => refused(format!(
                "'{name}' is a smart collection: its papers follow its filters and are not added or removed by hand"
            )),
        }
    }

    /// Add papers (folders) to a hand-picked Collection; one it already holds stays where it is.
    pub fn add_papers(&mut self, id: &str, folders: &[String]) -> Result<(), EditError> {
        let papers = self.papers_mut(id)?;
        *papers = once(papers.drain(..).chain(folders.iter().cloned()));
        Ok(())
    }

    /// Remove papers (folders) from the hand-picked Collection that holds them. Refused, removing
    /// none, when it does not hold one of them itself; the Collections inside it that do are named.
    pub fn remove_papers(&mut self, id: &str, folders: &[String]) -> Result<(), EditError> {
        let held = self.papers_mut(id)?.clone();
        if let Some(folder) = folders.iter().find(|f| !held.contains(f)) {
            let holders: Vec<String> = self
                .inside(id)
                .into_iter()
                .filter(|c| c.own_papers().contains(folder))
                .map(|c| format!("'{}'", c.name))
                .collect();
            let name = &self.list[self.index(id)?].name;
            return refused(if holders.is_empty() {
                format!("the paper '{folder}' is not in '{name}'")
            } else {
                format!("the paper '{folder}' is in {}, inside '{name}': remove it there", holders.join(" and "))
            });
        }
        self.papers_mut(id)?.retain(|p| !folders.contains(p));
        Ok(())
    }

    /// Replace the filters of a Smart collection.
    pub fn set_filters(&mut self, id: &str, filters: Filters) -> Result<(), EditError> {
        let i = self.index(id)?;
        if !self.list[i].is_smart() {
            return refused(format!("'{}' is not a smart collection: it has no filters", self.list[i].name));
        }
        self.list[i].content = Content::Filters(filters.cleaned().map_err(EditError::Refused)?);
        Ok(())
    }

    // ---- the papers each entry shows: folders of `library`, the papers of the base ----

    /// The folders of a hand-picked Collection, then of every Collection inside it, once each.
    fn picked(&self, collection: &Collection) -> Vec<String> {
        once(
            std::iter::once(collection).chain(self.inside(&collection.id)).flat_map(|c| c.own_papers().iter().cloned()),
        )
    }

    /// The papers a Collection shows; None when no Collection has this id. A hand-picked one: its
    /// own, then those of every Collection inside it, once each. A Smart one: the papers that match
    /// all its filters, in `library` order, within the hand-picked papers of its parent.
    pub fn papers_of(&self, id: &str, library: &[Paper]) -> Option<Vec<String>> {
        let c = self.get(id)?;
        Some(match &c.content {
            Content::Papers(_) => {
                let known: HashSet<&str> = library.iter().map(|p| p.folder.as_str()).collect();
                self.picked(c).into_iter().filter(|f| known.contains(f.as_str())).collect()
            }
            Content::Filters(filters) => {
                let within: Option<HashSet<String>> =
                    c.parent.as_ref().and_then(|p| self.get(p)).map(|p| self.picked(p).into_iter().collect());
                folders(
                    library
                        .iter()
                        .filter(|p| filters.matches(p) && within.as_ref().is_none_or(|w| w.contains(&p.folder))),
                )
            }
        })
    }

    /// The papers that no hand-picked Collection holds, in `library` order.
    pub fn not_in_any(&self, library: &[Paper]) -> Vec<String> {
        let held: HashSet<&String> = self.list.iter().flat_map(Collection::own_papers).collect();
        folders(library.iter().filter(|p| !held.contains(&p.folder)))
    }
}

fn folders<'a>(papers: impl Iterator<Item = &'a Paper>) -> Vec<String> {
    papers.map(|p| p.folder.clone()).collect()
}

/// The papers added in the 30 days up to `today` (YYYY-MM-DD), newest first; those of one day in
/// `library` order. A paper with no valid `added:` date, or one after `today`, is left out.
pub fn recently_added(library: &[Paper], today: &str) -> Vec<String> {
    let Some(today) = day_number(today) else { return vec![] };
    let age = |p: &Paper| Some(today - day_number(p.added.as_deref()?)?).filter(|age| (0..=RECENT_DAYS).contains(age));
    let mut recent: Vec<(i64, &Paper)> = library.iter().filter_map(|p| Some((age(p)?, p))).collect();
    recent.sort_by_key(|(age, _)| *age);
    folders(recent.into_iter().map(|(_, p)| p))
}

/// The number of a YYYY-MM-DD date in a count of days; None when it is not a calendar date.
fn day_number(date: &str) -> Option<i64> {
    if !crate::check::valid_date(date) {
        return None;
    }
    let part = |r: std::ops::Range<usize>| date[r].parse::<i64>().ok();
    let (y, m, d) = (part(0..4)?, part(5..7)?, part(8..10)?);
    // a year counted from March: the leap day is its last one
    let (y, m) = if m > 2 { (y, m - 3) } else { (y - 1, m + 9) };
    Some(365 * y + y / 4 - y / 100 + y / 400 + (153 * m + 2) / 5 + d)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::MemSource;

    fn paper(folder: &str) -> Paper {
        Paper {
            folder: folder.into(),
            key: format!("K_{folder}"),
            title: "T".into(),
            year: Some(2020),
            tags: vec!["flash".into()],
            authors: vec![],
            added: None,
        }
    }

    fn strings(v: &[&str]) -> Vec<String> {
        v.iter().map(|s| s.to_string()).collect()
    }

    fn picked(id: &str, parent: Option<&str>, papers: &[&str]) -> Collection {
        Collection {
            id: id.into(),
            name: id.to_uppercase(),
            parent: parent.map(str::to_string),
            content: Content::Papers(strings(papers)),
        }
    }

    fn smart(id: &str, parent: Option<&str>, filters: Filters) -> Collection {
        Collection {
            id: id.into(),
            name: id.to_uppercase(),
            parent: parent.map(str::to_string),
            content: Content::Filters(filters),
        }
    }

    fn year(y: i32) -> Filters {
        Filters { year: Some(y), ..Filters::default() }
    }

    /// `a` (p1) holds `b` (p2, p1), which holds `c` (p3, gone); `s` is smart, inside `a`; `z` is empty.
    fn tree() -> Collections {
        let mut t = Collections::default();
        for c in [
            picked("a", None, &["p1"]),
            picked("b", Some("a"), &["p2", "p1"]),
            picked("c", Some("b"), &["p3", "gone"]),
            smart("s", Some("a"), year(2020)),
            picked("z", None, &[]),
        ] {
            t.create(c).unwrap();
        }
        t
    }

    fn ids(t: &Collections, parent: Option<&str>) -> Vec<String> {
        t.list().iter().filter(|c| c.parent.as_deref() == parent).map(|c| c.id.clone()).collect()
    }

    /// The reason the edit is refused; the Collections are as they were.
    fn refusal(t: &Collections, edit: impl Fn(&mut Collections) -> Result<(), EditError>) -> String {
        let mut edited = t.clone();
        let Err(EditError::Refused(reason)) = edit(&mut edited) else { panic!("not refused") };
        assert_eq!(&edited, t, "a refused edit changes nothing");
        reason
    }

    #[test]
    fn a_written_file_reads_back_the_same() {
        let mut t = tree();
        t.create(smart(
            "all",
            None,
            Filters {
                tag: Some("flash".into()),
                author: Some("Müller K.".into()),
                year: Some(-5),
                text: Some("a \"b\" \\ '''c'''".into()),
            },
        ))
        .unwrap();
        t.create(Collection {
            name: "line\r\nbreak \"\"\" \u{7f} = [x] # é".into(),
            ..picked("odd ]id", Some("z"), &["it's", "C:\\x"])
        })
        .unwrap();
        let text = t.dump();
        assert!(text.starts_with("# Collections") && !text.contains('\r'), "{text}");
        assert_eq!(parse(&text).as_ref(), Ok(&t), "{text}");
        assert_eq!(parse(&tree().dump().replace('\n', "\r\n")), Ok(tree()));
        let mut small = Collections::default();
        small.create(picked("a", None, &["p1", "p2"])).unwrap();
        small.create(smart("s", Some("a"), Filters { tag: Some("flash".into()), ..year(2020) })).unwrap();
        let body = "\n[[collections]]\nid = \"a\"\nname = \"A\"\npapers = [\n    \"p1\",\n    \"p2\",\n]\n\n[[collections]]\nid = \"s\"\nname = \"S\"\nparent = \"a\"\n\n[collections.filters]\ntag = \"flash\"\nyear = 2020\n";
        assert_eq!(small.dump(), format!("{HEADER}{body}"));
        assert_eq!(parse(&Collections::default().dump()), Ok(Collections::default()));
    }

    #[test]
    fn load_reads_a_missing_file_as_none_and_refuses_one_it_cannot_read() {
        assert_eq!(load(&MemSource::new()), Ok(Collections::default()));
        assert_eq!(load(&MemSource::from_iter([(FILE, tree().dump())])), Ok(tree()));
        assert_eq!(load(&MemSource::from_iter([(FILE, b"\xff")])), Err(strings(&["not UTF-8 text"])));
        // there, but not readable as a file
        assert!(load(&MemSource::from_iter([("collections.toml/x", "")])).is_err());
    }

    #[test]
    fn invalid_files_are_refused_with_every_reason() {
        let one = |body: &str| parse(&format!("[[collections]]\n{body}")).unwrap_err().join("\n");
        for (body, want) in [
            ("id = \"a\"\nname = \"A\"", "collection 'A': it has neither papers nor filters"),
            (
                "id = \"a\"\nname = \"A\"\npapers = []\nfilters = {year = 1}",
                "collection 'A': it has both papers and filters",
            ),
            ("id = \"a\"\npapers = []", "collection 'a': it has no name"),
            ("name = \"A\"\npapers = []", "collection 'A': it has no id"),
            ("papers = []", "collection 1 of the file: it has no id"),
            ("id = 3\nname = \"A\"\npapers = []", "collection 'A': id must be a string"),
            ("id = \"a\"\nname = \"A\"\npapers = [1]", "collection 'A': papers must be a list of paper folders"),
            (
                "id = \"a\"\nname = \"A\"\npapers = []\ncolour = 1",
                "collection 'A': unknown field(s) colour (allowed: id, name, parent, papers, filters)",
            ),
            (
                "id = \"a\"\nname = \"A\"\nfilters = {tags = \"x\"}",
                "collection 'A': unknown field(s) tags (allowed: tag, author, year, text)",
            ),
            ("id = \"a\"\nname = \"A\"\nfilters = {year = \"2020\"}", "collection 'A': year must be a whole number"),
            (
                "id = \"a\"\nname = \"A\"\nfilters = {tag = \" \"}",
                "collection 'A': a smart collection needs at least one filter (tag, author, year or text)",
            ),
        ] {
            assert_eq!(one(body), want, "{body}");
        }
        assert!(parse("[[collections]\n").unwrap_err()[0].starts_with("not valid TOML ("));
        assert!(parse("collections = 1\n").is_err() && parse("other = 1\n").is_err());
        // each one is named
        let two = parse("[[collections]]\nid = \"a\"\nname = \"A\"\n[[collections]]\nid = \"b\"\nname = \"B\"\n")
            .unwrap_err();
        assert_eq!(two.len(), 2, "{two:?}");
    }

    #[test]
    fn create_and_rename() {
        let mut t = tree();
        t.create(Collection { name: " New \n".into(), ..picked("n", Some("a"), &["p1", "p2", "p1"]) }).unwrap();
        assert_eq!(t.get("n"), Some(&Collection { name: "New".into(), ..picked("n", Some("a"), &["p1", "p2"]) }));
        assert_eq!(ids(&t, Some("a")), ["b", "s", "n"], "the last of its parent");
        t.rename("n", " Newer ").unwrap();
        assert_eq!(t.get("n").unwrap().name, "Newer");

        let t = tree();
        assert!(refusal(&t, |t| t.create(picked("a", None, &[]))).contains("already that of the collection 'A'"));
        assert!(refusal(&t, |t| t.create(picked("", None, &[]))).contains("needs an id"));
        assert!(refusal(&t, |t| t.create(Collection { name: " ".into(), ..picked("n", None, &[]) }))
            .contains("needs a name"));
        assert!(refusal(&t, |t| t.rename("a", "")).contains("needs a name"));
        assert!(refusal(&t, |t| t.create(smart("n", None, Filters { text: Some(" ".into()), ..Filters::default() })))
            .contains("at least one filter"));
        assert_eq!(t.clone().create(picked("n", Some("nope"), &[])), Err(EditError::Unknown("nope".into())));
        assert_eq!(t.clone().rename("nope", "x"), Err(EditError::Unknown("nope".into())));
    }

    // scenario: dashboard/Collection moves with its children
    #[test]
    fn a_collection_moves_with_everything_inside_it() {
        let mut t = tree();
        t.move_to("b", Some("z"), 0).unwrap();
        assert_eq!(
            (ids(&t, Some("z")), ids(&t, Some("b")), ids(&t, Some("a"))),
            (strings(&["b"]), strings(&["c"]), strings(&["s"]))
        );
        // the order among siblings: the position counts the others only
        for (position, want) in [(0, ["b", "a", "z"]), (1, ["a", "b", "z"]), (2, ["a", "z", "b"]), (9, ["a", "z", "b"])]
        {
            t.move_to("b", None, position).unwrap();
            assert_eq!(ids(&t, None), want, "{position}");
        }
        assert_eq!(parse(&t.dump()).as_ref(), Ok(&t));

        let t = tree();
        assert_eq!(refusal(&t, |t| t.move_to("a", Some("a"), 0)), "'A' cannot be moved into itself");
        assert_eq!(refusal(&t, |t| t.move_to("a", Some("c"), 0)), "'A' cannot be moved into a collection inside it");
        assert!(refusal(&t, |t| t.move_to("z", Some("s"), 0)).contains("'S' is a smart collection"));
        assert_eq!(t.clone().move_to("z", Some("nope"), 0), Err(EditError::Unknown("nope".into())));
    }

    #[test]
    fn delete_takes_everything_inside() {
        let mut t = tree();
        assert_eq!(t.inside("a").iter().map(|c| c.id.as_str()).collect::<Vec<_>>(), ["b", "c", "s"]);
        t.delete("a").unwrap();
        assert_eq!(t.list().iter().map(|c| c.id.as_str()).collect::<Vec<_>>(), ["z"]);
        assert_eq!(t.delete("a"), Err(EditError::Unknown("a".into())));
    }

    #[test]
    fn papers_are_added_once_each() {
        let mut t = tree();
        t.add_papers("a", &strings(&["p4", "p1", "p4"])).unwrap();
        assert_eq!(t.get("a").unwrap().own_papers(), ["p1", "p4"]);
        assert_eq!(t.get("b"), tree().get("b"), "the other collections keep it");
    }

    // scenario: dashboard/Papers are not added by hand
    #[test]
    fn a_smart_collection_takes_no_paper_and_no_collection() {
        let t = tree();
        assert!(refusal(&t, |t| t.add_papers("s", &strings(&["p1"])))
            .contains("'S' is a smart collection: its papers follow its filters"));
        assert!(refusal(&t, |t| t.remove_papers("s", &strings(&["p1"]))).contains("'S' is a smart collection"));
        assert!(refusal(&t, |t| t.create(picked("n", Some("s"), &[])))
            .contains("'S' is a smart collection, which contains no other"));
    }

    // scenario: dashboard/Paper of a child is removed in the child
    #[test]
    fn a_paper_is_removed_only_where_it_is_held() {
        let mut t = tree();
        assert_eq!(
            refusal(&t, |t| t.remove_papers("a", &strings(&["p1", "p3"]))),
            "the paper 'p3' is in 'C', inside 'A': remove it there"
        );
        assert_eq!(refusal(&t, |t| t.remove_papers("a", &strings(&["p9"]))), "the paper 'p9' is not in 'A'");
        t.remove_papers("a", &strings(&["p1"])).unwrap();
        t.remove_papers("c", &strings(&["gone"])).unwrap();
        assert!(t.get("a").unwrap().own_papers().is_empty());
        assert_eq!(t.get("b").unwrap().own_papers(), ["p2", "p1"]);
        assert_eq!(t.get("c").unwrap().own_papers(), ["p3"]);
    }

    #[test]
    fn filters_are_set_on_a_smart_collection_only() {
        let mut t = tree();
        t.set_filters("s", Filters { tag: Some("".into()), text: Some(" dose ".into()), ..Filters::default() })
            .unwrap();
        assert_eq!(
            t.get("s").unwrap().content,
            Content::Filters(Filters { text: Some("dose".into()), ..Filters::default() })
        );
        assert!(refusal(&t, |t| t.set_filters("a", year(2020))).contains("'A' is not a smart collection"));
        assert!(refusal(&t, |t| t.set_filters("s", Filters::default())).contains("at least one filter"));
    }

    // scenario: dashboard/Parent shows the papers of its children
    #[test]
    fn a_hand_picked_collection_shows_the_papers_inside_it_once() {
        let library: Vec<Paper> = ["p1", "p2", "p3", "p4"].map(paper).into();
        let t = tree();
        assert_eq!(t.papers_of("a", &library).unwrap(), ["p1", "p2", "p3"], "`gone` is no paper of the base");
        assert_eq!(t.papers_of("c", &library).unwrap(), ["p3"]);
        assert!(t.papers_of("z", &library).unwrap().is_empty());
        assert_eq!(t.papers_of("nope", &library), None);
    }

    // scenario: dashboard/Filters become a smart collection
    // scenario: dashboard/Smart collection narrows its parent
    #[test]
    fn a_smart_collection_shows_the_matching_papers_of_its_parent() {
        let mut library: Vec<Paper> = ["p1", "p2", "p3", "p4"].map(paper).into();
        library[0].year = Some(1999);
        let mut t = tree();
        // `a` holds p1 itself, p2 and p3 below it; p4 matches and is not in it
        assert_eq!(t.papers_of("s", &library).unwrap(), ["p2", "p3"]);
        // another Smart collection of the same parent adds nothing to it
        t.create(smart("wide", Some("a"), Filters { tag: Some("flash".into()), ..Filters::default() })).unwrap();
        assert_eq!(t.papers_of("s", &library).unwrap(), ["p2", "p3"]);
        assert_eq!(t.papers_of("a", &library).unwrap(), ["p1", "p2", "p3"]);
        t.move_to("s", None, 0).unwrap();
        assert_eq!(t.papers_of("s", &library).unwrap(), ["p2", "p3", "p4"]);
        // a paper that matches later appears without an edit
        library.push(paper("p5"));
        assert_eq!(t.papers_of("s", &library).unwrap(), ["p2", "p3", "p4", "p5"]);
    }

    /// The cases the Library's own filter must pass too (dashboard/web).
    #[test]
    fn the_filters_match_as_the_shared_table_says() {
        let table: serde_json::Value =
            serde_json::from_str(include_str!("../../../dashboard/web/test/fixture-extra/smart-filter-cases.json"))
                .unwrap();
        let text = |v: &serde_json::Value| v.as_str().map(str::to_string);
        let list = |v: &serde_json::Value| v.as_array().unwrap().iter().map(|s| text(s).unwrap()).collect::<Vec<_>>();
        let number = |v: &serde_json::Value| v.as_i64().map(|y| y as i32);
        let papers = table["papers"].as_array().unwrap().iter();
        let library: Vec<Paper> = papers
            .map(|p| Paper {
                folder: text(&p["folder"]).unwrap(),
                key: text(&p["key"]).unwrap(),
                title: text(&p["title"]).unwrap(),
                year: number(&p["year"]),
                tags: list(&p["tags"]),
                authors: list(&p["authors"]),
                added: text(&p["added"]),
            })
            .collect();
        let cases = table["cases"].as_array().unwrap();
        assert!(cases.len() > 10);
        for case in cases {
            let f = &case["filters"];
            let filters = Filters {
                tag: text(&f["tag"]),
                author: text(&f["author"]),
                year: number(&f["year"]),
                text: text(&f["text"]),
            };
            assert_ne!(filters, Filters::default(), "{}", case["name"]);
            assert_eq!(
                folders(library.iter().filter(|p| filters.matches(p))),
                list(&case["folders"]),
                "{}",
                case["name"]
            );
        }
    }

    // scenario: dashboard/Recently added lists the last 30 days
    #[test]
    fn recently_added_lists_the_last_30_days_newest_first() {
        let added = |folder: &str, date: &str| Paper { added: Some(date.into()), ..paper(folder) };
        let library = [
            added("old", "2024-01-31"),
            added("edge", "2024-02-01"), // 30 days before 2024-03-02: 2024 is a leap year
            added("leap", "2024-02-29"),
            added("new", "2024-03-02"),
            added("leap2", "2024-02-29"),
            added("future", "2024-03-03"),
            added("bad", "soon"),
            paper("undated"),
        ];
        assert_eq!(recently_added(&library, "2024-03-02"), ["new", "leap", "leap2", "edge"]);
        assert_eq!(recently_added(&[added("in", "2025-12-31"), added("out", "2025-12-30")], "2026-01-30"), ["in"]);
        assert!(recently_added(&library, "today").is_empty());
    }

    // scenario: dashboard/Papers in no collection are found
    #[test]
    fn papers_in_no_hand_picked_collection_are_found() {
        let library: Vec<Paper> = ["p1", "p3", "p4", "p5"].map(paper).into();
        let mut t = tree();
        assert_eq!(t.not_in_any(&library), ["p4", "p5"]);
        // a Smart collection that shows them does not count
        t.create(smart("top", None, year(2020))).unwrap();
        assert_eq!(t.papers_of("top", &library).unwrap().len(), 4);
        assert_eq!(t.not_in_any(&library), ["p4", "p5"]);
    }
}
