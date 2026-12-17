//! Works that look alike in a citation: two `Smith 2019` by J. Smith and A. Smith, two `Tran et al. 2018` with other
//! coauthors. A style adds initials or names to tell them apart, and a letter after the year only when the names
//! cannot. The CSL processor does so only for works cited once, and never for persons of one surname in other years.
//! So it formats each work once here, alone: that gives the names each work has in every citation, and a mark in its
//! first surname keeps works with other names apart when the document is formatted.

use std::collections::{BTreeMap, HashMap};

use hayagriva::citationberg::json::{Item, NameItem, NameValue, Value};
use hayagriva::citationberg::taxonomy::NameVariable;
use hayagriva::types::Person;
use hayagriva::{BibliographyItem, CitationItem, Elem, ElemChild, ElemChildren, ElemMeta};

use crate::styles::{Alike, Persons, Style};
use crate::{adjust, collect, render, text_of, Run};

/// The names of each work as the citations show them.
pub(crate) type Names = HashMap<String, Shown>;

pub(crate) struct Shown {
    pub runs: Vec<Run>,
    /// How many names they are.
    count: usize,
}

/// The persons of a names element by the variable and place that each shown name carries.
type Places<'a> = HashMap<(NameVariable, usize), &'a Person>;

/// A list longer than this is cut where the works are compared: no style shows that many names in a citation.
const NAMES_MAX: usize = 40;

/// The names of the works `keys`, and these keys in the order of the bibliography. Marks the first surname in
/// `entries` where one surname stands for works with other names.
pub(crate) fn names(alike: &Alike, entries: &mut HashMap<&str, Item>, keys: &[&str]) -> (Names, Vec<String>) {
    let mut items: Vec<Item> = keys.iter().map(|k| entries[*k].clone()).collect();
    shorten(&mut items);
    let rendered = render(&alike.csl, items.iter().map(|i| vec![CitationItem::with_entry(i)]).collect());
    let order = rendered.bibliography.map(|b| b.items.into_iter().map(|i| i.key).collect()).unwrap_or_default();
    let found: Vec<Option<&Elem>> = rendered.citations.iter().map(|c| c.citation.find_names()).collect();

    let mut persons: Vec<&Person> = Vec::new();
    if let Some(rule) = alike.persons {
        for elem in found.iter().flatten() {
            visible(&elem.children, &places(elem), &mut |p, i| {
                if rule.every || i == 0 {
                    persons.push(p);
                }
            });
        }
    }
    let mut out = Names::new();
    let is_name = |e: &Elem| matches!(e.meta, Some(ElemMeta::Name(..)));
    for (key, elem) in keys.iter().zip(&found) {
        // a title that stands for missing names is no name
        let Some(elem) = elem.filter(|e| e.children.find_elem_by(&is_name).is_some()) else { continue };
        let mut runs = Vec::new();
        write(&elem.children, &places(elem), alike, &persons, &mut runs);
        out.insert(key.to_string(), Shown { runs, count: count(elem) });
    }

    let mut texts: HashMap<String, Vec<String>> = HashMap::new();
    for key in keys {
        let (Some(shown), Some(item)) = (out.get(*key), entries.get_mut(*key)) else { continue };
        let role = if item.0.contains_key("author") { "author" } else { "editor" };
        let Some(Value::Names(names)) = item.0.get_mut(role) else { continue };
        let surname = match names.first_mut() {
            Some(NameValue::Item(n)) => &mut n.family,
            Some(NameValue::Literal(l)) => &mut l.literal,
            None => continue,
        };
        let of_surname = texts.entry(surname.to_lowercase()).or_default();
        let text = text_of(&shown.runs);
        let n = of_surname.iter().position(|t| *t == text).unwrap_or_else(|| {
            of_surname.push(text);
            of_surname.len() - 1
        });
        if n > 0 {
            surname.push_str(&adjust::mark(n));
        }
    }
    (out, order)
}

/// The names of the bibliography entries that show fewer of them than the citations do (`Tran, Poe, et al. 2018`):
/// the reader could not tell which entry is meant.
pub(crate) fn more_names(
    style: &Style,
    names: &Names,
    entries: &HashMap<&str, Item>,
    items: &[BibliographyItem],
) -> HashMap<String, Vec<Run>> {
    let mut wanted: BTreeMap<usize, Vec<&Item>> = BTreeMap::new();
    for item in items {
        let (Some(shown), Some(elem)) = (names.get(&item.key), item.content.find_names()) else { continue };
        if count(elem) < shown.count.min(places(elem).len()) {
            wanted.entry(shown.count).or_default().push(&entries[item.key.as_str()]);
        }
    }
    let mut out = HashMap::new();
    for (count, items) in wanted {
        let mut csl = style.csl.clone();
        let Some(bibliography) = &mut csl.bibliography else { break };
        bibliography.name_options.et_al_use_first = Some(count as u32);
        let rendered = render(&csl, vec![items.into_iter().map(CitationItem::with_entry).collect()]);
        for item in rendered.bibliography.into_iter().flat_map(|b| b.items) {
            let Some(elem) = item.content.find_names() else { continue };
            let mut runs = Vec::new();
            elem.children.0.iter().for_each(|c| collect(c, &mut None, &mut runs));
            out.insert(item.key, runs);
        }
    }
    out
}

/// How many names an element shows.
fn count(elem: &Elem) -> usize {
    let mut n = 0;
    visible(&elem.children, &places(elem), &mut |_, _| n += 1);
    n
}

/// Also of the names elements inside: names that stand for missing ones are one.
fn places(elem: &Elem) -> Places<'_> {
    let mut out = Places::new();
    if let Some(ElemMeta::Names(lists)) = &elem.meta {
        out.extend(lists.iter().flat_map(|(persons, v)| persons.iter().enumerate().map(|(i, p)| ((*v, i), p))));
    }
    for c in &elem.children.0 {
        if let ElemChild::Elem(e) = c {
            out.extend(places(e));
        }
    }
    out
}

/// Call `f` with each person whose name is shown, and the place of the name.
fn visible<'a>(children: &ElemChildren, places: &Places<'a>, f: &mut dyn FnMut(&'a Person, usize)) {
    for c in &children.0 {
        match c {
            ElemChild::Elem(Elem { meta: Some(ElemMeta::Name(v, i)), .. }) => {
                if let Some(p) = places.get(&(*v, *i)) {
                    f(p, *i);
                }
            }
            ElemChild::Elem(e) => visible(&e.children, places, f),
            _ => {}
        }
    }
}

/// The runs of a names element, with the given name before a surname that `others` share.
fn write(children: &ElemChildren, places: &Places, alike: &Alike, others: &[&Person], out: &mut Vec<Run>) {
    for c in &children.0 {
        match c {
            ElemChild::Elem(Elem { meta: Some(ElemMeta::Name(v, i)), .. }) => {
                let mut name = Vec::new();
                collect(c, &mut None, &mut name);
                // a name that already shows more than the surname stays
                let person = places.get(&(*v, *i)).filter(|p| text_of(&name) == p.name);
                let given = match (alike.persons, person) {
                    (Some(rule), Some(p)) if rule.every || *i == 0 => {
                        given_before(p, others, rule, alike.initials.as_deref())
                    }
                    _ => None,
                };
                if let (Some(given), Some(first)) = (given, name.first_mut()) {
                    first.text.insert_str(0, &format!("{given} "));
                    if let (Some(suffix), Some(last)) = (person.and_then(|p| p.suffix.as_ref()), name.last_mut()) {
                        last.text.push_str(&format!(" {suffix}"));
                    }
                }
                out.append(&mut name);
            }
            ElemChild::Elem(e) => write(&e.children, places, alike, others, out),
            other => collect(other, &mut None, out),
        }
    }
}

/// The given name that tells a person apart from the others of that surname; None when there is no other.
fn given_before(person: &Person, others: &[&Person], rule: Persons, initialize: Option<&str>) -> Option<String> {
    let given = person.given_name.as_deref()?;
    let same = others.iter().filter(|o| o.name == person.name).filter_map(|o| o.given_name.as_deref());
    let others: Vec<&str> = same.filter(|o| !compatible(o, given)).collect();
    if others.is_empty() {
        return None;
    }
    let Some(with) = initialize else { return Some(given.to_string()) };
    let short = initials(given, with);
    if others.iter().all(|o| initials(o, with) != short) {
        return Some(short);
    }
    rule.full.then(|| given.to_string())
}

/// Write the given names as initials, for a style that does so everywhere: full ones would sort `Champion, C.` and
/// `Champion, Christophe`, which read the same, as two persons.
pub(crate) fn initialize(item: &mut Item) {
    for value in item.0.values_mut() {
        let Value::Names(names) = value else { continue };
        for name in names {
            if let NameValue::Item(NameItem { given: Some(given), .. }) = name {
                *given = initials(given, ". ");
            }
        }
    }
}

/// `John Paul` as `J. P.` with `. ` after an initial.
fn initials(given: &str, with: &str) -> String {
    let initial = |w: &str| w.chars().next().map(|c| format!("{c}{}", with.trim_end()));
    let words = given_words(given).into_iter().map(|w| w.split('-').filter_map(initial).collect::<Vec<_>>().join("-"));
    words.collect::<Vec<_>>().join(if with.ends_with(char::is_whitespace) { " " } else { "" })
}

/// `J.-P. Marie` as `J-P`, `Marie`; `J.P.` as `J`, `P`.
fn given_words(given: &str) -> Vec<String> {
    let joined = given.replace(".-", "-");
    let words = joined.split(|c: char| c == '.' || c.is_whitespace()).map(|w| w.trim_matches('-'));
    words.filter(|w| !w.is_empty()).map(str::to_string).collect()
}

/// Can both be the given names of one person? `C.` and `Christophe` can, `C.` and `Anna` cannot.
fn compatible(a: &str, b: &str) -> bool {
    let parts = |s: &str| given_words(s).iter().flat_map(|w| w.split('-')).map(str::to_lowercase).collect::<Vec<_>>();
    let one = |s: &str| s.chars().count() == 1;
    parts(a)
        .iter()
        .zip(&parts(b))
        .all(|(a, b)| if one(a) || one(b) { a.chars().next() == b.chars().next() } else { a == b })
}

/// Give one person one given name: a card writes `Champion C.` where another entry has `Champion, Christophe`. The
/// shortest form counts. Long lists are cut.
fn shorten(items: &mut [Item]) {
    let mut given: HashMap<String, Vec<String>> = HashMap::new();
    let mut each = |f: &mut dyn FnMut(&mut NameItem)| {
        for value in items.iter_mut().flat_map(|i| i.0.values_mut()) {
            let Value::Names(names) = value else { continue };
            names.truncate(NAMES_MAX);
            for n in names {
                if let NameValue::Item(n) = n {
                    f(n);
                }
            }
        }
    };
    let surname = |n: &NameItem| format!("{} {}", n.non_dropping_particle.as_deref().unwrap_or_default(), n.family);
    each(&mut |n| {
        if let Some(g) = &n.given {
            let known = given.entry(surname(n)).or_default();
            if !known.contains(g) {
                known.push(g.clone());
            }
        }
    });
    each(&mut |n| {
        if let (Some(g), Some(known)) = (n.given.clone(), given.get(&surname(n))) {
            n.given =
                known.iter().filter(|k| compatible(k, &g)).min_by_key(|k| (k.chars().count(), k.as_str())).cloned();
        }
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn given_names_are_compared_by_their_initials() {
        assert!(compatible("C.", "Christophe") && compatible("J. A.", "J.") && compatible("J.-F.", "Jean-François"));
        assert!(!compatible("Anna", "J.") && !compatible("John", "Jane") && !compatible("J. A.", "J. B."));
        assert_eq!(
            (initials("John Paul", ". "), initials("J.-F.", ". "), initials("John Paul", "")),
            ("J. P.".into(), "J.-F.".into(), "JP".into())
        );
    }
}
