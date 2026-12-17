//! The text of one citation from its rendered works. The CSL processor knows no prefix and suffix of a single work,
//! drops them and the pages inside a range of numbers, and mixes up the works of one author, so all that joins the
//! works of a citation is done here: prefixes, suffixes, hidden authors, ranges (`[1–3]`) and the works of one
//! author under one name (`Doe, 2019, 2020a`).

use hayagriva::citationberg::{FontStyle, FontVariant, FontWeight, VerticalAlign};
use hayagriva::{Elem, ElemChild, ElemChildren, ElemMeta};

use crate::alike::Names;
use crate::styles::Style;
use crate::{adjust, collect, joined, text_of, Citation, Run};

/// One work of a rendered citation.
struct Cite {
    /// The whole text, and the text without the names.
    full: Vec<Run>,
    bare: Vec<Run>,
    /// The names, when it has any: works with the same ones form a group.
    names: Option<String>,
    /// Its number, when it is nothing but a number: it can be part of a range.
    number: Option<u64>,
    prefix: Option<String>,
    suffix: Option<String>,
}

pub(crate) fn runs(style: &Style, names: &Names, rendered: &ElemChildren, citation: &Citation) -> Vec<Run> {
    let l = &style.csl.citation.layout;
    let layout = Run {
        text: String::new(),
        italic: l.font_style == Some(FontStyle::Italic),
        bold: l.font_weight == Some(FontWeight::Bold),
        superscript: l.vertical_align == Some(VerticalAlign::Sup),
        small_caps: l.font_variant == Some(FontVariant::SmallCaps),
    };
    let plain = |text: &str| Run { text: text.into(), ..layout.clone() };
    let mut cites: Vec<Cite> = Vec::new();
    for child in &rendered.0 {
        let ElemChild::Elem(Elem { meta: Some(ElemMeta::Entry(i)), children, .. }) = child else { continue };
        let Some(item) = citation.items.get(*i) else { continue };
        let new = cite(style, names, children, item);
        // a style that sorts the works of a citation also moves those of one author together
        let moves = style.around.group.is_some() && style.csl.citation.sort.is_some();
        let place = cites.iter().rposition(|c| moves && c.names.is_some() && c.names == new.names);
        cites.insert(place.map_or(cites.len(), |p| p + 1), new);
    }

    let mut out = vec![plain(&style.around.prefix)];
    let mut i = 0;
    // the year of the last work, and whether the works before were shortened to a range or a group
    let (mut year, mut short) = (None, false);
    while i < cites.len() {
        let joins = |a: &Cite, b: &Cite| {
            a.suffix.is_none()
                && b.prefix.is_none()
                && b.suffix.is_none()
                && a.number.is_some_and(|n| Some(n + 1) == b.number)
        };
        let mut end = i;
        while end + 1 < cites.len() && joins(&cites[end], &cites[end + 1]) {
            end += 1;
        }
        let same = i > 0 && cites[i].names.is_some() && cites[i].names == cites[i - 1].names;
        let group = style.around.group.as_ref().filter(|g| g.collapse && same);
        let mut text = std::mem::take(if group.is_some() { &mut cites[i].bare } else { &mut cites[i].full });
        let dated = year_and_letter(&text_of(&cites[i].bare)).or_else(|| year_and_letter(&text_of(&text)));
        let mut delimiter = l.delimiter.as_deref().unwrap_or_default();
        if let Some(g) = group {
            delimiter = &g.delimiter;
            if let (Some(letters), Some(d)) = (&g.letters, &dated) {
                if year.as_ref() == Some(&d.0) {
                    delimiter = letters;
                    text = vec![Run { text: d.1.clone(), ..text[0].clone() }];
                }
            }
        } else if short {
            delimiter = style.around.after.as_deref().unwrap_or(delimiter);
        }
        year = dated.map(|d| d.0);
        if i > 0 {
            out.push(plain(delimiter));
        }
        let mut add = |cite: &Cite, text: &mut Vec<Run>| {
            out.extend(cite.prefix.as_deref().map(plain));
            out.append(text);
            out.extend(cite.suffix.as_deref().map(plain));
        };
        add(&cites[i], &mut text);
        short = group.is_some() || end >= i + 2;
        if end >= i + 2 {
            let mut last = std::mem::take(&mut cites[end].full);
            last.insert(0, plain("–"));
            add(&cites[end], &mut last);
            i = end;
        }
        i += 1;
    }
    let suffix = &style.around.suffix;
    if !(suffix == "." && text_of(&out).ends_with('.')) {
        out.push(plain(suffix));
    }
    joined(out)
}

fn cite(style: &Style, names: &Names, children: &ElemChildren, item: &crate::CitedWork) -> Cite {
    let text = |names: Option<&[Run]>| {
        let mut out = Vec::new();
        let mut names = names;
        children.0.iter().for_each(|c| collect(c, &mut names, &mut out));
        adjust::tidy(out, style.around.spaced)
    };
    let shown = children.find_names().map(|e| {
        let mut own = Vec::new();
        e.children.0.iter().for_each(|c| collect(c, &mut None, &mut own));
        names.get(&item.key).map(|n| n.runs.clone()).unwrap_or(own)
    });
    let mut bare = text(Some(&[]));
    if shown.is_some() {
        trim_start(&mut bare);
    }
    let full = if item.hide_author { bare.clone() } else { text(shown.as_deref()) };
    let number = children.find_meta(&ElemMeta::CitationNumber).and_then(|e| {
        let mut n = Vec::new();
        e.children.0.iter().for_each(|c| collect(c, &mut None, &mut n));
        let digits = text_of(&n);
        let all: String = text_of(&full).chars().filter(|c| c.is_alphanumeric()).collect();
        digits.parse().ok().filter(|_| style.around.ranges && all == digits)
    });
    let affix = |a: &Option<String>| a.clone().filter(|a| !a.trim().is_empty());
    let opens = |c: char| c.is_whitespace() || "([{'\"“‘-/".contains(c);
    let closes = |c: char| c.is_whitespace() || ",;:.)]}'\"”’-–/?!".contains(c);
    Cite {
        names: shown.map(|n| text_of(&n)).filter(|n| !n.is_empty()),
        full,
        bare,
        number,
        prefix: affix(&item.prefix).map(|p| if p.ends_with(opens) { p } else { p + " " }),
        suffix: affix(&item.suffix).map(|s| if s.starts_with(closes) { s } else { format!(" {s}") }),
    }
}

/// `2020` and `b` of `2020b`.
fn year_and_letter(text: &str) -> Option<(String, String)> {
    let digits = text.bytes().take_while(u8::is_ascii_digit).count();
    let (year, letter) = text.split_at(digits);
    (digits == 4 && !letter.is_empty() && letter.bytes().all(|b| b.is_ascii_lowercase()))
        .then(|| (year.into(), letter.into()))
}

/// Drop what joined the names to the rest.
fn trim_start(runs: &mut [Run]) {
    for r in runs {
        r.text = r.text.trim_start_matches(|c: char| c.is_whitespace() || ",;:.".contains(c)).to_string();
        if !r.text.is_empty() {
            return;
        }
    }
}
