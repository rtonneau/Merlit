//! Every bundled style against its stored expected output.
//!
//! `works.bib` and `document.json` are made up. `expected/<style>.txt` was written by citeproc-js 2.5.0, the
//! reference CSL processor, with the CSL file of the same version, from the same works as CSL-JSON written by
//! hand: never write it from this crate's own output. Accepted differences are
//! in `ACCEPTED`, besides the space before the tab after a number and the brackets of IEEE (`one_bracket`). It holds a line per citation, then a line `key: entry` per
//! bibliography entry.

use merlit_cite::{format, styles, Citation, CitedWork, Formatted, Run, Style, Work};
use merlit_core::document_citation::WorkDetails;
use merlit_core::source::MemSource;

/// `(style, citeproc-js, ours)`: where ours is right too. Chicago keeps given names as they are, and `J.-F.` is one;
/// both manuals write prepositions of five letters and more with a capital.
const ACCEPTED: [(&str, &str, &str); 3] = [
    ("chicago-author-date", "J. F. Germond", "J.-F. Germond"),
    ("chicago-author-date", "Steps towards", "Steps Towards"),
    ("acs", "Steps towards", "Steps Towards"),
];

fn marked(runs: &[Run]) -> String {
    runs.iter()
        .map(|r| {
            [(r.small_caps, "sc"), (r.superscript, "sup"), (r.bold, "b"), (r.italic, "i")]
                .iter()
                .filter(|(on, _)| *on)
                .fold(r.text.clone(), |t, (_, tag)| format!("<{tag}>{t}</{tag}>"))
        })
        .collect()
}

fn text(f: &Formatted) -> String {
    let citations = f.citations.iter().map(|c| marked(c) + "\n");
    let entries = f.bibliography.iter().map(|b| format!("{}: {}\n", b.key, marked(&b.runs)));
    citations.chain(["\n".to_string()]).chain(entries).collect()
}

/// The citations of the official IEEE style, each with one pair of brackets around it, `[1], [3]` is `[1, 3]`, and with
/// the ranges of `document.json`.
fn one_bracket(expected: &str) -> String {
    let (citations, bibliography) = expected.split_once("\n\n").unwrap();
    let ranges = |c: String| {
        [
            ("1, 2, 3]", "1–3]"),
            ("4, 5, 6, 7, 8]", "4–8]"),
            ("20, 21, 22]", "20–22]"),
            ("but see 5, 6, 7, 8]", "but see 5–8]"),
        ]
        .iter()
        .fold(c, |c, (a, b)| c.replace(a, b))
    };
    let citations: Vec<String> =
        citations.lines().map(|c| ranges(format!("[{}]", c.replace(['[', ']'], "")))).collect();
    format!("{}\n\n{bibliography}", citations.join("\n"))
}

fn works() -> Vec<Work> {
    merlit_core::references::parse(include_str!("works.bib")).unwrap().list().iter().map(Work::from).collect()
}

#[test]
fn every_bundled_style_writes_what_the_reference_processor_writes() {
    let document: Vec<Citation> = serde_json::from_str::<Vec<Citation>>(include_str!("document.json")).unwrap();
    let mut wrong = String::new();
    for s in styles::bundled() {
        let expected =
            std::fs::read_to_string(format!("{}/tests/expected/{}.txt", env!("CARGO_MANIFEST_DIR"), s.id)).unwrap();
        let expected =
            ACCEPTED.iter().filter(|a| a.0 == s.id).fold(expected.replace(" \t", "\t"), |t, (_, theirs, ours)| {
                assert!(t.contains(theirs), "no longer needed: {theirs}");
                t.replace(theirs, ours)
            });
        let expected = if s.id == "ieee" { one_bracket(&expected) } else { expected };
        let got = text(&format(&styles::load(&MemSource::new(), &s.id).unwrap(), &works(), &document).unwrap());
        for (i, (want, got)) in expected.lines().zip(got.lines()).enumerate().filter(|(_, (a, b))| a != b) {
            wrong += &format!("{} line {}\n  want {want}\n  got  {got}\n", s.id, i + 1);
        }
        assert_eq!(expected.lines().count(), got.lines().count(), "{}", s.id);
    }
    assert!(wrong.is_empty(), "{wrong}");
}

/// scenario: word-citations/Several works in one citation
#[test]
fn ieee_puts_the_works_of_a_citation_in_one_pair_of_brackets() {
    let style = styles::load(&MemSource::new(), "ieee").unwrap();
    let f = format(
        &style,
        &works(),
        &[
            cite(&["Doe_2015"]),
            cite(&["Poe_2017"]),
            cite(&["Doe_2015", "Vale_2012", "Roe_2016"]),
            cite(&["Roe_2016", "Doe_2015", "Vale_2012", "Poe_2017"]),
        ],
    )
    .unwrap();
    assert_eq!(f.citations.iter().map(|c| marked(c)).collect::<Vec<_>>(), ["[1]", "[2]", "[1, 3, 4]", "[1–4]"]);
}

#[test]
fn the_details_a_document_carries_give_the_same_text() {
    let document: Vec<Citation> = serde_json::from_str(include_str!("document.json")).unwrap();
    let carried = |w: &Work| Work { fields: WorkDetails::to_carry(&w.kind, &w.fields).fields, ..w.clone() };
    let copies: Vec<Work> = works().iter().map(carried).collect();
    for s in styles::bundled() {
        let style = styles::load(&MemSource::new(), &s.id).unwrap();
        assert_eq!(format(&style, &copies, &document), format(&style, &works(), &document), "{}", s.id);
    }
}

#[test]
fn the_bundled_styles_are_these_and_each_is_credited() {
    let all = styles::bundled();
    let ids: Vec<&str> = all.iter().map(|s| s.id.as_str()).collect();
    assert_eq!(
        ids,
        [
            "vancouver",
            "ieee",
            "apa",
            "chicago-author-date",
            "harvard",
            "elsevier-numeric",
            "elsevier-harvard",
            "nature",
            "acs",
            "springer-basic"
        ]
    );
    let readme = include_str!("../../../README.md");
    for s in &all {
        assert!(s.bundled && !s.name.is_empty() && s.credit.contains("CC BY-SA 3.0"), "{s:?}");
        let authors = s.credit.split(';').next().unwrap();
        assert!(
            !authors.is_empty() && readme.contains(&s.name) && readme.contains(authors),
            "README does not credit {s:?}"
        );
    }
}

/// A style whose citations are `body`.
fn csl(body: &str) -> String {
    format!(
        "<?xml version=\"1.0\" encoding=\"utf-8\"?>\n<style xmlns=\"http://purl.org/net/xbiblio/csl\" class=\"in-text\" version=\"1.0\"><info><title>My journal</title>\
         <author><name>Jane Doe</name></author><id>my</id><updated>2020-01-01T00:00:00+00:00</updated></info>{body}</style>"
    )
}

const PLAIN: &str = "<citation><layout prefix=\"(\" suffix=\")\" delimiter=\"; \"><names variable=\"author\"><name form=\"short\" font-variant=\"small-caps\"/></names></layout></citation>";

fn cite(keys: &[&str]) -> Citation {
    Citation { items: keys.iter().map(|k| CitedWork { key: k.to_string(), ..CitedWork::default() }).collect() }
}

#[test]
fn the_users_styles_are_read_from_the_data_root() {
    let mut src = MemSource::new();
    src.insert("styles/my.csl", csl(PLAIN))
        .insert("styles/broken.csl", "<html/>")
        .insert("styles/notes.txt", "x")
        .insert("secret.csl", csl(PLAIN));
    let (all, unusable) = styles::list(&src);
    let mine = all.last().unwrap();
    assert_eq!(
        (mine.id.as_str(), mine.name.as_str(), mine.credit.as_str(), mine.bundled),
        ("my.csl", "My journal", "Jane Doe", false)
    );
    assert_eq!(all.len(), styles::bundled().len() + 1);
    assert_eq!(unusable, [("broken.csl".to_string(), "the file is not a CSL style".to_string())]);
    let f = format(&styles::load(&src, "my.csl").unwrap(), &works(), &[cite(&["Doe_2015"])]).unwrap();
    assert_eq!(text(&f), "(<sc>Doe, Roe</sc>)\n\n");
    // the id comes from a document: it reaches no other file
    for id in ["../secret.csl", "secret.csl", "styles/my.csl", "my", ""] {
        assert!(styles::load(&src, id).unwrap_err().contains("is not on this computer"), "{id}");
    }
}

/// scenario: word-citations/Unusable style file is refused
#[test]
fn an_unusable_style_file_is_refused_with_the_reason() {
    let macros = |n: usize| {
        (0..n)
            .map(|i| format!("<macro name=\"m{i}\"><text macro=\"m{0}\"/><text macro=\"m{0}\"/></macro>", i + 1))
            .collect::<String>()
    };
    let parent = "<style xmlns=\"http://purl.org/net/xbiblio/csl\" version=\"1.0\"><info><title>T</title><id>t</id>\
                  <link href=\"http://www.zotero.org/styles/apa\" rel=\"independent-parent\"/><updated>2020-01-01T00:00:00+00:00</updated></info></style>";
    for (file, why) in [
        (String::new(), "no citation format"),
        ("<html><body/></html>".into(), "not a CSL style"),
        ("@article{a, title = {b}}".into(), "not a CSL style"),
        (csl(""), "no citation format"),
        (csl("<citation><layout>"), "not a valid CSL style"),
        (csl("<citation><layout><text variable=\"nothing\"/></layout></citation>"), "not a valid CSL style"),
        (csl("<citation><layout><text variable=\"note\"/></layout></citation>"), "writes no citation"),
        (csl("<citation><layout><text macro=\"gone\"/></layout></citation>"), "calls the macro 'gone', which it does not have"),
        (csl("<macro name=\"a\"><text macro=\"b\"/></macro><macro name=\"b\"><text macro=\"a\"/></macro><citation><layout><text macro=\"a\"/></layout></citation>"), "calls itself"),
        (csl(&format!("{}<macro name=\"m60\"><text variable=\"title\"/></macro><citation><layout><text macro=\"m0\"/></layout></citation>", macros(60))), "too complex"),
        (csl(&format!("<citation><layout>{}{}</layout></citation>", "<group>".repeat(50_000), "</group>".repeat(50_000))), "too complex"),
        (format!("<!DOCTYPE style [<!ENTITY a \"x\">]>{}", csl(PLAIN)), "document type"),
        (parent.to_string(), "refers to its parent style http://www.zotero.org/styles/apa"),
    ] {
        let got = Style::parse("f.csl", file.as_bytes()).unwrap_err();
        assert!(got.contains(why), "{got}\n  wanted: {why}");
    }
    assert!(Style::parse("f.csl", &[0xff, 0xfe]).unwrap_err().contains("UTF-8"));
    assert!(Style::parse("f.csl", &vec![b' '; 3_000_000]).unwrap_err().contains("too large"));
    assert!(Style::parse("f.csl", csl(PLAIN).as_bytes()).is_ok());
}

#[test]
fn a_document_that_cannot_be_formatted_is_an_error() {
    let style = styles::load(&MemSource::new(), "apa").unwrap();
    assert!(format(&style, &works(), &[cite(&["Doe_2015"]), cite(&["Gone_1999"])])
        .unwrap_err()
        .contains("citation 2 cites 'Gone_1999'"));
    assert!(format(&style, &works(), &[cite(&[])]).unwrap_err().contains("no work"));
    let twice = [works(), works()].concat();
    assert!(format(&style, &twice, &[]).unwrap_err().contains("two works"));
    assert_eq!(format(&style, &works(), &[]).unwrap().citations.len(), 0);
}

#[test]
fn odd_details_never_stop_the_formatting() {
    let odd = [
        "",
        "{",
        "}}}",
        "\\",
        "{{{",
        "-",
        "--",
        "99999999999999999999",
        "1-99999999999999999999",
        "\u{F0041}\u{E0101}",
        "a\tb\u{0}",
        "<i>",
        "$$$",
        "and",
        ", ,",
        "é\u{301}\u{202e}",
    ];
    let fields =
        ["author", "editor", "title", "journal", "year", "month", "volume", "number", "pages", "edition", "doi", "url"];
    let mut all = Vec::new();
    for (i, value) in odd.iter().enumerate() {
        for kind in ["article", "book", "incollection", "misc", "nonsense"] {
            let fields = fields.iter().map(|f| (f.to_string(), value.to_string())).collect();
            all.push(Work { key: format!("{kind}{i}"), kind: kind.into(), fields });
        }
    }
    let mut cites: Vec<Citation> = all.iter().map(|w| cite(&[&w.key])).collect();
    for (c, value) in cites.iter_mut().zip(odd.iter().cycle()) {
        let odd = Some(value.to_string());
        c.items[0] = CitedWork { page: odd.clone(), prefix: odd.clone(), suffix: odd, ..c.items[0].clone() };
    }
    for s in styles::bundled() {
        let f = format(&styles::load(&MemSource::new(), &s.id).unwrap(), &all, &cites)
            .unwrap_or_else(|e| panic!("{}: {e}", s.id));
        assert_eq!((f.citations.len(), f.bibliography.len()), (cites.len(), all.len()), "{}", s.id);
    }
}

#[test]
fn one_person_with_initials_and_with_a_full_name_is_not_told_apart() {
    let work = |key: &str, author: &str| Work {
        key: key.into(),
        kind: "article".into(),
        fields: [("author", author), ("title", key), ("year", "2013")]
            .map(|(n, v)| (n.to_string(), v.to_string()))
            .into(),
    };
    let works = [work("A", "Champion C."), work("B", "Champion, Christophe"), work("C", "Champion, Anna")];
    let f =
        format(&styles::load(&MemSource::new(), "apa").unwrap(), &works, &[cite(&["A"]), cite(&["B"]), cite(&["C"])])
            .unwrap();
    assert_eq!(
        text(&f).lines().take(3).collect::<Vec<_>>(),
        ["(C. Champion, 2013a)", "(C. Champion, 2013b)", "(A. Champion, 2013)"]
    );
}

#[test]
fn a_users_style_collapses_years_and_ranges() {
    let year = "<names variable=\"author\"><name form=\"short\"/></names><date prefix=\" \" variable=\"issued\"><date-part name=\"year\"/></date>";
    let years = csl(&format!(
        "<citation collapse=\"year-suffix\" year-suffix-delimiter=\",\" after-collapse-delimiter=\" / \" disambiguate-add-year-suffix=\"true\"><layout delimiter=\"; \">{year}</layout></citation>\
         <bibliography><layout><text variable=\"title\"/></layout></bibliography>"
    ));
    let style = Style::parse("f.csl", years.as_bytes()).unwrap();
    let f = format(&style, &works(), &[cite(&["Zola_2020", "Zola_2020a", "Vale_2012", "Doe_2015"])]).unwrap();
    assert_eq!(marked(&f.citations[0]), "Zola, de Vroe 2020a,b / Vale 2012; Doe, Roe 2015");
    let numbers = csl("<citation collapse=\"citation-number\" after-collapse-delimiter=\"; \"><layout delimiter=\",\" font-weight=\"bold\"><text variable=\"citation-number\"/></layout></citation>");
    let style = Style::parse("f.csl", numbers.as_bytes()).unwrap();
    let f = format(
        &style,
        &works(),
        &[
            cite(&["Doe_2015", "Poe_2017", "Vale_2012"]),
            cite(&["Roe_2016"]),
            cite(&["Doe_2015", "Poe_2017", "Vale_2012", "Doe_2015"]),
        ],
    )
    .unwrap();
    assert_eq!(f.citations.iter().map(|c| marked(c)).collect::<Vec<_>>(), ["<b>1–3</b>", "<b>4</b>", "<b>1–3; 1</b>"]);
}

#[test]
fn a_document_is_exchanged_as_json() {
    let json = r#"{"items":[{"key":"k","page":"3","hide_author":true}]}"#;
    let citation: Citation = serde_json::from_str(json).unwrap();
    assert_eq!(serde_json::to_string(&citation).unwrap(), json);
    assert_eq!(
        serde_json::to_string(&Run { text: "x".into(), italic: true, ..Run::default() }).unwrap(),
        r#"{"text":"x","italic":true}"#
    );
}
