//! The citations and the bibliography of a document as formatted text, in a CSL style.
//!
//! [`format`] takes the ordered citations of the whole document and the details of their works, and gives the
//! text of each citation and of each bibliography entry as [`Run`]s. Numbers, ranges and year suffixes (2020a)
//! depend on the whole document, so there is no way to format one citation alone. The styles come from
//! [`styles`]; the works from the cards and the Listed references, see [`Work`].
//!
//! No file-system, network or Word code. The CSL processor is `hayagriva`.

use std::collections::{HashMap, HashSet};

use hayagriva::archive::locales;
use hayagriva::citationberg::json::Item;
use hayagriva::citationberg::taxonomy::Locator;
use hayagriva::citationberg::{FontStyle, FontVariant, FontWeight, IndependentStyle, Locale, VerticalAlign};
use hayagriva::{
    BibliographyDriver, BibliographyItem, BibliographyRequest, CitationItem, CitationRequest, ElemChild, ElemChildren,
    ElemMeta, Formatting, LocatorPayload, Rendered, SpecificLocator,
};
use serde::{Deserialize, Serialize};

mod adjust;
mod alike;
mod citation;
mod entry;
pub mod styles;

pub use entry::Work;
pub use styles::{Style, StyleInfo};

/// One citation of the document: one or more works.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct Citation {
    pub items: Vec<CitedWork>,
}

/// A work inside a citation.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct CitedWork {
    /// The key of one of the works.
    pub key: String,
    /// The page or pages, without `p.`; a style that shows no page leaves it out.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub page: Option<String>,
    /// Text before and after the work; a space is put between when it is missing.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub prefix: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub suffix: Option<String>,
    /// Leave the author out, as in `Doe (2020)` with the name typed by the user. No effect in a numeric style.
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub hide_author: bool,
}

/// A piece of text with one formatting.
/// shortcut: underline and subscript of a CSL style are lost, add them when a user's style needs them.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Run {
    pub text: String,
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub italic: bool,
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub bold: bool,
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub superscript: bool,
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub small_caps: bool,
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct Formatted {
    /// One per citation, in the same order.
    pub citations: Vec<Vec<Run>>,
    /// The works cited, in the order of the style; empty for a style without a bibliography.
    pub bibliography: Vec<BibliographyEntry>,
    /// The lines after the first one of an entry are indented. The number of a numbered entry is followed by
    /// a tab.
    pub hanging_indent: bool,
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct BibliographyEntry {
    pub key: String,
    pub runs: Vec<Run>,
}

/// Format the whole document. `works` may hold works that are not cited. Err, with nothing formatted: a citation
/// of no work or of one that is not in `works`, a key used twice, or a failure of the CSL processor.
pub fn format(style: &Style, works: &[Work], citations: &[Citation]) -> Result<Formatted, String> {
    let mut entries: HashMap<&str, Item> = HashMap::new();
    for work in works {
        if work.key.is_empty() || entries.insert(&work.key, work.csl(style.around.without_points)).is_some() {
            return Err(format!("two works have the key '{}', or it is empty", work.key));
        }
    }
    for (i, citation) in citations.iter().enumerate() {
        if citation.items.is_empty() {
            return Err(format!("citation {} has no work", i + 1));
        }
        if let Some(item) = citation.items.iter().find(|c| !entries.contains_key(c.key.as_str())) {
            return Err(format!("citation {} cites '{}', whose details are missing", i + 1, item.key));
        }
    }
    styles::guarded(|| {
        let (mut names, mut order) = (alike::Names::new(), Vec::new());
        if let Some(a) = &style.around.alike {
            let mut seen = HashSet::new();
            let keys: Vec<&str> =
                citations.iter().flat_map(|c| &c.items).map(|c| c.key.as_str()).filter(|k| seen.insert(*k)).collect();
            (names, order) = alike::names(a, &mut entries, &keys);
        }
        if style.around.initials {
            entries.values_mut().for_each(alike::initialize);
        }
        // Where the style orders the works of a citation and finds two equal, authors stand as in the bibliography
        // and the works of one author as the user put them.
        let mut citations = citations.to_vec();
        if style.csl.citation.sort.is_some() {
            let mut place: HashMap<String, usize> = HashMap::new();
            let author = |key: &str| names.get(key).map(|n| text_of(&n.runs)).unwrap_or_else(|| key.to_string());
            for (i, key) in order.iter().enumerate() {
                place.entry(author(key)).or_insert(i);
            }
            citations.iter_mut().for_each(|c| c.items.sort_by_cached_key(|i| place.get(&author(&i.key)).copied()));
        }
        // Year suffixes follow the order of the bibliography, the processor gives them in the order of the
        // citations: it gets each work cited alone first, in the order of the bibliography.
        let alone = order.iter().map(|k| vec![CitationItem::with_entry(&entries[k.as_str()])]);
        let cited = alone.chain(citations.iter().map(|c| c.items.iter().map(|i| item(&entries, i)).collect()));
        let rendered = render(&style.csl, cited.collect());
        let texts = rendered.citations.iter().skip(order.len());
        let citations = texts.zip(&citations).map(|(r, c)| citation::runs(style, &names, &r.citation, c)).collect();
        let Some(bibliography) = rendered.bibliography else {
            return Ok(Formatted { citations, ..Formatted::default() });
        };
        let more = alike::more_names(style, &names, &entries, &bibliography.items);
        let entry = |i: BibliographyItem| {
            let names = more.get(&i.key).map(Vec::as_slice);
            BibliographyEntry { runs: entry_runs(i.first_field, &i.content, names, style.around.spaced), key: i.key }
        };
        Ok(Formatted {
            citations,
            hanging_indent: bibliography.hanging_indent || bibliography.second_field_align.is_some(),
            bibliography: bibliography.items.into_iter().map(entry).collect(),
        })
    })
}

fn item<'a>(entries: &'a HashMap<&str, Item>, cited: &'a CitedWork) -> CitationItem<'a, Item> {
    let page = cited.page.as_deref().map(str::trim).filter(|p| !p.is_empty());
    CitationItem::with_locator(
        &entries[cited.key.as_str()],
        page.map(|p| SpecificLocator(Locator::Page, LocatorPayload::Str(p))),
    )
}

fn render(csl: &IndependentStyle, citations: Vec<Vec<CitationItem<Item>>>) -> Rendered {
    static LOCALES: std::sync::OnceLock<Vec<Locale>> = std::sync::OnceLock::new();
    let locales = LOCALES.get_or_init(locales);
    let mut driver = BibliographyDriver::new();
    for items in citations {
        driver.citation(CitationRequest::new(items, csl, None, locales, None));
    }
    driver.finish(BibliographyRequest::new(csl, None, locales))
}

/// The text of a bibliography entry: the number in front, when the style sets it apart, and a tab. `names` stands
/// for its first names, when given.
fn entry_runs(first: Option<ElemChild>, content: &ElemChildren, mut names: Option<&[Run]>, spaced: bool) -> Vec<Run> {
    let mut out = Vec::new();
    if let Some(first) = first {
        collect(&first, &mut None, &mut out);
        if let Some(last) = out.last_mut() {
            last.text.truncate(last.text.trim_end().len());
        }
        out.push(Run { text: "\t".into(), ..Run::default() });
    }
    let mut rest = Vec::new();
    content.0.iter().for_each(|c| collect(c, &mut names, &mut rest));
    let mut rest = adjust::tidy(rest, spaced);
    if let Some(start) = rest.first_mut() {
        start.text = start.text.trim_start().to_string();
    }
    out.append(&mut rest);
    joined(out)
}

/// The runs of a rendered element; `names` stands for the first names in it, when given.
fn collect(child: &ElemChild, names: &mut Option<&[Run]>, out: &mut Vec<Run>) {
    match child {
        ElemChild::Text(t) | ElemChild::Link { text: t, .. } => out.push(run(&t.text, &t.formatting)),
        ElemChild::Elem(e) => {
            if matches!(e.meta, Some(ElemMeta::Names(_))) {
                if let Some(names) = names.take() {
                    return out.extend_from_slice(names);
                }
            }
            e.children.0.iter().for_each(|c| collect(c, names, out));
            // what would join a month that the date does not have
            if let Some(last) = out.last_mut().filter(|_| e.meta == Some(ElemMeta::Date)) {
                last.text.truncate(last.text.trim_end_matches([' ', ',']).len());
            }
        }
        ElemChild::Markup(text) => out.push(run(text, &Formatting::default())),
        ElemChild::Transparent { .. } => {}
    }
}

fn run(text: &str, f: &Formatting) -> Run {
    Run {
        text: text.into(),
        italic: f.font_style == FontStyle::Italic,
        bold: f.font_weight == FontWeight::Bold,
        superscript: f.vertical_align == VerticalAlign::Sup,
        small_caps: f.font_variant == FontVariant::SmallCaps,
    }
}

fn text_of(runs: &[Run]) -> String {
    runs.iter().map(|r| r.text.as_str()).collect()
}

/// The runs as the reader sees them: neighbours of one formatting are one run, none is empty.
fn joined(runs: Vec<Run>) -> Vec<Run> {
    let mut out: Vec<Run> = Vec::new();
    let read = |r: Run| Run {
        text: r.text.chars().filter_map(|c| if c == '\t' { Some(c) } else { adjust::shown(c) }).collect(),
        ..r
    };
    for r in runs.into_iter().map(read).filter(|r| !r.text.is_empty()) {
        match out.last_mut() {
            Some(last)
                if (Run { text: String::new(), ..last.clone() }) == (Run { text: String::new(), ..r.clone() }) =>
            {
                last.text.push_str(&r.text)
            }
            _ => out.push(r),
        }
    }
    out
}
