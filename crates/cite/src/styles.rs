//! The Citation styles: those that come with Merlit and the CSL files the user keeps in `styles/` of the Data
//! root.
//!
//! A CSL file comes from anywhere, so [`Style::parse`] checks it before the CSL processor runs it: its size, how
//! deep it nests, macros that call themselves or multiply without end. What passes is tried on a small document.

use std::collections::{BTreeMap, HashMap};

use hayagriva::archive::ArchivedStyle;
use hayagriva::citationberg::{
    self, Collapse, DisambiguationRule, IndependentStyle, LayoutRenderingElement, StyleClass,
};
use hayagriva::CitationItem;
use merlit_core::source::FileSource;
use quick_xml::events::Event;
use serde::Serialize;

use crate::{adjust, format, render, Citation, CitedWork, Work};

/// The folder of the Data root that holds the user's CSL files.
pub const DIR: &str = "styles";

/// The bundled styles: the id a document names, the name shown, the style, its authors.
const BUNDLED: [(&str, &str, ArchivedStyle, &str); 10] = [
    ("vancouver", "Vancouver (NLM)", ArchivedStyle::NlmCitationSequence, "Michael Berkowitz, Andrew Dunning"),
    ("ieee", "IEEE", ArchivedStyle::InstituteOfElectricalAndElectronicsEngineers, "Michael Berkowitz"),
    ("apa", "APA 7th edition", ArchivedStyle::AmericanPsychologicalAssociation, "Brenton M. Wiernik, Andrew Dunning"),
    ("chicago-author-date", "Chicago 18th edition (author-date)", ArchivedStyle::ChicagoAuthorDate, "Andrew Dunning"),
    ("harvard", "Harvard (Cite Them Right)", ArchivedStyle::HarvardCiteThemRight, "Patrick O'Brien"),
    ("elsevier-numeric", "Elsevier (numeric, with titles)", ArchivedStyle::ElsevierWithTitles, "Richard Karnesky"),
    ("elsevier-harvard", "Elsevier (Harvard, with titles)", ArchivedStyle::ElsevierHarvard, "David Kaplan"),
    ("nature", "Nature", ArchivedStyle::Nature, "Michael Berkowitz"),
    ("acs", "ACS (American Chemical Society)", ArchivedStyle::AmericanChemicalSociety, "Julian Onions"),
    ("springer-basic", "Springer Basic (numeric, brackets)", ArchivedStyle::SpringerBasic, "Charles Parnot"),
];

/// A style as a list shows it.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct StyleInfo {
    /// What a document names: a short name, or the file name (`my-journal.csl`) of a user's style.
    pub id: String,
    pub name: String,
    /// Who made it and under which licence.
    pub credit: String,
    pub bundled: bool,
}

/// A style that can be used.
#[derive(Debug, Clone)]
pub struct Style {
    pub info: StyleInfo,
    pub(crate) csl: IndependentStyle,
    /// The text around and between the cites, which the processor is not given: see `format`.
    pub(crate) around: Around,
}

#[derive(Debug, Clone, Default)]
pub(crate) struct Around {
    pub prefix: String,
    pub suffix: String,
    /// Consecutive numbers become a range.
    pub ranges: bool,
    /// Works of one author stand together.
    pub group: Option<Group>,
    /// The delimiter after a range or a group, when it is not the one of the layout.
    pub after: Option<String>,
    /// No given name is written in full.
    pub initials: bool,
    /// Initials and `Jr` have no point.
    pub without_points: bool,
    /// The style itself writes a space before a colon or a semicolon.
    pub spaced: bool,
    /// For a style that tells apart works that look alike in a citation.
    pub alike: Option<Alike>,
}

#[derive(Debug, Clone)]
pub(crate) struct Group {
    /// The names are written once.
    pub collapse: bool,
    pub delimiter: String,
    /// The year is written once too, `2020a, b`, with this between the letters.
    /// shortcut: `year-suffix-ranged` is written without ranges, add them when a user's style needs `2020a–c`
    pub letters: Option<String>,
}

/// How a style tells apart works whose names and year are the same in a citation.
#[derive(Debug, Clone)]
pub(crate) struct Alike {
    /// The style as it is; the one of [`Style`] adds year suffixes only.
    pub csl: IndependentStyle,
    /// What follows an initial: `. `; None: given names are shown in full.
    pub initials: Option<String>,
    /// Persons of one surname are told apart wherever they are cited, not only where two citations look alike.
    pub persons: Option<Persons>,
}

#[derive(Debug, Clone, Copy)]
pub(crate) struct Persons {
    /// Each author, not the first one of a work only.
    pub every: bool,
    /// With the full given name where the initials are the same.
    pub full: bool,
}

/// A CSL file larger than this is none: the largest of the official styles is under 200 KB.
pub const SIZE_MAX: usize = 2_000_000;
/// How deep the elements of a style may nest, the macros it calls included.
const DEPTH_MAX: usize = 400;
/// How much work one entry may be, see [`Weight::cost`].
const COST_MAX: u64 = 400_000; // the most an official style takes is 273 000

impl Style {
    /// Runs in [`guarded`].
    fn new(info: StyleInfo, mut csl: IndependentStyle) -> Style {
        let layout = &mut csl.citation.layout;
        let mut around = Around {
            prefix: layout.prefix.take().unwrap_or_default(),
            suffix: layout.suffix.take().unwrap_or_default(),
            ..Around::default()
        };
        let c = &mut csl.citation;
        around.after = c.after_collapse_delimiter.take();
        let (collapse, delimiter) = (c.collapse.take(), c.cite_group_delimiter.take());
        around.ranges = collapse == Some(Collapse::CitationNumber);
        if !around.ranges && (collapse.is_some() || delimiter.is_some()) {
            let delimiter = delimiter.unwrap_or_else(|| ", ".into());
            let letters = matches!(collapse, Some(Collapse::YearSuffix | Collapse::YearSuffixRanged));
            let letters = letters.then(|| c.year_suffix_delimiter.clone().unwrap_or_else(|| delimiter.clone()));
            around.group = Some(Group { collapse: collapse.is_some(), delimiter, letters });
        }
        let written = format!("{:?}{:?}{:?}", csl.macros, csl.citation.layout, csl.bibliography);
        around.spaced = written.contains("\" :") || written.contains("\" ;");
        adjust::style(&mut csl);
        let c = &mut csl.citation;
        let alike = c.disambiguate_add_names || c.disambiguate_add_givenname || c.disambiguate_add_year_suffix;
        // shortcut: a style that shortens the names after the first citation is left to the processor, which gives
        // the year suffixes in the order of the citations; handle it here when a user's style needs it
        let shortens = c.name_options.et_al_subsequent_min.or(csl.settings.options.et_al_subsequent_min).is_some();
        if alike && !shortens && csl.settings.class == StyleClass::InText {
            let persons = match std::mem::take(&mut c.givenname_disambiguation_rule) {
                DisambiguationRule::ByCite => None,
                _ if !c.disambiguate_add_givenname => None,
                rule => Some(Persons { every: rule.allows_multiple_names(), full: rule.allows_full_first_names() }),
            };
            let mut own = csl.clone();
            let initials = adjust::initials_of_citations(&mut own);
            around.alike = Some(Alike { csl: own, initials, persons });
            csl.citation.disambiguate_add_names = false;
            csl.citation.disambiguate_add_givenname = false;
        }
        let style = Style { info, csl, around };
        let (initials, without_points) = style.given_names();
        Style { around: Around { initials, without_points, ..style.around }, ..style }
    }

    /// How the bibliography writes given names, found by trying: never in full, and without a point after an initial.
    fn given_names(&self) -> (bool, bool) {
        let fields = [
            ("author", "Qq, Ŵxyz and Zz, Ŵxyz"),
            ("editor", "Qq, Ŵxyz"),
            ("title", "t"),
            ("journal", "t"),
            ("booktitle", "t"),
            ("year", "2020"),
            ("url", "t"),
        ];
        let fields: BTreeMap<String, String> = fields.iter().map(|(n, v)| (n.to_string(), v.to_string())).collect();
        let kinds = ["article", "book", "incollection", "phdthesis", "techreport", "misc"];
        let items: Vec<_> = kinds
            .iter()
            .map(|k| Work { key: k.to_string(), kind: k.to_string(), fields: fields.clone() }.csl(false))
            .collect();
        let rendered = render(&self.csl, vec![items.iter().map(CitationItem::with_entry).collect()]);
        let text: String =
            rendered.bibliography.iter().flat_map(|b| &b.items).map(|i| format!("{:#} ", i.content)).collect();
        let initials = text.contains('Ŵ') && !text.contains("Ŵxyz");
        // the last name of a list may be followed by the point of the style
        (initials, initials && text.split('Ŵ').skip(1).any(|after| !after.starts_with('.')))
    }

    /// The style of a CSL file named `file`, or why it cannot be used.
    pub fn parse(file: &str, bytes: &[u8]) -> Result<Style, String> {
        guarded(|| Style::read(file, bytes))
    }

    fn read(file: &str, bytes: &[u8]) -> Result<Style, String> {
        if bytes.len() > SIZE_MAX {
            return Err("the file is too large for a CSL style".into());
        }
        let text = std::str::from_utf8(bytes).map_err(|_| "the file is not UTF-8 text".to_string())?;
        let text = text.trim_start_matches('\u{feff}');
        scan(text)?;
        let csl =
            match citationberg::Style::from_xml(text).map_err(|e| format!("the file is not a valid CSL style: {e}"))? {
                citationberg::Style::Independent(csl) => csl,
                citationberg::Style::Dependent(_) => return Err("the style only refers to another one".into()),
            };
        let name = Some(csl.info.title.value.trim()).filter(|n| !n.is_empty()).unwrap_or(file).to_string();
        let authors: Vec<&str> = csl.info.authors.iter().map(|a| a.name.trim()).collect();
        let rights = csl.info.rights.as_ref().map(|r| r.license.as_deref().unwrap_or(&r.name).trim().to_string());
        let credit = [Some(authors.join(", ")), rights]
            .into_iter()
            .flatten()
            .filter(|p| !p.is_empty())
            .collect::<Vec<_>>()
            .join("; ");
        let style = Style::new(StyleInfo { id: file.to_string(), name, credit, bundled: false }, csl);
        let fields = [
            ("author", "Doe, Jane"),
            ("title", "A title"),
            ("journal", "A journal"),
            ("year", "2020"),
            ("volume", "1"),
            ("pages", "1--9"),
        ];
        let work = |key: &str| Work {
            key: key.into(),
            kind: "article".into(),
            fields: fields.iter().map(|(n, v)| (n.to_string(), v.to_string())).collect(),
        };
        let item = |key: &str| CitedWork { key: key.into(), page: Some("3".into()), ..CitedWork::default() };
        let tried = format(
            &style,
            &[work("a"), work("b")],
            &[Citation { items: vec![item("a"), item("b")] }, Citation { items: vec![item("a")] }],
        )?;
        if tried.citations.iter().any(|c| c.iter().all(|r| r.text.trim().is_empty())) {
            return Err("the style writes no citation".into());
        }
        Ok(style)
    }
}

/// The bundled styles, in the order a list shows them.
pub fn bundled() -> Vec<StyleInfo> {
    BUNDLED
        .iter()
        .map(|(id, name, csl, authors)| StyleInfo {
            id: id.to_string(),
            name: name.to_string(),
            credit: format!(
                "{authors}; {}; CC BY-SA 3.0, https://creativecommons.org/licenses/by-sa/3.0/",
                csl.csl_id()
            ),
            bundled: true,
        })
        .collect()
}

/// The styles to choose from, and `(file, why)` of each file of `styles/` that cannot be used.
pub fn list(src: &dyn FileSource) -> (Vec<StyleInfo>, Vec<(String, String)>) {
    let mut styles = bundled();
    let mut unusable = Vec::new();
    for file in user_files(src) {
        match read(src, &file) {
            Ok(style) => styles.push(style.info),
            Err(why) => unusable.push((file, why)),
        }
    }
    (styles, unusable)
}

/// The style a document names, or why it cannot be used.
pub fn load(src: &dyn FileSource, id: &str) -> Result<Style, String> {
    if let Some(i) = BUNDLED.iter().position(|s| s.0 == id) {
        return guarded(|| match BUNDLED[i].2.get() {
            citationberg::Style::Independent(mut csl) => {
                if id == "ieee" {
                    one_bracket(&mut csl);
                }
                Ok(Style::new(bundled().swap_remove(i), csl))
            }
            citationberg::Style::Dependent(_) => Err(format!("the style '{id}' only refers to another one")),
        });
    }
    // only a name the folder lists: the id comes from a document and may hold any path
    match user_files(src).iter().find(|f| *f == id) {
        Some(file) => read(src, file),
        None => Err(format!("the style '{id}' is not on this computer")),
    }
}

/// The official style writes `[1], [3]` and `[1], [2], [3]`. Merlit puts the works of one citation in one pair of brackets,
/// with ranges, `[1, 3]` and `[1–3]`, as EndNote does.
fn one_bracket(csl: &mut IndependentStyle) {
    let layout = &mut csl.citation.layout;
    if let [LayoutRenderingElement::Group(each)] = layout.elements.as_mut_slice() {
        (layout.prefix, layout.suffix) = (each.prefix.take(), each.suffix.take());
        csl.citation.collapse = Some(Collapse::CitationNumber);
    }
}

fn user_files(src: &dyn FileSource) -> Vec<String> {
    let mut files = src.list_dir(DIR).unwrap_or_default();
    files.retain(|f| f.to_lowercase().ends_with(".csl") && src.is_file(&format!("{DIR}/{f}")));
    files.sort();
    files
}

fn read(src: &dyn FileSource, file: &str) -> Result<Style, String> {
    let bytes = src.read(&format!("{DIR}/{file}")).map_err(|e| format!("cannot read it ({e})"))?;
    Style::parse(file, &bytes)
}

/// Run `f` where neither a panic nor a deep recursion of the CSL processor can end the program.
pub(crate) fn guarded<T: Send>(f: impl FnOnce() -> Result<T, String> + Send) -> Result<T, String> {
    const STACK: usize = 64 << 20;
    std::thread::scope(|s| {
        let run = std::thread::Builder::new()
            .name("merlit-cite".into())
            .stack_size(STACK)
            .spawn_scoped(s, f)
            .map_err(|e| format!("cannot start ({e})"))?;
        run.join().unwrap_or_else(|_| Err("the CSL processor failed on this style or on the details of a work".into()))
    })
}

/// An element of the style with what it holds: enough to tell how much work it is.
#[derive(Default)]
struct Node {
    children: Vec<Node>,
    /// The macro it calls.
    call: Option<String>,
    /// Only one of its children runs.
    choose: bool,
    date: bool,
}

/// Err: why the text is no CSL style, or not one that is safe to run.
fn scan(text: &str) -> Result<(), String> {
    let bad = |e: &dyn std::fmt::Display| format!("the file is not a valid CSL style: {e}");
    let mut reader = quick_xml::Reader::from_str(text);
    let mut macros: HashMap<String, Node> = HashMap::new();
    let mut citation = false;
    // the open elements, each with the name of the macro it defines; the first stands for the file
    let mut open: Vec<(Node, Option<String>)> = vec![Default::default()];
    loop {
        let (e, empty) = match reader.read_event().map_err(|e| bad(&e))? {
            Event::Start(e) => (Some(e), false),
            Event::Empty(e) => (Some(e), true),
            Event::End(_) => (None, true),
            Event::DocType(_) => return Err("the file is not a CSL style: it declares a document type".into()),
            Event::Eof => break,
            _ => continue,
        };
        if let Some(e) = e {
            let attribute = |name: &str| -> Result<Option<String>, String> {
                let found = e.try_get_attribute(name).map_err(|e| bad(&e))?;
                found.map(|a| a.unescape_value().map(|v| v.into_owned()).map_err(|e| bad(&e))).transpose()
            };
            let local = e.local_name();
            let name = local.as_ref();
            if open.len() == 1 && name != b"style" {
                return Err("the file is not a CSL style".into());
            }
            if name == b"link" && attribute("rel")?.as_deref() == Some("independent-parent") {
                let parent = attribute("href")?.unwrap_or_default();
                return Err(format!("the style only refers to its parent style {parent}: add that one instead"));
            }
            let mut node = Node { choose: name == b"choose", date: name == b"date", ..Node::default() };
            let mut defines = None;
            match name {
                b"citation" if open.len() == 2 => citation = true,
                b"macro" => defines = Some(attribute("name")?.ok_or("the style has a macro without a name")?),
                b"text" | b"key" => node.call = attribute("macro")?,
                _ => {}
            }
            open.push((node, defines));
            if open.len() > DEPTH_MAX {
                return Err(COMPLEX.into());
            }
        }
        if empty && open.len() > 1 {
            let (node, defines) = open.pop().unwrap_or_default();
            match defines {
                Some(name) => {
                    if macros.contains_key(&name) {
                        return Err(format!("the style has two macros named '{name}'"));
                    }
                    macros.insert(name, node);
                }
                None => open.last_mut().expect("the file itself").0.children.push(node),
            }
        }
    }
    let file = open.swap_remove(0).0;
    if !citation || file.children.len() != 1 {
        return Err("the file is not a CSL style: it has no citation format".into());
    }
    weigh(&file, &macros, &mut HashMap::new(), 0, &mut Vec::new())?;
    Ok(())
}

const COMPLEX: &str = "the style is too complex: its elements or macros nest too deep";

/// How much work an element is with all it holds and calls.
#[derive(Clone, Copy, Default)]
struct Weight {
    /// How many elements run. The processor looks through the style again for each date.
    size: u64,
    /// How often they run: the processor looks at all that is in an element before it runs it.
    cost: u64,
    /// How deep they nest.
    depth: usize,
}

/// `level`: how deep the element is itself; `path`: the macros it is in.
fn weigh<'a>(
    node: &'a Node,
    macros: &'a HashMap<String, Node>,
    known: &mut HashMap<&'a str, Weight>,
    level: usize,
    path: &mut Vec<&'a str>,
) -> Result<Weight, String> {
    if level > DEPTH_MAX {
        return Err(COMPLEX.into());
    }
    let mut sum = Weight::default();
    let mut add = |w: Weight| {
        let one = |sum: u64, w: u64| if node.choose { sum.max(w) } else { sum + w };
        sum = Weight { size: one(sum.size, w.size), cost: one(sum.cost, w.cost), depth: sum.depth.max(w.depth) };
    };
    for child in &node.children {
        add(weigh(child, macros, known, level + 1, path)?);
    }
    if let Some(name) = &node.call {
        if path.contains(&name.as_str()) {
            return Err(format!("the macro '{name}' of the style calls itself"));
        }
        if !known.contains_key(name.as_str()) {
            let called = macros
                .get(name)
                .ok_or_else(|| format!("the style calls the macro '{name}', which it does not have"))?;
            path.push(name);
            let w = weigh(called, macros, known, level + 1, path)?;
            path.pop();
            known.insert(name, w);
        }
        add(known[name.as_str()]);
    }
    let size = sum.size + if node.date { 50 } else { 1 };
    let w = Weight { size, cost: sum.cost + size, depth: sum.depth + 1 };
    if w.cost > COST_MAX || level + w.depth > DEPTH_MAX {
        return Err(COMPLEX.into());
    }
    Ok(w)
}
