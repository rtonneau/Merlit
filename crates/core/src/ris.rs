//! RIS, the tagged lines (`AU  - Doe, Jane`) that EndNote, Zotero and the publishers export: each
//! entry as a draft for [`crate::references::import`]. An entry goes from its `TY` line to its `ER`
//! line; a line with no tag continues the one before it.

use crate::references::import::{Draft, Drafts};

/// The tag of a line and its text. `loose`: one space before the dash is enough.
fn tagged(line: &str, loose: bool) -> Option<(&str, &str)> {
    let tag = line.get(..2)?;
    let b = tag.as_bytes();
    if !b[0].is_ascii_uppercase() || !(b[1].is_ascii_uppercase() || b[1].is_ascii_digit()) {
        return None;
    }
    let rest = &line[2..];
    let text = rest.strip_prefix("  -").or_else(|| rest.strip_prefix(" -").filter(|_| loose))?;
    (text.is_empty() || text.starts_with([' ', '\t'])).then(|| (tag, text.trim()))
}

/// Where the first entry starts, in characters; None when the text has none.
pub(crate) fn first(text: &str) -> Option<usize> {
    let mut at = 0;
    for line in text.split('\n') {
        if tagged(line, true).is_some_and(|(tag, _)| tag == "TY") {
            return Some(at);
        }
        at += line.chars().count() + 1;
    }
    None
}

const NOT_CLOSED: &str = "the entry is not closed: no ER line";

/// The entries of a text whose lines end with `\n`.
pub(crate) fn drafts(text: &str) -> Drafts {
    // "ER - ..." may start a line of an abstract, so one space counts only where the file writes it so
    let loose = !text.lines().any(|l| tagged(l, false).is_some_and(|(tag, _)| tag == "TY"));
    let mut out = Drafts::new();
    let mut open: Option<(usize, Vec<(&str, String)>)> = None;
    let mut stray = false; // in lines that belong to no entry, already reported
    for (i, line) in text.split('\n').enumerate() {
        let Some((tag, text)) = tagged(line, loose) else {
            if let Some((_, last)) = open.as_mut().and_then(|(_, lines)| lines.last_mut()) {
                last.push(' ');
                last.push_str(line.trim());
            }
            continue;
        };
        match tag {
            "TY" => {
                if let Some((at, _)) = open.replace((i + 1, vec![(tag, text.to_string())])) {
                    out.push((at, Err(NOT_CLOSED.into())));
                }
                stray = false;
            }
            "ER" => {
                if let Some((at, lines)) = open.take() {
                    out.push((at, Ok(draft(&lines))));
                }
                stray = false;
            }
            _ => match &mut open {
                Some((_, lines)) => lines.push((tag, text.to_string())),
                None if !stray => {
                    out.push((i + 1, Err("the entry does not start with a TY line".into())));
                    stray = true;
                }
                None => {}
            },
        }
    }
    if let Some((at, _)) = open {
        out.push((at, Err(NOT_CLOSED.into())));
    }
    out
}

/// A name as BibTeX has it: RIS writes `Last, First, Suffix`, and a name with no comma is an
/// organisation, kept whole in braces.
fn name(text: &str) -> String {
    let parts: Vec<&str> = text.split(',').map(str::trim).filter(|p| !p.is_empty()).collect();
    match parts[..] {
        [one] if one.contains(' ') && !one.contains(['{', '}']) => format!("{{{one}}}"),
        [last, first, suffix] => format!("{last}, {suffix}, {first}"),
        _ => parts.join(", "),
    }
}

fn draft(lines: &[(&str, String)]) -> Draft {
    // the first tag of the list that has a text
    let first = |tags: &[&str]| {
        tags.iter()
            .find_map(|t| lines.iter().find(|(tag, v)| tag == t && !v.trim().is_empty()))
            .map(|(_, v)| v.trim().to_string())
    };
    let names = |tags: &[&str]| {
        let mut all: Vec<String> = Vec::new();
        for n in lines.iter().filter(|(tag, _)| tags.contains(tag)).map(|(_, v)| name(v)) {
            if !n.is_empty() && !all.contains(&n) {
                all.push(n);
            }
        }
        Some(all.join(" and "))
    };
    let kind = match first(&["TY"]).unwrap_or_default().to_uppercase().as_str() {
        "JOUR" | "EJOUR" | "JFULL" | "MGZN" | "NEWS" | "ABST" | "INPR" => "article",
        "BOOK" | "EBOOK" | "EDBOOK" => "book",
        "CHAP" | "ECHAP" | "CONF" | "CPAPER" | "ENCYC" | "DICT" => "incollection",
        "THES" if first(&["M3"]).is_some_and(|t| t.to_lowercase().contains("master")) => "mastersthesis",
        "THES" => "phdthesis",
        "RPRT" => "techreport",
        _ => "misc",
    };
    let mut fields: Vec<(&str, Option<String>)> = vec![
        ("title", first(&["TI", "T1", "CT"])),
        ("author", names(&["AU", "A1"])),
        ("year", first(&["PY", "Y1", "DA"])),
        ("volume", first(&["VL"])),
        ("number", first(&["IS"])),
        ("edition", first(&["ET"])),
        ("address", first(&["CY", "PP"])),
        (
            "doi",
            first(&["DO"])
                .or_else(|| [first(&["L3"]), first(&["M3"])].into_iter().flatten().find(|v| v.starts_with("10."))),
        ),
        ("url", first(&["UR"])),
    ];
    let pages = match (first(&["SP"]), first(&["EP"])) {
        (Some(from), Some(to)) if from != to && !from.contains(['-', '–']) => Some(format!("{from}-{to}")),
        (from, to) => from.or(to),
    };
    let publisher = first(&["PB"]);
    match kind {
        "article" => fields.extend([
            ("journal", first(&["JF", "T2", "JO", "JA", "J2", "J1"])),
            ("pages", pages),
            ("publisher", publisher),
        ]),
        "incollection" => fields.extend([
            ("booktitle", first(&["T2", "BT", "C3", "JF", "JO"])),
            ("editor", names(&["A2", "ED"])),
            ("pages", pages),
            ("series", first(&["T3"])),
            ("publisher", publisher),
            ("isbn", first(&["SN"])),
        ]),
        // SP of a whole book is its number of pages
        "book" => fields.extend([
            ("title", first(&["BT"])),
            ("editor", names(&["A2", "ED"])),
            ("series", first(&["T3", "T2"])),
            ("publisher", publisher),
            ("isbn", first(&["SN"])),
        ]),
        "phdthesis" | "mastersthesis" => fields.push(("school", publisher)),
        "techreport" => fields.extend([("institution", publisher), ("pages", pages)]),
        _ => fields.push(("publisher", publisher)),
    }
    Draft {
        kind: kind.to_string(),
        fields: fields.into_iter().filter_map(|(n, v)| Some((n.to_string(), v?))).collect(),
    }
}

#[cfg(test)]
mod tests {
    use crate::references::import::{read, Import};

    fn file(name: &str) -> String {
        std::fs::read_to_string(format!("{}/../../tests/fixture-imports/{name}", env!("CARGO_MANIFEST_DIR"))).unwrap()
    }

    fn get<'a>(import: &'a Import, i: usize, name: &str) -> Option<&'a str> {
        import.entries[i].1.field(name)
    }

    #[test]
    fn an_endnote_export_is_read_whatever_its_line_ends() {
        let text = file("endnote.ris").replace("\r\n", "\n");
        let i = read(text.as_bytes()).unwrap();
        assert_eq!((i.format, i.entries.len(), i.unreadable.len()), ("RIS", 3, 0));
        assert_eq!(
            get(&i, 0, "author"),
            Some("Müller, Jane Q. and Doe, Jr., John and {Nowhere Institute of Physics and Chemistry}")
        );
        // a title over two lines, and an abstract line that looks like an end
        assert_eq!(get(&i, 0, "title"), Some("A title that goes on over the next line"));
        assert_eq!(
            (get(&i, 0, "journal"), get(&i, 0, "pages"), get(&i, 0, "year")),
            (Some("Journal of Invented Chemistry"), Some("101-109"), Some("2030"))
        );
        assert_eq!(
            (i.entries[1].1.kind.as_str(), get(&i, 1, "booktitle"), get(&i, 1, "editor")),
            ("incollection", Some("The Big Book of Nothing"), Some("Roe, R."))
        );
        assert_eq!(
            (i.entries[2].1.kind.as_str(), get(&i, 2, "school")),
            ("mastersthesis", Some("University of Nowhere"))
        );
        let crlf = format!("\u{feff}{}", text.replace('\n', "\r\n"));
        assert_eq!(read(crlf.as_bytes()).unwrap(), i);
    }

    #[test]
    fn a_zotero_export_is_read() {
        let i = read(file("zotero.ris").as_bytes()).unwrap();
        assert_eq!(i.entries.len(), 2);
        // a range given whole in SP; the DOI as a link
        assert_eq!(
            (get(&i, 0, "pages"), get(&i, 0, "doi"), get(&i, 0, "number")),
            (Some("5-17"), Some("10.99999/zot.7"), Some("2"))
        );
        assert_eq!((i.entries[1].1.kind.as_str(), i.entries[1].1.missing().is_empty()), ("misc", true));
        assert_eq!(get(&i, 1, "doi"), Some("10.99999/from.url"));
    }

    #[test]
    fn an_entry_that_is_not_whole_is_named_and_the_others_are_read() {
        let text = "AU  - Lost, A.\nTI  - No type\nER  - \n\nTY  - JOUR\nTI  - Open\n\nTY  - JOUR\nTI  - Good\nER  -\nTY  - JOUR\nAU  - Doe, J.\nER  - \nTY  - BOOK\nTI  - Cut";
        let i = read(text.as_bytes()).unwrap();
        assert_eq!(i.entries.iter().map(|(l, _)| *l).collect::<Vec<_>>(), [8]);
        assert_eq!(i.unreadable.iter().map(|(l, _)| *l).collect::<Vec<_>>(), [1, 5, 11, 14]);
        // one space before the dash, where the whole file has it so
        assert_eq!(read(b"TY - JOUR\nTI - T\nER - ").unwrap().entries.len(), 1);
    }
}
