//! What the CSL processor does otherwise than the CSL specification and citeproc-js, put right around it: the
//! style before it runs ([`style`]), the texts of a work before they go in ([`protect`]) and the text that comes
//! out ([`tidy`], [`shown`]). Every case here is held by the expected output of a bundled style, see
//! `tests/styles.rs`.

use hayagriva::citationberg::taxonomy::{NumberOrPageVariable, NumberVariable, OtherTerm, Term, Variable};
use hayagriva::citationberg::{
    Affixes, Choose, ChooseBranch, ChooseMatch, Group, IndependentStyle, LabelPluralize, LayoutRenderingElement,
    NameForm, NamesChild, SortKey, Text, TextCase, TextTarget,
};

use crate::Run;

// ---- The style ----

/// Make the changes to the style that need no work or citation.
pub(crate) fn style(csl: &mut IndependentStyle) {
    sort_by_text(csl);
    let bodies = [Some(&mut csl.citation.layout.elements), csl.bibliography.as_mut().map(|b| &mut b.layout.elements)];
    for body in csl.macros.iter_mut().map(|m| &mut m.children).chain(bodies.into_iter().flatten()) {
        walk(body, &mut element);
    }
}

/// Let the sort keys call copies of the macros that write what sorts: no quotation marks, and `no date` after every
/// year (a date is sorted as `P000002020`).
fn sort_by_text(csl: &mut IndependentStyle) {
    let copy = |name: &str| format!("{name} \u{0} sort");
    let mut sorted = false;
    let sorts = [csl.citation.sort.as_mut(), csl.bibliography.as_mut().and_then(|b| b.sort.as_mut())];
    for key in sorts.into_iter().flatten().flat_map(|s| &mut s.keys) {
        if let SortKey::MacroName { name, .. } = key {
            *name = copy(name);
            sorted = true;
        }
    }
    if !sorted {
        return;
    }
    let mut copies = csl.macros.clone();
    for m in &mut copies {
        m.name = copy(&m.name);
        walk(&mut m.children, &mut |e| {
            let LayoutRenderingElement::Text(t) = e else { return };
            t.quotes = false;
            match &mut t.target {
                TextTarget::Macro { name } => *name = copy(name),
                TextTarget::Term { term: Term::Other(OtherTerm::NoDate), .. } => t.affixes.prefix = Some("z".into()),
                _ => {}
            }
        });
    }
    csl.macros.extend(copies);
}

/// Call `f` on each element, the inner ones first. [`crate::styles`] limits how deep a style nests.
fn walk(elements: &mut [LayoutRenderingElement], f: &mut dyn FnMut(&mut LayoutRenderingElement)) {
    for e in elements {
        match e {
            LayoutRenderingElement::Group(g) => walk(&mut g.children, f),
            LayoutRenderingElement::Choose(c) => {
                std::iter::once(&mut c.if_).chain(&mut c.else_if).for_each(|b| walk(&mut b.children, f));
                if let Some(other) = &mut c.otherwise {
                    walk(&mut other.children, f);
                }
            }
            LayoutRenderingElement::Names(n) => {
                for child in &mut n.children {
                    if let NamesChild::Substitute(s) = child {
                        walk(&mut s.children, f);
                    }
                }
            }
            _ => {}
        }
        f(e);
    }
}

fn element(e: &mut LayoutRenderingElement) {
    // `sentence` lowers proper names; citeproc-js leaves them
    let case = match e {
        LayoutRenderingElement::Text(t) => &mut t.text_case,
        LayoutRenderingElement::Number(n) => &mut n.text_case,
        _ => &mut None,
    };
    if *case == Some(TextCase::SentenceCase) {
        *case = Some(TextCase::CapitalizeFirst);
    }
    // prefix and suffix do not take the formatting of the element; the number of a bibliography entry stays one
    // element with its affixes
    const NUMBER: NumberVariable = NumberVariable::CitationNumber;
    let outside = match e {
        LayoutRenderingElement::Text(t)
            if matches!(t.target, TextTarget::Variable { var: Variable::Number(NUMBER), .. }) =>
        {
            None
        }
        LayoutRenderingElement::Text(t)
            if matches!(t.target, TextTarget::Variable { .. } | TextTarget::Macro { .. })
                && !t.formatting.is_empty() =>
        {
            Some(&mut t.affixes)
        }
        LayoutRenderingElement::Number(n)
            if n.variable != NumberOrPageVariable::Number(NUMBER) && !n.formatting.is_empty() =>
        {
            Some(&mut n.affixes)
        }
        LayoutRenderingElement::Date(d) => Some(&mut d.affixes),
        _ => None,
    };
    if let Some(Affixes { prefix, suffix }) = outside.map(std::mem::take) {
        if prefix.is_some() || suffix.is_some() {
            *e = LayoutRenderingElement::Group(group(vec![e.clone()], prefix, suffix));
        }
    }
    match e {
        // names with a label but without `cs:name` would not show
        LayoutRenderingElement::Names(n)
            if !n.children.is_empty() && !n.children.iter().any(|c| matches!(c, NamesChild::Name(_))) =>
        {
            n.children.insert(0, NamesChild::Name(Default::default()));
        }
        // `plural="never"` is not heeded for pages
        LayoutRenderingElement::Label(l) if l.label.plural == LabelPluralize::Never => {
            let NumberOrPageVariable::Page(page) = l.variable else { return };
            let l = &l.label;
            let text = Text {
                formatting: l.formatting,
                affixes: l.affixes.clone(),
                text_case: l.text_case,
                strip_periods: l.strip_periods,
                ..Text::with_target(TextTarget::Term { term: page.into(), form: l.form, plural: false })
            };
            let when = ChooseBranch {
                disambiguate: None,
                is_numeric: None,
                is_uncertain_date: None,
                locator: None,
                position: None,
                type_: None,
                variable: Some(vec![Variable::Page(page)]),
                match_: ChooseMatch::All,
                children: vec![LayoutRenderingElement::Text(text)],
            };
            *e = LayoutRenderingElement::Choose(Choose { if_: when, else_if: Vec::new(), otherwise: None });
        }
        _ => {}
    }
}

fn group(children: Vec<LayoutRenderingElement>, prefix: Option<String>, suffix: Option<String>) -> Group {
    Group {
        children,
        prefix,
        suffix,
        font_style: None,
        font_variant: None,
        font_weight: None,
        text_decoration: None,
        vertical_align: None,
        delimiter: None,
        display: None,
    }
}

/// The `initialize-with` of the short names of the citations.
pub(crate) fn initials_of_citations(csl: &mut IndependentStyle) -> Option<String> {
    let options = [&csl.citation.name_options, &csl.settings.options];
    let mut found = options.into_iter().find_map(|o| o.initialize_with.clone());
    for m in &mut csl.macros {
        walk(&mut m.children, &mut |e| {
            let LayoutRenderingElement::Names(n) = e else { return };
            let inherited = n.options();
            for c in &n.children {
                let NamesChild::Name(name) = c else { continue };
                let o = name.options(&inherited);
                if o.form == NameForm::Short && o.initialize_with.is_some() {
                    found = o.initialize_with.map(str::to_string);
                }
            }
        });
    }
    found
}

// ---- The texts of a work ----

/// A character the processor must not change is moved to a private-use plane and back.
const HIDDEN: u32 = 0xF_0000;
/// Characters without width or weight: in a surname they tell two persons apart and change no sort order.
const MARKS: u32 = 0xE_0100;
const MARKS_LEN: usize = 240;

fn hide(c: char) -> char {
    Some(c as u32).filter(|c| *c < 0xFFFE).and_then(|c| char::from_u32(HIDDEN + c)).unwrap_or(c)
}

fn is_hidden(c: char) -> bool {
    (HIDDEN..HIDDEN + 0x1_0000).contains(&(c as u32))
}

fn is_mark(c: char) -> bool {
    (MARKS..MARKS + MARKS_LEN as u32).contains(&(c as u32))
}

/// The character the reader sees; None for a mark.
pub(crate) fn shown(c: char) -> Option<char> {
    if is_mark(c) {
        None
    } else if is_hidden(c) {
        char::from_u32(c as u32 - HIDDEN)
    } else if c.is_control() {
        Some(' ')
    } else {
        Some(c)
    }
}

/// The text without the characters that mean something here.
pub(crate) fn clean(text: &str) -> String {
    text.chars().filter(|c| !is_hidden(*c) && !is_mark(*c)).collect()
}

/// The mark number `n`.
pub(crate) fn mark(mut n: usize) -> String {
    let mut out = String::new();
    loop {
        out.extend(char::from_u32(MARKS + (n % MARKS_LEN) as u32));
        n /= MARKS_LEN;
        if n == 0 {
            return out;
        }
    }
}

/// A text of which no style changes the words that have capitals inside (`H2O2`, `DNA`, `bioRxiv`), nor the
/// spaces and dots that [`tidy`] would take out.
pub(crate) fn protect(text: &str) -> String {
    // a text in capitals only has no such words
    let capitals = !text.chars().any(char::is_lowercase);
    let mut out = String::new();
    for (i, word) in text.split(' ').enumerate() {
        if i > 0 {
            // `: ` and `; ` after a space, as French has it
            out.push(if word.starts_with([':', ';']) { hide(' ') } else { ' ' });
        }
        let keep = !capitals && word.chars().filter(|c| c.is_alphanumeric()).skip(1).any(char::is_uppercase);
        // the first letter of a title sorts it
        let first = word
            .chars()
            .position(char::is_alphanumeric)
            .filter(|p| i == 0 && word.chars().nth(*p).is_some_and(char::is_uppercase));
        let mut last = ' ';
        for (j, c) in word.chars().enumerate() {
            let dots = c == '.' && last == '.';
            out.push(if dots || (keep && c.is_alphanumeric() && first != Some(j)) { hide(c) } else { c });
            last = c;
        }
    }
    out
}

// ---- The text that comes out ----

/// Take out what empty parts of a style leave: two spaces, two points, a comma before a point or a bracket, a
/// space before a colon (not when the style writes one, `spaced`). Texts of a work are safe, see [`protect`].
pub(crate) fn tidy(runs: Vec<Run>, spaced: bool) -> Vec<Run> {
    let mut out: Vec<(char, usize)> = Vec::new();
    for (i, run) in runs.iter().enumerate() {
        for c in run.text.chars() {
            let last = out.last().map(|(c, _)| *c);
            let seen = last.and_then(shown);
            let before = out.iter().rev().nth(1).and_then(|(c, _)| shown(*c));
            match (seen, c) {
                (Some(' '), ' ') | (Some('.' | '?' | '!'), '.') | (Some(','), ',') => continue,
                (Some('”' | '’' | '"'), '.') if matches!(before, Some('.' | '?' | '!')) => continue,
                (_, '.' | ')') if last == Some(',') => drop(out.pop()),
                (_, ':' | ';') if last == Some(' ') && !spaced => drop(out.pop()),
                _ => {}
            }
            out.push((c, i));
        }
    }
    let mut runs: Vec<Run> = runs.into_iter().map(|r| Run { text: String::new(), ..r }).collect();
    for (c, i) in out {
        runs[i].text.push(c);
    }
    runs
}

#[cfg(test)]
mod tests {
    use super::*;

    fn read(text: &str) -> String {
        text.chars().filter_map(shown).collect()
    }

    #[test]
    fn a_protected_text_reads_the_same() {
        for t in
            ["H2O2 and the DNA", "bioRxiv", "The (FLASH) effect: pH 7...", "eau : étude", "ALL CAPITALS", "", "a  b"]
        {
            assert_eq!(read(&protect(t)), t);
        }
        assert!(protect("H2O2 yields").starts_with('H'));
        assert_eq!(protect("A plain title"), "A plain title");
        assert_eq!(clean(&format!("a{}{}", protect("bioRxiv"), mark(500))), "a");
        assert_eq!((read(&mark(500)), mark(500).chars().count()), (String::new(), 2));
    }

    #[test]
    fn tidy_takes_out_only_what_the_style_wrote() {
        let t = |text: &str| tidy(vec![Run { text: text.into(), ..Run::default() }], false)[0].text.clone();
        for (raw, want) in [
            ("a.. b", "a. b"),
            ("a,. b", "a. b"),
            ("a,  2016", "a, 2016"),
            ("14 : e1", "14: e1"),
            ("(2023,) b", "(2023) b"),
            ("“T.”. x", "“T.” x"),
            ("why?. b", "why? b"),
            ("Eds., b", "Eds., b"),
        ] {
            assert_eq!(t(raw), want);
        }
        assert_eq!(read(&t(&protect("eau : étude... suite"))), "eau : étude... suite");
    }
}
