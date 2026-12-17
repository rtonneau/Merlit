//! The EndNote converter on made-up documents, built here: no real document is in this repository.

use std::collections::BTreeMap;
use std::io::{Cursor, Read, Write};

use base64::engine::general_purpose::STANDARD;
use base64::Engine;
use merlit_core::document_citation::{DocumentCitation, DocumentField, Look, VERSION};
use merlit_core::index::Card;
use merlit_core::references::{parse, References};
use merlit_word::endnote::{convert, Conversion};
use quick_xml::events::Event;
use zip::write::SimpleFileOptions;
use zip::{CompressionMethod, ZipArchive, ZipWriter};

const DOE: &str = include_str!("data/doe.xml");
const TWO: &str = include_str!("data/two.xml");
const NS: &str = "xmlns:w=\"http://schemas.openxmlformats.org/wordprocessingml/2006/main\"";
const SECTION: &str = "<w:sectPr><w:pgSz w:w=\"11906\"/></w:sectPr>";

// ---- Making documents ----

fn zipped(parts: &[(&str, &[u8])]) -> Vec<u8> {
    let mut zip = ZipWriter::new(Cursor::new(Vec::new()));
    for (name, bytes) in parts {
        let method = if name.ends_with(".png") { CompressionMethod::Stored } else { CompressionMethod::Deflated };
        zip.start_file(*name, SimpleFileOptions::default().compression_method(method)).unwrap();
        zip.write_all(bytes).unwrap();
    }
    zip.finish().unwrap().into_inner()
}

/// A Word file with this body, and more parts such as `footnotes`.
fn docx(body: &str, more: &[(&str, &str)]) -> Vec<u8> {
    const TYPE: &str = "application/vnd.openxmlformats-officedocument.wordprocessingml";
    let part = |n: &str| {
        format!("<Override PartName=\"/word/{n}.xml\" ContentType=\"{TYPE}.{}+xml\"/>", n.trim_end_matches('1'))
    };
    let types = format!(
        "<?xml version=\"1.0\"?><Types xmlns=\"http://schemas.openxmlformats.org/package/2006/content-types\"><Default Extension=\"xml\" ContentType=\"application/xml\"/>\
         <Override PartName=\"/word/document.xml\" ContentType=\"{TYPE}.document.main+xml\"/>{}</Types>",
        more.iter().map(|(n, _)| part(n)).collect::<String>()
    );
    let document = format!("<?xml version=\"1.0\" encoding=\"UTF-8\" standalone=\"yes\"?>\r\n<w:document {NS}><w:body>{body}{SECTION}</w:body></w:document>");
    let more: Vec<(String, String)> =
        more.iter().map(|(n, x)| (format!("word/{n}.xml"), format!("<w:part {NS}>{x}</w:part>"))).collect();
    let mut parts: Vec<(&str, &[u8])> = vec![
        ("[Content_Types].xml", types.as_bytes()),
        ("word/document.xml", document.as_bytes()),
        ("word/styles.xml", b"<w:styles xmlns:w='x'> odd  &#65; </w:styles>"),
        ("word/media/image1.png", &[0, 159, 146, 150]),
    ];
    parts.extend(more.iter().map(|(n, x)| (n.as_str(), x.as_bytes())));
    zipped(&parts)
}

fn escaped(text: &str) -> String {
    text.replace('&', "&amp;").replace('<', "&lt;").replace('>', "&gt;").replace('"', "&quot;").replace('é', "&#233;")
}

fn mark(kind: &str, inner: &str) -> String {
    if inner.is_empty() {
        return format!("<w:r><w:fldChar w:fldCharType=\"{kind}\"/></w:r>");
    }
    format!("<w:r><w:fldChar w:fldCharType=\"{kind}\">{inner}</w:fldChar></w:r>")
}

fn run(text: &str) -> String {
    format!("<w:r><w:rPr><w:b/><w:color w:val=\"FF0000\"/></w:rPr><w:t xml:space=\"preserve\">{text}</w:t></w:r>")
}

fn p(inner: &str) -> String {
    format!("<w:p>{inner}</w:p>")
}

fn code(text: &str) -> String {
    format!("<w:r><w:instrText xml:space=\"preserve\">{}</w:instrText></w:r>", escaped(text))
}

/// The details in the code, split over runs as Word does.
fn inline(xml: &str, result: &str) -> String {
    let all: Vec<char> = format!(" ADDIN EN.CITE {}", xml.trim_end()).chars().collect();
    let codes: String = all.chunks(40).map(|c| code(&c.iter().collect::<String>())).collect();
    format!("{}{codes}{}{result}{}", mark("begin", ""), mark("separate", ""), mark("end", ""))
}

/// The details in the data of the field, as EndNote writes it: an inner field repeats them.
fn in_data(bytes: &[u8], result: &str) -> String {
    let text = STANDARD.encode(bytes);
    let lines: Vec<&str> =
        text.trim_end_matches('=').as_bytes().chunks(76).map(|l| std::str::from_utf8(l).unwrap()).collect();
    let data = format!("<w:fldData xml:space=\"preserve\">{}</w:fldData>", lines.join("\r\n"));
    let inner = format!("{}{}{}", mark("begin", &data), code(" ADDIN EN.CITE.DATA "), mark("end", ""));
    format!(
        "{}{}{inner}{}{result}{}",
        mark("begin", &data),
        code(" ADDIN EN.CITE "),
        mark("separate", ""),
        mark("end", "")
    )
}

/// EndNote's list of works: the end of its field has a paragraph of its own.
fn list(entries: &[&str]) -> String {
    let (first, rest) = entries.split_first().unwrap();
    let style = "<w:pPr><w:pStyle w:val=\"EndNoteBibliography\"/></w:pPr>";
    let rest: String = rest.iter().map(|e| p(&format!("{style}{}", run(e)))).collect();
    format!(
        "{}{rest}{}",
        p(&format!("{style}{}{}{}{}", mark("begin", ""), code(" ADDIN EN.REFLIST "), mark("separate", ""), run(first))),
        p(&mark("end", ""))
    )
}

// ---- Reading what came out ----

fn part(file: &[u8], name: &str) -> String {
    let mut out = String::new();
    ZipArchive::new(Cursor::new(file)).unwrap().by_name(name).unwrap().read_to_string(&mut out).unwrap();
    out
}

fn document(c: &Conversion) -> String {
    part(&c.document, "word/document.xml")
}

/// Each Merlit citation of a part as the pane reads it: the code of the field names it, the data is JSON in UTF-16.
fn ours(xml: &str) -> Vec<DocumentCitation> {
    let mut reader = quick_xml::Reader::from_str(xml);
    let (mut out, mut data, mut within) = (Vec::new(), String::new(), String::new());
    let name = serde_json::to_value(DocumentField::Citation).unwrap();
    loop {
        match reader.read_event().unwrap() {
            Event::Start(e) => within = String::from_utf8(e.local_name().as_ref().to_vec()).unwrap(),
            Event::Text(t) if within == "fldData" => data = t.decode().unwrap().into_owned(),
            Event::Text(t) if within.ends_with("nstrText") => {
                let words = t.decode().unwrap().into_owned();
                if words.split_whitespace().collect::<Vec<_>>() != ["ADDIN", name.as_str().unwrap()] {
                    continue;
                }
                assert!(data.ends_with('\n') && data.lines().all(|l| l.len() <= 76), "Word cuts other data");
                let bytes = STANDARD.decode(data.split_whitespace().collect::<String>()).unwrap();
                let units: Vec<u16> = bytes.as_chunks().0.iter().map(|b| u16::from_le_bytes(*b)).collect();
                let read: DocumentCitation = serde_json::from_str(&String::from_utf16(&units).unwrap()).unwrap();
                assert!(
                    read.version == VERSION && !read.items.is_empty() && read.items.iter().all(|i| i.work.is_some())
                );
                out.push(read);
            }
            Event::End(_) => within.clear(),
            Event::Eof => return out,
            _ => {}
        }
    }
}

/// The text of a piece of XML without its tags and codes, paragraphs on lines.
fn visible(xml: &str) -> String {
    let mut out = String::new();
    for piece in xml.split('<') {
        match piece.split_once('>') {
            Some((tag, text)) if tag.starts_with("w:t ") => out.push_str(text),
            Some(("/w:p", _)) => out.push('\n'),
            _ => {}
        }
    }
    out
}

fn no_base(file: &[u8]) -> Conversion {
    convert(file, &[], &References::default()).unwrap()
}

fn refused(file: &[u8]) -> String {
    convert(file, &[], &References::default()).unwrap_err()
}

fn card(front: &str) -> Card {
    Card { fm: merlit_core::frontmatter::parse_check(&format!("---\n{front}\n---\n")).unwrap(), folder: "paper".into() }
}

// ---- Tests ----

#[test]
fn both_forms_are_converted_in_the_text_and_the_notes() {
    let shown = "(see Doe and Roe, 2019, p. 12-14 for details)";
    let body = p(&format!("{}{}{}", run("Before "), inline(DOE, &run(shown)), run(" after.")));
    let foot = format!(
        "<w:footnote w:id=\"1\">{}</w:footnote>",
        p(&in_data(TWO.as_bytes(), &run("(2001; Institute 2011, 3)")))
    );
    let end = format!("<w:endnote w:id=\"1\">{}</w:endnote>", p(&in_data(DOE.as_bytes(), &run(shown))));
    let c = no_base(&docx(&body, &[("footnotes", &foot), ("endnotes", &end)]));
    assert_eq!((c.converted, &c.left[..], c.asks.len(), &c.list_kept), (3, &[][..], 0, &None));

    let text = document(&c);
    let cites = ours(&text);
    let doe = &cites[0].items[0];
    assert_eq!((cites.len(), cites[0].text.as_str()), (1, shown));
    assert_eq!(
        (doe.prefix.as_deref(), doe.suffix.as_deref(), doe.page.as_deref(), doe.hide_author),
        (Some("see"), Some("for details"), Some("12-14"), false)
    );
    let fields = &doe.work.as_ref().unwrap().fields;
    let want = [
        ("author", "Doe, Jane and Roe, R."),
        ("doi", "10.1000/DOE.7"),
        ("journal", "Journal of Made Up Results"),
        ("number", "2"),
        ("pages", "101-110"),
        ("title", "Yield of H2O2 & é < 5"),
        ("url", "https://example.org/doe"),
        ("volume", "4"),
        ("year", "2019"),
    ];
    assert_eq!(fields.iter().map(|(n, v)| (n.as_str(), v.as_str())).collect::<Vec<_>>(), want);
    // the text and its formatting stay, nothing of EndNote does
    assert_eq!(visible(&text), format!("Before {shown} after.\n"));
    assert!(text.contains(&run(shown)) && !text.contains("EN.CITE") && !text.contains("EndNote"), "{text}");

    let foot = &ours(&part(&c.document, "word/footnotes.xml"))[0].items;
    let items: Vec<_> = foot.iter().map(|i| (i.key.as_str(), i.hide_author, i.page.as_deref())).collect();
    assert_eq!(items, [("Vau_2001", true, None), ("Nothing_2011", false, Some("3"))]);
    assert_eq!(foot[1].work.as_ref().unwrap().fields["author"], "{Institute of Nothing}");
    assert_eq!(ours(&part(&c.document, "word/endnotes.xml"))[0].items[0].key, "Doe_2019");
    // each work once, and as `references.bib` can hold it
    let mut refs = References::default();
    c.to_add.iter().for_each(|r| refs.add(r.clone()).unwrap());
    assert_eq!(parse(&refs.dump()).unwrap(), refs);
    assert_eq!(c.to_add.iter().map(|r| r.key.as_str()).collect::<Vec<_>>(), ["Doe_2019", "Vau_2001", "Nothing_2011"]);
    assert!(!refs.dump().contains("Ann") && !refs.dump().contains("private"));
}

#[test]
fn works_are_matched_by_doi_else_by_title_and_year() {
    let file = docx(&p(&format!("{}{}", inline(DOE, &run("(a)")), in_data(TWO.as_bytes(), &run("(b)")))), &[]);
    let cards = [card("key: Paper_1\ntitle: Another title\nyear: 2018\ndoi: 10.1000/doe.7")];
    let refs =
        parse("@book{Own_Key, title={A Made Up Book}, year={2001}}\n@book{Nothing_2011, title={Z}, year={2011}}\n")
            .unwrap();
    let c = convert(&file, &cards, &refs).unwrap();
    let matched: Vec<_> =
        c.matched.iter().map(|m| (m.work.key.as_str(), m.work.paper.as_deref(), m.work.same_doi)).collect();
    assert_eq!(matched, [("Paper_1", Some("paper"), true), ("Own_Key", None, false)]);
    assert_eq!(c.matched[1].title, "A made up book");
    // a key of the base is not given to another work
    assert_eq!(c.to_add.iter().map(|r| r.key.as_str()).collect::<Vec<_>>(), ["Nothing_2011a"]);
    let keys: Vec<_> = ours(&document(&c)).iter().flat_map(|d| d.items.iter().map(|i| i.key.clone())).collect();
    assert_eq!(keys, ["Paper_1", "Own_Key", "Nothing_2011a"]);
}

/// scenario: word-citations/Unreadable EndNote citation
#[test]
fn an_unreadable_citation_stays_as_it_was_and_is_listed() {
    let no_record = "<EndNote><Cite><Author>Doe</Author><RecNum>3</RecNum></Cite></EndNote>";
    let half = DOE.replace("</EndNote>", "<Cite><Author>No Record</Author></Cite></EndNote>");
    let whole = inline(DOE, &run("(deleted)"));
    let bad = [
        in_data(no_record.as_bytes(), &run("(no record)")),
        in_data(&DOE.as_bytes()[..400], &run("(cut)")),
        in_data(half.as_bytes(), &run("(half)")),
        inline(
            "<EndNote><Cite><record><titles><title>&x;</title></titles></record></Cite></EndNote>",
            &run("(entity)"),
        ),
        inline("<EndNote><Cite><record><volume>1</volume></record></Cite></EndNote>", &run("(no title)")),
        inline(DOE, ""),
        inline(
            DOE,
            &format!(
                "{}{}{}{}{}",
                mark("begin", ""),
                code(" PAGE "),
                mark("separate", ""),
                run("(field)"),
                mark("end", "")
            ),
        ),
        format!("{}<w:del w:id=\"1\">{}</w:del>", whole.strip_suffix(&mark("end", "")).unwrap(), mark("end", "")),
        whole.strip_suffix(&mark("end", "")).unwrap().to_string(),
    ];
    for (i, citation) in bad.iter().enumerate() {
        let good = p(&in_data(TWO.as_bytes(), &run("(good)")));
        let c = no_base(&docx(&format!("{}{good}{}", p(citation), list(&["Doe. Entry."])), &[]));
        let text = document(&c);
        assert_eq!((c.converted, c.left.len(), ours(&text).len()), (1, 1, 1), "{i}");
        assert!(text.contains(citation), "{i}: it changed");
        assert!(!c.left[0].why.is_empty() && c.left[0].place == "the text");
        assert!(
            !c.to_add.iter().any(|r| r.key.starts_with("Doe")),
            "{i}: a work of a citation that stays is not added"
        );
        // the list stays too, after an empty Document bibliography
        assert!(text.contains(&list(&["Doe. Entry."])), "{i}");
        let at = text.find("MERLIT.BIBLIOGRAPHY").unwrap();
        assert!(at < text.find("EN.REFLIST").unwrap() && c.list_kept.is_some());
    }
}

#[test]
fn citations_of_headers_text_boxes_and_comments_are_listed() {
    let cite = in_data(DOE.as_bytes(), &run("(Doe)"));
    let mc = "xmlns:mc=\"http://schemas.openxmlformats.org/markup-compatibility/2006\"";
    let boxed = format!("<w:pict><w:txbxContent>{}</w:txbxContent></w:pict>", p(&cite));
    // Word writes a text box twice
    let text_box = format!("<w:r><mc:AlternateContent {mc}><mc:Choice Requires=\"wps\">{boxed}</mc:Choice><mc:Fallback>{boxed}</mc:Fallback></mc:AlternateContent></w:r>");
    // the box stands inside the text of a citation
    let around = inline(TWO, &format!("{}{text_box}{}", run("(V"), run("au)")));
    let header = p(&cite);
    let c = no_base(&docx(
        &p(&around),
        &[("header1", &header), ("comments", &format!("<w:comment w:id=\"0\">{header}</w:comment>"))],
    ));
    let left: Vec<_> = c.left.iter().map(|l| (l.text.as_str(), l.place)).collect();
    // the citation around the box is left too: a box is no text, and the update would remove it
    assert_eq!(
        left,
        [("(Vau)", "the text"), ("(Doe)", "a text box"), ("(Doe)", "a header or footer"), ("(Doe)", "a comment")]
    );
    let text = document(&c);
    assert_eq!((c.converted, ours(&text).len()), (0, 0));
    assert!(text.contains(&text_box) && part(&c.document, "word/header1.xml").contains(&header));
}

#[test]
fn a_citation_keeps_its_place_in_links_tables_and_tracked_changes() {
    let link = format!("<w:hyperlink w:anchor=\"_ENREF_7\" w:tooltip=\"Doe\">{}</w:hyperlink>", run("Doe 2019"));
    let field_link = format!(
        "{}{}{}{}{}",
        mark("begin", ""),
        code(" HYPERLINK \\l \"_ENREF_7\" "),
        mark("separate", ""),
        run("Doe 2019"),
        mark("end", "")
    );
    let linked = |l: &str| inline(DOE, &format!("{}{l}{}", run("("), run(")")));
    let inserted = format!("<w:ins w:id=\"1\" w:author=\"A\">{}</w:ins>", linked(&link));
    let deleted = format!("<w:del w:id=\"2\">{}</w:del>", inline(DOE, &run("(old)")));
    let deleted =
        deleted.replace("w:instrText", "w:delInstrText").replace("w:t>", "w:delText>").replace("<w:t ", "<w:delText ");
    let table = format!("<w:tbl><w:tr><w:tc>{}</w:tc></w:tr></w:tbl>", p(&linked(&field_link)));
    // a field over two paragraphs, and one written as one element
    let long = inline(DOE, &format!("{}</w:p><w:p>{}", run("(Doe "), run("2019)")));
    let simple = format!(
        "<w:fldSimple w:instr=\" ADDIN EN.CITE {}\">{}</w:fldSimple>",
        escaped(DOE.trim_end()),
        run("(simple)")
    );
    let web = format!("<w:hyperlink w:anchor=\"mine\">{}</w:hyperlink>", inline(DOE, &run("(x)")));
    let body = format!("{}{}{table}{}{}{}", p(&inserted), p(&deleted), p(&long), p(&simple), p(&web));
    let c = no_base(&docx(&body, &[]));
    let text = document(&c);
    assert_eq!(c.left, []);
    assert_eq!(ours(&text).len(), 6);
    // what is seen is not what EndNote wrote (`DisplayText` of the data), so each is asked about
    assert_eq!(c.asks, ["(Doe 2019)", "(old)", "(Doe 2019)", "(Doe 2019)", "(simple)", "(x)"]);
    assert!(!text.contains("_ENREF") && !text.contains("fldSimple") && text.contains("w:anchor=\"mine\""));
    let deleted = &text[text.find("<w:del ").unwrap()..text.find("</w:del>").unwrap()];
    assert!(
        deleted.contains("<w:delInstrText xml:space=\"preserve\"> ADDIN MERLIT.CITE ")
            && !deleted.contains("w:instrText")
    );
    for what in ["begin", "separate", "end"] {
        assert_eq!(text.matches(&format!("w:fldCharType=\"{what}\"")).count(), 6, "{what}");
    }
}

#[test]
fn the_list_of_works_becomes_the_bibliography_at_its_place() {
    let cite = p(&inline(DOE, &run("(Doe)")));
    let sdt = "<w:sdt><w:sdtPr><w:alias w:val=\"Merlit bibliography\"/><w:tag w:val=\"MERLIT.BIBLIOGRAPHY\"/></w:sdtPr><w:sdtContent>";
    // what stands before the control, in it and behind it
    let around = |body: &str| {
        let c = no_base(&docx(&format!("{cite}{body}"), &[]));
        assert_eq!(c.list_kept, None);
        let text = document(&c);
        assert!(!text.contains("EN.REFLIST"));
        assert_eq!((text.matches(sdt).count(), text.matches("</w:sdt>").count()), (1, 1));
        let (before, rest) = text.split_once(sdt).unwrap();
        let (inside, after) = rest.split_once("</w:sdtContent></w:sdt>").unwrap();
        [before.to_string(), inside.to_string(), after.to_string()]
    };
    let texts = |parts: &[String; 3]| [visible(&parts[0]), visible(&parts[1]), visible(&parts[2])];
    // as EndNote writes it: the paragraph of the end of the field stays behind the control
    let parts = around(&format!("{}{}{}", p(&run("References")), list(&["Doe.", "Roe."]), p(&run("Annex"))));
    assert_eq!(texts(&parts), ["(Doe)\nReferences\n", "Doe.\nRoe.\n", "\nAnnex\n"]);
    assert_eq!(parts[1].matches("EndNoteBibliography").count(), 2);

    // text in the paragraphs of the marks stays outside
    let first = format!(
        "<w:p><w:pPr><w:jc w:val=\"left\"/></w:pPr>{}{}{}{}{}</w:p>",
        run("Refs: "),
        mark("begin", ""),
        code(" ADDIN EN.REFLIST "),
        mark("separate", ""),
        run("Doe.")
    );
    let parts = around(&format!("{first}{}", p(&format!("{}{}{}", run("Roe."), mark("end", ""), run("Mine")))));
    assert_eq!(texts(&parts), ["(Doe)\nRefs: \n", "Doe.\nRoe.\n", "Mine\n"]);
    assert_eq!(parts[1].matches("<w:jc").count(), 1);

    // a section that ends with the list, and a list at the end of the document
    let last = |form: &str| {
        list(&["Doe."]).replace(&p(&mark("end", "")), &p(&format!("{form}{}{}", run("Roe."), mark("end", ""))))
    };
    let parts = around(&last(&format!("<w:pPr>{SECTION}</w:pPr>")));
    assert!(
        !parts[1].contains("sectPr") && parts[2].starts_with(&format!("<w:p><w:pPr>{SECTION}</w:pPr></w:p>")),
        "{}",
        parts[2]
    );
    assert!(around(&last(""))[2].starts_with("<w:p/><w:sectPr>"));

    // a form that cannot be taken over stays, and the citations are still converted
    let table = list(&["Doe.", "Roe."]).replacen("</w:p>", "</w:p><w:tbl><w:tr><w:tc><w:p/></w:tc></w:tr></w:tbl>", 1);
    let c = no_base(&docx(&format!("{cite}{table}"), &[]));
    assert!(c.converted == 1 && c.list_kept.is_some() && document(&c).contains(&table));
}

#[test]
fn parts_without_citations_stay_byte_for_byte() {
    let file = docx(
        &p(&inline(DOE, &run("(Doe)"))),
        &[("footnotes", "<w:footnote>  &#65; </w:footnote>"), ("header1", "<w:p />")],
    );
    let c = no_base(&file);
    // also as they are compressed
    let all = |file: &[u8]| -> Vec<(String, Vec<u8>)> {
        let mut zip = ZipArchive::new(Cursor::new(file)).unwrap();
        let mut entry = |i: usize| {
            let mut f = zip.by_index_raw(i).unwrap();
            let mut bytes = Vec::new();
            f.read_to_end(&mut bytes).unwrap();
            (f.name().unwrap().to_string(), bytes)
        };
        (0..6).map(&mut entry).collect()
    };
    let (old, new) = (all(&file), all(&c.document));
    assert_eq!(old.iter().map(|e| &e.0).collect::<Vec<_>>(), new.iter().map(|e| &e.0).collect::<Vec<_>>());
    let changed: Vec<_> = old.iter().zip(&new).filter(|(a, b)| a != b).map(|(a, _)| a.0.as_str()).collect();
    assert_eq!(changed, ["word/document.xml"]);
    // and around the citation
    let text = document(&c);
    assert!(text.starts_with("<?xml version=\"1.0\" encoding=\"UTF-8\" standalone=\"yes\"?>\r\n<w:document"));
    assert!(text.ends_with(&format!("{SECTION}</w:body></w:document>")));
}

#[test]
fn citations_of_merlit_stay_beside_those_of_endnote() {
    let first = document(&no_base(&docx(&p(&inline(DOE, &run("(Doe)"))), &[])));
    let own = &first[first.find("<w:p>").unwrap()..first.find(SECTION).unwrap()];
    let c = no_base(&docx(&format!("{own}{}", p(&in_data(TWO.as_bytes(), &run("(two)")))), &[]));
    let text = document(&c);
    assert!(c.converted == 1 && text.contains(own));
    assert_eq!(ours(&text).len(), 2);
    // converting again finds nothing
    assert!(refused(&c.document).contains("no EndNote citation"));
}

#[test]
fn a_form_that_merlit_has_not_is_asked_about() {
    let text = |xml: &str, shown: &str| {
        let c = no_base(&docx(&p(&inline(xml, &run(shown))), &[]));
        let data = ours(&document(&c)).remove(0);
        (data.text, data.look, c.asks)
    };
    let shown = "(see Doe and Roe, 2019, p. 12-14 for details)";
    assert_eq!(text(DOE, "(Doe, my own words)"), (shown.to_string(), vec![], vec!["(Doe, my own words)".to_string()]));
    assert_eq!(
        text(&DOE.replace("<Cite>", "<Cite AuthorYear=\"1\">"), "Doe (2019)"),
        (String::new(), vec![], vec!["Doe (2019)".to_string()])
    );
    assert_eq!(text(DOE, "{Doe, 2019 #7}"), ("{Doe, 2019 #7}".to_string(), vec![], vec![]));
    // the superscript is of the style, not of the user: another style takes it away
    let raised = DOE.replace(shown, "<style face=\"superscript\">1</style>");
    assert_eq!(text(&raised, "1"), ("1".to_string(), vec![Look::Superscript], vec![]));
}

#[test]
fn other_ways_to_write_the_data_are_read() {
    let utf16: Vec<u8> = DOE.encode_utf16().flat_map(u16::to_le_bytes).collect();
    let framed = [&[7, 0, 0, 0][..], DOE.as_bytes(), &[0, 0, 0xff]].concat();
    let file = docx(&format!("{}{}", p(&in_data(&utf16, &run("(a)"))), p(&in_data(&framed, &run("(b)")))), &[]);
    // Word's namespace under another prefix, as the default one, and in its strict form
    let strict = "http://purl.oclc.org/ooxml/wordprocessingml/main";
    for (prefix, declared) in
        [("w:", "xmlns:w"), ("x:", "xmlns:w=\"urn:other\" xmlns:x"), ("", "xmlns:w=\"urn:other\" xmlns")]
    {
        let body =
            part(&file, "word/document.xml").replace(NS, &format!("{declared}=\"{strict}\" xmlns:q=\"{strict}\""));
        let body = body
            .replace(" w:fldCharType", " q:fldCharType")
            .replace("<w:", &format!("<{prefix}"))
            .replace("</w:", &format!("</{prefix}"));
        let types = part(&file, "[Content_Types].xml");
        let c = no_base(&zipped(&[("[Content_Types].xml", types.as_bytes()), ("word/document.xml", body.as_bytes())]));
        let text = document(&c);
        assert_eq!((c.converted, ours(&text).len()), (2, 2), "{prefix}");
        // each mark written is of Word's namespace
        let mut reader = quick_xml::NsReader::from_str(&text);
        let mut marks = 0;
        loop {
            match reader.read_resolved_event().unwrap() {
                (ns, Event::Start(e) | Event::Empty(e))
                    if matches!(e.local_name().as_ref(), b"fldChar" | b"instrText" | b"fldData") =>
                {
                    assert_eq!(
                        ns,
                        quick_xml::name::ResolveResult::Bound(quick_xml::name::Namespace(strict.as_bytes()))
                    );
                    marks += 1;
                }
                (_, Event::Eof) => break,
                _ => {}
            }
        }
        assert_eq!(marks, 2 * 5);
    }
}

#[test]
fn a_file_that_is_no_document_or_too_large_is_refused() {
    assert!(refused(&docx(&p(&run("Doe 2019")), &[])).contains("no EndNote citation"));
    assert!(refused(b"no zip").contains("not a Word document"));
    assert!(refused(&[0xd0, 0xcf, 0x11, 0xe0, 0, 0]).contains("password"));
    assert!(refused(&zipped(&[("a.txt", b"x")])).contains("not a Word document"));
    assert!(refused(&docx("<w:p>", &[])).contains("damaged"));
    assert!(refused(&docx("<v:p/>", &[])).contains("not declared"));
    let good = docx(&p(&inline(DOE, &run("(Doe)"))), &[]);
    assert!(!refused(&good[..good.len() / 2]).is_empty());

    let (types, text) = (part(&good, "[Content_Types].xml"), part(&good, "word/document.xml"));
    let parts = |more: &[(&str, &[u8])]| {
        let mut all = vec![("[Content_Types].xml", types.as_bytes()), ("word/document.xml", text.as_bytes())];
        all.extend(more);
        zipped(&all)
    };
    assert!(convert(&parts(&[]), &[], &References::default()).is_ok());
    // a document type declaration, also in a part that holds no citation
    assert!(refused(&parts(&[("word/settings.xml", b"<!DOCTYPE a [<!ENTITY b \"c\">]><a>&b;</a>")]))
        .contains("document type declaration"));

    assert!(refused(&vec![0; (100 << 20) + 1]).contains("larger than 100 MB"));
    let names: Vec<String> = (0..10_000).map(|i| format!("word/media/{i}.txt")).collect();
    assert!(refused(&parts(&names.iter().map(|n| (n.as_str(), &b""[..])).collect::<Vec<_>>()))
        .contains("more than 10000 parts"));
    // small as a file, large when expanded
    let bomb = parts(&[("word/settings.xml", &vec![b' '; 128 << 20])]);
    assert!(bomb.len() < 1 << 20 && refused(&bomb).contains("larger than 128 MB"));
    assert!(refused(&docx(&"<w:p>".repeat(300), &[])).contains("nested too deep"));
    let deep = format!("<EndNote>{}{}</EndNote>", "<a>".repeat(300), "</a>".repeat(300));
    assert!(no_base(&docx(&p(&in_data(deep.as_bytes(), &run("(deep)"))), &[])).left[0].why.contains("nested too deep"));
}

#[test]
fn a_text_of_the_document_cannot_break_out() {
    let nasty = "T}, note = {x&#xA;ER  - &#xA;TY  - JOUR&lt;/w:t&gt;";
    let xml = DOE
        .replace("<volume>4</volume>", &format!("<volume>{nasty}</volume>"))
        .replace("<Prefix>see </Prefix>", "<Prefix>&lt;/w:fldData&gt;&#x1;\"</Prefix>");
    let c = no_base(&docx(&p(&inline(&xml, &run("(Doe)"))), &[]));
    let fields: BTreeMap<_, _> = c.to_add[0].fields.iter().cloned().collect();
    assert!(c.to_add.len() == 1 && !fields.contains_key("note"), "{fields:?}");
    assert_eq!(ours(&document(&c))[0].items[0].prefix.as_deref(), Some("</w:fldData>\""));
    let mut refs = References::default();
    refs.add(c.to_add[0].clone()).unwrap();
    assert_eq!(parse(&refs.dump()).unwrap(), refs);
}

// ---- Hostile and unusual files (correction pass 1) ----

/// A file whose central directory names `copies` entries that all point at the data of the first of `word/m000.bin`.
fn overlapping(copies: usize) -> Vec<u8> {
    let big: Vec<u8> = (0..1_000_000u32).map(|i| (i.wrapping_mul(2_654_435_761) >> 13) as u8).collect();
    let good = docx(&p(&inline(DOE, &run("(Doe)"))), &[]);
    let (types, text) = (part(&good, "[Content_Types].xml"), part(&good, "word/document.xml"));
    let z = zipped(&[
        ("[Content_Types].xml", types.as_bytes()),
        ("word/document.xml", text.as_bytes()),
        ("word/m000.bin", &big),
    ]);
    let end = z.len() - 22;
    let le = |at: usize| u32::from_le_bytes(z[at..at + 4].try_into().unwrap()) as usize;
    let directory = le(end + 16);
    let name = directory + z[directory..end].windows(13).position(|w| w == b"word/m000.bin").unwrap();
    let record = z[name - 46..end].to_vec();
    let mut out = z[..end].to_vec();
    for i in 1..copies {
        let mut r = record.clone();
        r[46..59].copy_from_slice(format!("word/m{i:03}.bin").as_bytes());
        out.extend(r);
    }
    let size = (out.len() - directory) as u32;
    let mut tail = z[end..].to_vec();
    for at in [8, 10] {
        tail[at..at + 2].copy_from_slice(&(3 + copies as u16 - 1).to_le_bytes());
    }
    tail[12..16].copy_from_slice(&size.to_le_bytes());
    out.extend(tail);
    out
}

#[test]
fn entries_that_share_their_bytes_are_refused() {
    let file = overlapping(200);
    assert!(file.len() < 100_000);
    assert!(refused(&file).contains("overlap"));
    // the same file without the copies is fine
    assert!(convert(&overlapping(1), &[], &References::default()).is_ok());
}

#[test]
fn a_second_byte_order_mark_is_refused_not_a_panic() {
    let document =
        format!("\u{feff}\u{feff}<w:document {NS}><w:body>{}</w:body></w:document>", p(&inline(DOE, &run("(Doe)"))));
    let types = part(&docx("", &[]), "[Content_Types].xml");
    let file = zipped(&[("[Content_Types].xml", types.as_bytes()), ("word/document.xml", document.as_bytes())]);
    assert!(refused(&file).contains("byte order marks"));
    // one is fine, as Word writes it
    let one = zipped(&[("[Content_Types].xml", types.as_bytes()), ("word/document.xml", &document.as_bytes()[3..])]);
    assert_eq!(no_base(&one).converted, 1);
}

#[test]
fn input_that_would_take_quadratic_time_is_refused_or_fast() {
    let start = std::time::Instant::now();
    let begin = format!("{}<w:r><w:instrText>ADDIN EN.CITE</w:instrText></w:r>", mark("begin", ""));
    // fields that never end, inside one another
    assert!(refused(&docx(&p(&begin.repeat(16_000)), &[])).contains("inside one another"));
    // attributes and declared namespaces
    let attributes: String = (0..40_000).map(|i| format!(" a{i}=\"\"")).collect();
    assert!(refused(&docx(&p(&format!("<w:r><w:t{attributes}>x</w:t></w:r>{}", inline(DOE, &run("(x)")))), &[]))
        .contains("attributes"));
    let spaces = |n: usize| (0..300).map(|i| format!(" xmlns:a{n}x{i}=\"u\"")).collect::<String>();
    let document = format!(
        "<w:document {NS}{}><w:body><w:p{}><w:p{}><w:p{}>{}</w:p></w:p></w:p></w:body></w:document>",
        spaces(0),
        spaces(1),
        spaces(2),
        spaces(3),
        "<w:p/>".repeat(16_000)
    );
    let types = part(&docx("", &[]), "[Content_Types].xml");
    assert!(refused(&zipped(&[("[Content_Types].xml", types.as_bytes()), ("word/document.xml", document.as_bytes())]))
        .contains("namespaces"));
    // many lists of works: one becomes the bibliography at most, the others stay
    let c = no_base(&docx(&format!("{}{}", p(&inline(DOE, &run("(Doe)"))), list(&["Doe."]).repeat(4_000)), &[]));
    assert!(c.list_kept.as_deref().unwrap().contains("more than one list"));
    // many links inside one citation
    let links = format!("{}{}", mark("begin", ""), code(" HYPERLINK \\l \"_ENREF_1\" "))
        + &mark("separate", "")
        + &run("x")
        + &mark("end", "");
    assert_eq!(no_base(&docx(&p(&inline(DOE, &links.repeat(4_000))), &[])).converted, 1);
    // many distinct works
    let many: String =
        (0..1_500).map(|i| p(&inline(&DOE.replace("DOE.7", &format!("DOE.{i}")), &run("(x)")))).collect();
    assert_eq!(no_base(&docx(&many, &[])).to_add.len(), 1_500);
    assert!(start.elapsed().as_secs() < 30, "{:?}", start.elapsed());
}

#[test]
fn a_citation_whose_text_holds_more_than_text_is_left_and_listed() {
    let math = "<m:oMath xmlns:m=\"http://schemas.openxmlformats.org/officeDocument/2006/math\"><m:r><m:t>E</m:t></m:r></m:oMath>";
    for (what, extra) in [
        ("picture", "<w:r><w:drawing><wp:inline xmlns:wp=\"urn:wp\"/></w:drawing></w:r>"),
        ("note mark", "<w:r><w:footnoteReference w:id=\"2\"/></w:r>"),
        ("symbol", "<w:r><w:sym w:font=\"Symbol\" w:char=\"F0B7\"/></w:r>"),
        ("equation", math),
    ] {
        let body = p(&inline(DOE, &format!("{}{extra}{}", run("(Doe"), run(")"))));
        let c = no_base(&docx(&body, &[]));
        assert_eq!((c.converted, c.left.len()), (0, 1), "{what}");
        assert!(c.left[0].why.contains("more than text") && c.left[0].text.starts_with("(Doe"), "{what}");
        assert!(ours(&document(&c)).is_empty() && document(&c).contains("ADDIN EN.CITE"), "{what}");
    }
}

#[test]
fn an_equation_beside_the_list_keeps_the_list() {
    let math = "<m:oMath xmlns:m=\"http://schemas.openxmlformats.org/officeDocument/2006/math\"><m:r><m:t>E</m:t></m:r></m:oMath>";
    let cite = p(&inline(DOE, &run("(Doe)")));
    let field = |a: &str, b: &str| {
        p(&format!(
            "{a}{}{}{}{}{}{b}",
            mark("begin", ""),
            code(" ADDIN EN.REFLIST "),
            mark("separate", ""),
            run("Doe."),
            mark("end", "")
        ))
    };
    for body in [field(math, ""), field("", math)] {
        let c = no_base(&docx(&format!("{cite}{body}"), &[]));
        assert_eq!(c.converted, 1);
        assert!(c.list_kept.as_deref().unwrap().contains("equation"), "{:?}", c.list_kept);
        assert!(document(&c).contains(math));
        // the equation stays outside the control of the bibliography
        let text = document(&c);
        let inside = text.split_once("<w:sdtContent>").unwrap().1.split_once("</w:sdtContent>").unwrap().0;
        assert!(!inside.contains("m:oMath"), "{inside}");
    }
}

#[test]
fn lists_for_each_section_and_other_fields_of_endnote_are_kept_and_reported() {
    let cite = p(&inline(DOE, &run("(Doe)")));
    let field = |name: &str| {
        p(&format!(
            "{}{}{}{}{}",
            mark("begin", ""),
            code(&format!(" ADDIN {name} ")),
            mark("separate", ""),
            run("Doe."),
            mark("end", "")
        ))
    };
    let c = no_base(&docx(&format!("{cite}{}", field("EN.SECTION.REFLIST")), &[]));
    assert_eq!(c.converted, 1);
    assert!(c.list_kept.as_deref().unwrap().contains("each section"));
    let text = document(&c);
    assert!(text.contains("EN.SECTION.REFLIST") && text.contains("MERLIT.BIBLIOGRAPHY"));
    assert!(text.find("MERLIT.BIBLIOGRAPHY").unwrap() < text.find("EN.SECTION.REFLIST").unwrap());
    // a field that Merlit does not know
    let c = no_base(&docx(&format!("{cite}{}", field("EN.LAYOUT")), &[]));
    assert_eq!(c.converted, 1);
    assert_eq!((c.left.len(), c.left[0].text.as_str()), (1, "Doe."));
    assert!(c.left[0].why.contains("EN.LAYOUT"));
    assert!(document(&c).contains("EN.LAYOUT"));
    // one that is the only EndNote field is reported too, instead of "no citation"
    assert_eq!(no_base(&docx(&field("EN.LAYOUT"), &[])).left.len(), 1);
}

// ---- What the pane reads ----

/// The data of the first Merlit citation of a part, and the code of its field.
fn first_citation(xml: &str) -> (String, String) {
    let data = xml.split_once("<w:fldData xml:space=\"preserve\">").unwrap().1.split_once("</w:fldData>").unwrap().0;
    let bytes = STANDARD.decode(data.split_whitespace().collect::<String>()).unwrap();
    let units: Vec<u16> = bytes.as_chunks().0.iter().map(|b| u16::from_le_bytes(*b)).collect();
    let code =
        xml.split_once("<w:instrText xml:space=\"preserve\">").unwrap().1.split_once("</w:instrText>").unwrap().0;
    (code.to_string(), String::from_utf16(&units).unwrap())
}

/// `dashboard/web/test/convertedCitation.test.ts` reads this file through the pane's own `isCitation` and `readCitation`.
/// `MERLIT_WRITE_FIXTURES=1 cargo test -p merlit-word` writes it again.
#[test]
fn what_the_converter_writes_is_what_the_pane_reads() {
    let c = no_base(&docx(&p(&inline(DOE, &run("(Doe, 2019)"))), &[]));
    let (code, data) = first_citation(&document(&c));
    let now =
        format!("{}\n", serde_json::to_string_pretty(&serde_json::json!({ "code": code, "data": data })).unwrap());
    let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/data/converted-citation.json");
    if std::env::var_os("MERLIT_WRITE_FIXTURES").is_some() {
        std::fs::write(&path, &now).unwrap();
    }
    assert_eq!(
        std::fs::read_to_string(&path).unwrap().replace("\r\n", "\n"),
        now,
        "run with MERLIT_WRITE_FIXTURES=1 to write it again"
    );
}
