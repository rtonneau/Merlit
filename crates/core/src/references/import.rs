//! Works read from a BibTeX or RIS file (an export of EndNote, Zotero, Crossref, ...) to become Listed
//! references: [`read`]. Such a file is foreign: an entry that cannot be read is reported and the others
//! are still read, and only the details named in `KEPT` are taken, as text that cannot break
//! `references.bib`. Its keys are not kept: a Listed reference gets its key when it is added. The RIS
//! lines are read in [`crate::ris`].

use std::collections::HashMap;

use unicode_normalization::UnicodeNormalization;

use super::{valid_value, Reference};
use crate::pytext::{collapse_space, strip, universal_newlines};

/// The details taken from a file, in the order they are written. Others (abstract, notes, keywords,
/// attached files) may be private or long, and no reference needs them.
const KEPT: [&str; 18] = [
    "title",
    "author",
    "editor",
    "year",
    "journal",
    "booktitle",
    "volume",
    "number",
    "pages",
    "edition",
    "series",
    "publisher",
    "school",
    "institution",
    "address",
    "isbn",
    "doi",
    "url",
];

/// Braces nested deeper than this are no reference.
const DEPTH_MAX: usize = 50;

/// What [`read`] found in a file.
#[derive(Debug, PartialEq)]
pub struct Import {
    /// `BibTeX` or `RIS`.
    pub format: &'static str,
    /// The file was not UTF-8 but Windows-1252.
    pub windows_1252: bool,
    /// The line of each entry and the reference it gives, with no key.
    pub entries: Vec<(usize, Reference)>,
    /// `(line, why)` of each entry that cannot be read.
    pub unreadable: Vec<(usize, String)>,
}

/// An entry as its file gives it: the BibTeX type and `(name, text)`; of a repeated name the first that
/// is not empty counts.
#[derive(Debug, Default)]
pub(crate) struct Draft {
    pub kind: String,
    pub fields: Fields,
}

type Fields = Vec<(String, String)>;

/// The entries of a format: the line of each, and its draft or why it cannot be read.
pub(crate) type Drafts = Vec<(usize, Result<Draft, String>)>;

/// The references of a BibTeX or RIS file. Err: why the file as a whole cannot be used.
pub fn read(bytes: &[u8]) -> Result<Import, String> {
    let (text, windows_1252) = decode(bytes)?;
    let text = universal_newlines(&text);
    let chars: Vec<char> = text.chars().collect();
    let bib = line_starts(&chars).find(|&i| opens(&chars, i).is_some());
    let (format, drafts) = match (crate::ris::first(&text), bib) {
        (Some(r), b) if b.is_none_or(|b| r < b) => ("RIS", crate::ris::drafts(&text)),
        (_, Some(_)) => ("BibTeX", bibtex(&chars)),
        _ => return Err("no BibTeX or RIS entry was found in the file".into()),
    };
    let mut import = Import { format, windows_1252, entries: Vec::new(), unreadable: Vec::new() };
    for (line, draft) in drafts {
        match draft.and_then(finish) {
            Ok(r) => import.entries.push((line, r)),
            Err(why) => import.unreadable.push((line, why)),
        }
    }
    Ok(import)
}

// ---- The encoding ----

/// 0x80..=0x9F of Windows-1252; `\0` for the five bytes it does not define.
const CP1252: [char; 32] = [
    '€', '\0', '‚', 'ƒ', '„', '…', '†', '‡', 'ˆ', '‰', 'Š', '‹', 'Œ', '\0', 'Ž', '\0', '\0', '‘', '’', '“', '”', '•',
    '–', '—', '˜', '™', 'š', '›', 'œ', '\0', 'ž', 'Ÿ',
];

/// The text of the bytes, and whether they were Windows-1252.
fn decode(bytes: &[u8]) -> Result<(String, bool), String> {
    const ADVICE: &str = "export it again as UTF-8";
    if bytes.starts_with(&[0xff, 0xfe]) || bytes.starts_with(&[0xfe, 0xff]) {
        return Err(format!("the file is UTF-16 text: {ADVICE}"));
    }
    let bytes = bytes.strip_prefix(&[0xef, 0xbb, 0xbf]).unwrap_or(bytes);
    if bytes.iter().any(|b| *b < 0x20 && !matches!(b, b'\t' | b'\n' | b'\r' | 0x0c | 0x1a)) {
        return Err("the file is not a text file".into());
    }
    if let Ok(text) = std::str::from_utf8(bytes) {
        return Ok((text.to_string(), false));
    }
    // Damaged UTF-8 is not Windows-1252: there most letters that are not ASCII still read as UTF-8, which
    // the single accented letters of Windows-1252 do not.
    let (mut good, mut bad) = (0, 0);
    for chunk in bytes.utf8_chunks() {
        good += chunk.valid().chars().filter(|c| !c.is_ascii()).count();
        bad += usize::from(!chunk.invalid().is_empty());
    }
    if good > bad {
        return Err(format!("the file is UTF-8 text with damaged characters: {ADVICE}"));
    }
    let text: String = bytes
        .iter()
        .map(|&b| if (0x80..0xa0).contains(&b) { CP1252[usize::from(b - 0x80)] } else { char::from(b) })
        .collect();
    if text.contains('\0') {
        return Err(format!("the file is neither UTF-8 nor Windows-1252 text: {ADVICE}"));
    }
    Ok((text, true))
}

// ---- From a draft to a reference ----

fn finish(draft: Draft) -> Result<Reference, String> {
    let mut fields = Fields::new();
    for name in KEPT {
        let found = draft.fields.iter().filter(|(n, _)| n == name).map(|(_, v)| clean(name, v)).find(|v| !v.is_empty());
        fields.extend(found.map(|v| (name.to_string(), v)));
    }
    let value = |name: &str| fields.iter().find(|(n, _)| n == name).map(|(_, v)| v.as_str());
    if value("title").is_none() {
        return Err("the entry has no title".into());
    }
    if value("doi").is_none() {
        // a link to doi.org is the DOI
        if let Some(doi) = value("url").and_then(bare_doi) {
            fields.push(("doi".into(), doi));
        }
    }
    Ok(Reference {
        key: String::new(),
        kind: draft.kind,
        fields: fields.into_iter().map(|(n, v)| (n, format!("{{{v}}}"))).collect(),
    })
}

/// A value as `references.bib` holds it.
fn clean(name: &str, value: &str) -> String {
    let text: String = value.replace("&amp;", "&").chars().filter(|c| !c.is_control() || c.is_whitespace()).collect();
    let mut v = strip(&collapse_space(&text)).to_string();
    if !matches!(name, "author" | "editor") {
        while let Some(inner) = wrapped(&v) {
            v = strip(inner).to_string();
        }
    }
    match name {
        "year" => v = v.split(|c: char| !c.is_ascii_digit()).find(|d| d.len() == 4).map(str::to_string).unwrap_or(v),
        "pages" => {
            let dashes = v.replace(['\u{2010}', '\u{2011}', '\u{2012}', '\u{2013}', '\u{2014}', '\u{2212}'], "-");
            v = dashes.split('-').map(strip).filter(|p| !p.is_empty()).collect::<Vec<_>>().join("-");
        }
        "doi" => v = bare_doi(&v).unwrap_or(v),
        _ => {}
    }
    if !valid_value(&v) {
        v = v.replace(['{', '}'], "").trim_end_matches(['\\', ' ']).to_string();
    }
    v
}

/// The text inside the braces, when one pair holds the whole value.
fn wrapped(v: &str) -> Option<&str> {
    let inner = v.strip_prefix('{')?.strip_suffix('}')?;
    valid_value(inner).then_some(inner)
}

/// The DOI of `10...`, `doi:10...` or a doi.org address.
fn bare_doi(value: &str) -> Option<String> {
    let word = value.split_whitespace().find(|w| !w.eq_ignore_ascii_case("doi:"))?;
    let lower = word.to_ascii_lowercase();
    let from = if lower.starts_with("10.") {
        0
    } else if lower.starts_with("doi:10.") {
        4
    } else {
        lower.find("doi.org/10.")? + "doi.org/".len()
    };
    Some(word[from..].to_string())
}

// ---- BibTeX ----

/// The index of the first character that is no white space on each line.
fn line_starts(s: &[char]) -> impl Iterator<Item = usize> + '_ {
    let mut blank = true;
    s.iter().enumerate().filter_map(move |(i, &c)| {
        if c == '\n' {
            blank = true;
            return None;
        }
        (blank && !c.is_whitespace()).then(|| {
            blank = false;
            i
        })
    })
}

fn skip_ws(s: &[char], mut i: usize) -> usize {
    while s.get(i).is_some_and(|c| c.is_whitespace()) {
        i += 1;
    }
    i
}

/// `@type{` or `@type(` at `i`: the type (lower case), the index after the bracket and what closes it.
fn opens(s: &[char], i: usize) -> Option<(String, usize, char)> {
    if s.get(i) != Some(&'@') {
        return None;
    }
    let kind: String = s[i + 1..].iter().take_while(|c| c.is_ascii_alphabetic()).collect::<String>().to_lowercase();
    let at = skip_ws(s, i + 1 + kind.len());
    let close = match s.get(at) {
        Some('{') => '}',
        Some('(') => ')',
        _ => return None,
    };
    (!kind.is_empty()).then_some((kind, at + 1, close))
}

fn bibtex(s: &[char]) -> Drafts {
    let breaks: Vec<usize> = s.iter().enumerate().filter(|(_, c)| **c == '\n').map(|(i, _)| i).collect();
    let line = |at: usize| 1 + breaks.partition_point(|b| *b < at);
    // An entry ends at the latest where a line opens the next one, so one that is not closed costs no other.
    let lines: Vec<usize> = line_starts(s).filter(|&i| matches!(s[i], '@' | '%')).collect();
    let starts: Vec<usize> = lines.iter().copied().filter(|&i| opens(s, i).is_some()).collect();
    let mut strings: HashMap<String, String> = HashMap::new();
    let mut out = Drafts::new();
    let mut pos = 0;
    while let Some(at) = s[pos..].iter().position(|c| *c == '@').map(|off| pos + off) {
        pos = at + 1;
        // the first character of this line, when it is an '@' or a '%'
        let first =
            lines.partition_point(|l| *l <= at).checked_sub(1).map(|i| lines[i]).filter(|l| line(*l) == line(at));
        if first.is_some_and(|l| s[l] == '%') {
            continue;
        }
        let Some((kind, body, close)) = opens(s, at) else {
            if first == Some(at) {
                out.push((line(at), Err("an '@' that opens no entry".into())));
            }
            continue;
        };
        let bound = starts.get(starts.partition_point(|b| *b <= at)).copied().unwrap_or(s.len());
        if kind == "comment" || kind == "preamble" {
            pos = if close == '}' { braced(s, body, s.len()).map_or(bound, |(_, i)| i) } else { bound };
            continue;
        }
        match entry(s, body, bound, close, &strings, kind == "string") {
            Ok((fields, after)) => {
                pos = after;
                if kind == "string" {
                    strings.extend(fields);
                } else {
                    out.push((line(at), Ok(draft(&kind, fields))));
                }
            }
            Err(why) => {
                pos = bound;
                out.push((line(at), Err(why)));
            }
        }
    }
    out
}

/// The text from `i`, just after a `{`, to its closing brace, and the index after that one. Err: why not.
fn braced(s: &[char], i: usize, end: usize) -> Result<(String, usize), &'static str> {
    let mut depth = 1;
    let mut j = i;
    while j < end {
        match s[j] {
            '\\' => j += 1,
            '{' if depth == DEPTH_MAX => return Err("its braces are nested too deep"),
            '{' => depth += 1,
            '}' => {
                depth -= 1;
                if depth == 0 {
                    return Ok((s[i..j].iter().collect(), j + 1));
                }
            }
            _ => {}
        }
        j += 1;
    }
    Err(NOT_CLOSED)
}

const NOT_CLOSED: &str = "it is not closed: a brace is missing";

/// The fields `(name, raw text)` of the entry whose body starts at `i`, and the index after it.
/// `no_key`: an `@string`, which has none.
fn entry(
    s: &[char],
    mut i: usize,
    end: usize,
    close: char,
    strings: &HashMap<String, String>,
    no_key: bool,
) -> Result<(Fields, usize), String> {
    let mut label = String::new();
    if !no_key {
        let stop = (i..end).find(|&j| s[j] == ',' || s[j] == '=' || s[j] == close).unwrap_or(end);
        // an export may leave the key out
        if s.get(stop) != Some(&'=') {
            label = collapse_space(&s[i..stop].iter().collect::<String>()).trim().chars().take(60).collect();
            i = stop;
        }
    }
    let wrong = |why: &str| if label.is_empty() { why.to_string() } else { format!("entry '{label}': {why}") };
    let mut fields = Fields::new();
    loop {
        while i < end && (s[i].is_whitespace() || s[i] == ',') {
            i += 1;
        }
        if i >= end {
            return Err(wrong(NOT_CLOSED));
        }
        if s[i] == close {
            return Ok((fields, i + 1));
        }
        let from = i;
        while i < end && !s[i].is_whitespace() && !matches!(s[i], '=' | ',' | '{' | '}' | '"' | '(' | ')' | '#') {
            i += 1;
        }
        let name = s[from..i].iter().collect::<String>().to_lowercase();
        i = skip_ws(s, i);
        if name.is_empty() || i >= end || s[i] != '=' {
            return Err(wrong("it has text that is no field (a brace or a quote may be missing)"));
        }
        let mut value = String::new();
        loop {
            i = skip_ws(s, i + 1); // after the '=' or the '#'
            if i >= end {
                return Err(wrong(NOT_CLOSED));
            }
            let (part, after) = match s[i] {
                '{' => braced(s, i + 1, end).map_err(wrong)?,
                '"' => quoted(s, i + 1, end).map_err(wrong)?,
                _ => {
                    let stop = (i..end)
                        .find(|&j| matches!(s[j], ',' | '#' | '\n' | '{' | '}' | '"') || s[j] == close)
                        .unwrap_or(end);
                    let word = s[i..stop].iter().collect::<String>().trim().to_string();
                    (strings.get(&word.to_lowercase()).cloned().unwrap_or(word), stop)
                }
            };
            value.push_str(&part);
            i = skip_ws(s, after);
            if i >= end || s[i] != '#' {
                break;
            }
        }
        fields.push((name, value));
    }
}

/// [`braced`] for a value in quotes: a quote inside braces does not close it.
fn quoted(s: &[char], i: usize, end: usize) -> Result<(String, usize), &'static str> {
    let mut j = i;
    while j < end {
        match s[j] {
            '\\' => j += 1,
            '{' => {
                j = braced(s, j + 1, end)?.1;
                continue;
            }
            '}' => return Err("its braces do not match"),
            '"' => return Ok((s[i..j].iter().collect(), j + 1)),
            _ => {}
        }
        j += 1;
    }
    Err("it is not closed: a quote is missing")
}

/// The type of [`super::TYPES`] for any BibTeX or BibLaTeX type (lower case).
pub fn listed_kind(kind: &str) -> &str {
    match kind {
        "article" | "book" | "inbook" | "incollection" | "phdthesis" | "mastersthesis" | "techreport" => kind,
        "inproceedings" | "conference" | "inreference" => "incollection",
        "booklet" | "collection" | "mvbook" | "mvcollection" | "proceedings" | "reference" => "book",
        "thesis" => "phdthesis",
        "report" => "techreport",
        _ => "misc",
    }
}

/// The draft of a BibTeX or BibLaTeX entry: its type as one of [`super::TYPES`], its fields by their BibTeX names.
fn draft(kind: &str, raw: Fields) -> Draft {
    let kind = listed_kind(kind);
    let mut fields: Fields = raw
        .into_iter()
        .map(|(n, v)| {
            let text = untex(&v, matches!(n.as_str(), "doi" | "url"));
            (n, text)
        })
        .collect();
    // what stands for a field that is not given itself
    let mut others = vec![("journaltitle", "journal"), ("date", "year"), ("location", "address"), ("issue", "number")];
    match kind {
        "phdthesis" | "mastersthesis" => others.extend([("institution", "school"), ("publisher", "school")]),
        "techreport" => others.push(("publisher", "institution")),
        _ => {}
    }
    for (from, to) in others {
        let found = fields.iter().find(|(n, _)| n == from).map(|(_, v)| v.clone());
        fields.extend(found.map(|v| (to.to_string(), v)));
    }
    Draft { kind: kind.to_string(), fields }
}

// ---- TeX ----

/// A BibTeX value as plain text: accents and symbols become their letters, commands that only set the
/// type go. Math, an unknown command and the braces that protect a name or capitals stay. `link`: a DOI
/// or an address, where `~` and `-` mean themselves. The braces of a text that nests them deeper than
/// `DEPTH_MAX` are dropped, so the recursion is bounded.
pub fn untex(value: &str, link: bool) -> String {
    let mut depth = 0usize;
    let deep = value.chars().any(|c| {
        depth = if c == '{' { depth + 1 } else { depth.saturating_sub(usize::from(c == '}')) };
        depth > DEPTH_MAX
    });
    let s: Vec<char> = value.chars().filter(|c| !deep || !matches!(c, '{' | '}')).collect();
    Tex { s: &s, i: 0, link }.run(false)
}

struct Tex<'a> {
    s: &'a [char],
    i: usize,
    link: bool,
}

impl Tex<'_> {
    fn next_is(&self, c: char) -> bool {
        self.s.get(self.i) == Some(&c)
    }

    /// The text up to the brace that closes the group (`group`), or to the end. [`braced`] limits how
    /// deep this recurses.
    fn run(&mut self, group: bool) -> String {
        let mut out = String::new();
        while let Some(&c) = self.s.get(self.i) {
            self.i += 1;
            match c {
                '}' if group => return out,
                '{' => {
                    let special = self.next_is('\\');
                    let inner = self.run(true);
                    if special && !inner.contains(' ') {
                        out.push_str(&inner); // {\"u}
                    } else if !inner.is_empty() {
                        out.push_str(&format!("{{{inner}}}"));
                    }
                }
                '\\' => out.push_str(&self.command()),
                '$' if !self.link => {
                    let rest = &self.s[self.i..];
                    let mut depth = 0;
                    let stop = rest.iter().position(|c| {
                        depth += i32::from(*c == '{') - i32::from(*c == '}');
                        *c == '$' || depth < 0
                    });
                    out.push('$');
                    if let Some(n) = stop.filter(|&n| rest[n] == '$' && depth == 0) {
                        out.extend(&rest[..=n]);
                        self.i += n + 1;
                    }
                }
                '~' if !self.link => out.push(' '),
                '-' if !self.link && self.next_is('-') => {
                    self.i += 1;
                    let em = self.next_is('-');
                    self.i += usize::from(em);
                    out.push(if em { '—' } else { '–' });
                }
                '`' | '\'' if !self.link && self.next_is(c) => {
                    self.i += 1;
                    out.push(if c == '`' { '“' } else { '”' });
                }
                _ => out.push(c),
            }
        }
        out
    }

    /// The command after a backslash, as text.
    fn command(&mut self) -> String {
        let Some(&c) = self.s.get(self.i) else { return String::new() };
        if !c.is_ascii_alphabetic() {
            self.i += 1;
            let mark = match c {
                '\'' => '\u{301}',
                '`' => '\u{300}',
                '^' => '\u{302}',
                '"' => '\u{308}',
                '~' => '\u{303}',
                '=' => '\u{304}',
                '.' => '\u{307}',
                '&' | '%' | '$' | '#' | '_' | '@' => return c.to_string(),
                '\\' | ',' | ';' | ':' => return " ".into(),
                '-' | '/' | '!' => return String::new(),
                _ if c.is_whitespace() => return " ".into(),
                _ => return format!("\\{c}"),
            };
            return self.accent(mark, Some(c));
        }
        let name = self.name();
        let mark = match name.as_str() {
            "c" => '\u{327}',
            "v" => '\u{30c}',
            "u" => '\u{306}',
            "H" => '\u{30b}',
            "k" => '\u{328}',
            "r" => '\u{30a}',
            "d" => '\u{323}',
            "b" => '\u{331}',
            "t" => '\u{361}',
            _ => return self.word(&name),
        };
        self.accent(mark, None)
    }

    fn name(&mut self) -> String {
        let name: String = self.s[self.i..].iter().take_while(|c| c.is_ascii_alphabetic()).collect();
        self.i += name.len();
        name
    }

    /// A command that is no accent.
    fn word(&mut self, name: &str) -> String {
        const PLAIN: [&str; 24] = [
            "bf",
            "em",
            "emph",
            "ensuremath",
            "enquote",
            "it",
            "mathit",
            "mathrm",
            "mbox",
            "path",
            "rm",
            "sc",
            "sl",
            "text",
            "textbf",
            "textit",
            "textnormal",
            "textrm",
            "textsc",
            "textsl",
            "textsubscript",
            "textsuperscript",
            "texttt",
            "url",
        ];
        if let Some(symbol) = symbol(name) {
            self.i = skip_ws(self.s, self.i);
            if self.s[self.i..].starts_with(&['{', '}']) {
                self.i += 2;
            }
            return symbol.to_string();
        }
        if PLAIN.contains(&name) {
            self.i = skip_ws(self.s, self.i);
            if self.next_is('{') {
                self.i += 1;
                return self.run(true);
            }
            return String::new();
        }
        format!("\\{name}")
    }

    /// The letter that follows with the mark on it; `alone` when no letter does.
    fn accent(&mut self, mark: char, alone: Option<char>) -> String {
        self.i = skip_ws(self.s, self.i);
        let letters = match self.s.get(self.i) {
            Some('{') => {
                self.i += 1;
                self.run(true)
            }
            Some('\\') if self.s.get(self.i + 1).is_some_and(char::is_ascii_alphabetic) => {
                self.i += 1;
                let name = self.name();
                self.word(&name)
            }
            Some(&c) if c != '}' && c != '\\' => {
                self.i += 1;
                c.to_string()
            }
            _ => String::new(),
        };
        let mut rest = letters.chars();
        let base = match rest.next() {
            Some('ı') => 'i',
            Some('ȷ') => 'j',
            Some(c) if c.is_alphabetic() => c,
            _ => return alone.into_iter().chain(letters.chars()).collect(),
        };
        [base, mark].into_iter().chain(rest).nfc().collect()
    }
}

fn symbol(name: &str) -> Option<&'static str> {
    Some(match name {
        "ss" => "ß",
        "o" => "ø",
        "O" => "Ø",
        "l" => "ł",
        "L" => "Ł",
        "ae" => "æ",
        "AE" => "Æ",
        "oe" => "œ",
        "OE" => "Œ",
        "aa" => "å",
        "AA" => "Å",
        "i" => "ı",
        "j" => "ȷ",
        "dh" => "ð",
        "DH" => "Ð",
        "dj" => "đ",
        "DJ" => "Đ",
        "th" => "þ",
        "TH" => "Þ",
        "ng" => "ŋ",
        "NG" => "Ŋ",
        "textendash" => "–",
        "textemdash" => "—",
        "textquoteleft" => "‘",
        "textquoteright" => "’",
        "textquotedblleft" => "“",
        "textquotedblright" => "”",
        "textasciitilde" => "~",
        "textasciicircum" => "^",
        "textunderscore" => "_",
        "textdollar" => "$",
        "textbar" => "|",
        "textless" => "<",
        "textgreater" => ">",
        "textdegree" => "°",
        "textmu" => "µ",
        "texttimes" => "×",
        "textregistered" => "®",
        "texttrademark" => "™",
        "copyright" | "textcopyright" => "©",
        "ldots" | "dots" | "textellipsis" => "…",
        "guillemotleft" => "«",
        "guillemotright" => "»",
        _ => return None,
    })
}

#[cfg(test)]
mod tests {
    use super::super::{parse, References};
    use super::*;

    fn file(name: &str) -> Vec<u8> {
        std::fs::read(format!("{}/../../tests/fixture-imports/{name}", env!("CARGO_MANIFEST_DIR"))).unwrap()
    }

    fn bib(text: &str) -> Import {
        read(text.as_bytes()).unwrap()
    }

    /// Every entry can be written to `references.bib` and is read back the same.
    fn saved(import: &Import) {
        let mut refs = References::default();
        for (i, (_, r)) in import.entries.iter().enumerate() {
            refs.add(Reference { key: format!("k_{i}"), ..r.clone() }).unwrap();
        }
        assert_eq!(parse(&refs.dump()).as_ref(), Ok(&refs), "{}", refs.dump());
    }

    fn get<'a>(import: &'a Import, i: usize, name: &str) -> Option<&'a str> {
        import.entries[i].1.field(name)
    }

    #[test]
    fn a_zotero_bibtex_export_is_read_with_its_accents_and_strings() {
        let i = read(&file("zotero.bib")).unwrap();
        assert_eq!((i.format, i.windows_1252, i.entries.len()), ("BibTeX", false, 3));
        assert_eq!(get(&i, 0, "author"), Some("Müßig, Jörg and Çelik, Željko and {École Fictive de Physique}"));
        assert_eq!(get(&i, 0, "title"), Some("Imaginary yields of {H2O2} – a naïve “model” & more"));
        assert_eq!(
            (get(&i, 0, "journal"), get(&i, 0, "pages"), get(&i, 0, "year")),
            (Some("Journal of Invented Chemistry"), Some("123-131"), Some("2031"))
        );
        assert_eq!(
            (get(&i, 0, "doi"), get(&i, 0, "url")),
            (Some("10.99999/made_up.1"), Some("https://example.org/a_b"))
        );
        // what no reference needs, and may be private, is not taken
        assert!(["abstract", "file", "keywords", "note", "month"].iter().all(|n| get(&i, 0, n).is_none()));
        assert_eq!(
            (i.entries[1].1.kind.as_str(), get(&i, 1, "booktitle")),
            ("incollection", Some("Proceedings of the {Nowhere} {Meeting}"))
        );
        assert_eq!((i.entries[2].1.kind.as_str(), get(&i, 2, "title")), ("phdthesis", Some("A Thesis")));
        assert_eq!((get(&i, 2, "school"), get(&i, 2, "year")), (Some("University of Nowhere"), Some("2029")));
        assert_eq!(i.unreadable, []);
        saved(&i);
    }

    #[test]
    fn an_endnote_and_a_crossref_bibtex_export_are_read() {
        let i = read(&file("endnote.bib")).unwrap();
        assert_eq!(
            (i.entries.len(), get(&i, 0, "author"), get(&i, 0, "pages")),
            (2, Some("Doe, J. and Nuñez, A."), Some("11-19"))
        );
        assert_eq!(
            (get(&i, 0, "title"), get(&i, 1, "title")),
            (Some("A made-up reaction of nothing with itself"), Some("An entry without a key"))
        );
        saved(&i);
        let i = read(&file("crossref.bib")).unwrap();
        assert_eq!(
            (get(&i, 0, "doi"), get(&i, 0, "journal"), get(&i, 0, "author")),
            (Some("10.99999/cr.5"), Some("Fiction & Physics"), Some("Dupré, Zoé and Roe, Richard"))
        );
        assert_eq!((get(&i, 0, "year"), get(&i, 0, "pages")), (Some("2032"), Some("1-9")));
        saved(&i);
    }

    #[test]
    fn an_unreadable_entry_is_named_and_the_others_are_read() {
        let i = read(&file("damaged.bib")).unwrap();
        assert_eq!(
            i.entries.iter().map(|(l, r)| (*l, r.field("title").unwrap())).collect::<Vec<_>>(),
            [(3, "First"), (16, "Third"), (28, "Last")]
        );
        assert_eq!(
            i.unreadable,
            [
                (8, "entry 'open': it has text that is no field (a brace or a quote may be missing)".to_string()),
                (19, "entry 'stray': it has text that is no field (a brace or a quote may be missing)".to_string()),
                (23, "the entry has no title".to_string()),
            ]
        );
        assert!(read(b"nothing here, a@b.org").is_err() && read(b"").is_err());
        // nesting no reference has is refused, not followed
        let deep = format!("@misc{{k, title = {}x{}}}", "{".repeat(100_000), "}".repeat(100_000));
        assert_eq!(bib(&deep).unreadable, [(1, "entry 'k': its braces are nested too deep".to_string())]);
        // texts that end anywhere do not panic
        let whole = "@string{a = \"b\"}@misc(k, title = {\\'{\\i} $x$} # a # \"{\\\"u}\", year = 2001)";
        assert_eq!(get(&bib(whole), 0, "title"), Some("í $x$bü"));
        for n in 0..whole.len() {
            let _ = read(&whole.as_bytes()[..n]);
        }
    }

    #[test]
    fn a_text_cannot_break_references_bib() {
        // backslashes and braces that would escape or open a delimiter
        let i = bib("@misc{a, title = {ends with \\\\}, year = 2000}\n@misc{b, title = {one \\{ only}}\n@misc{c, title = \"x \\unknown{y} \\\"{o}\"}\n");
        assert_eq!((get(&i, 0, "title"), get(&i, 2, "title")), (Some("ends with"), Some("x \\unknown{y} ö")));
        saved(&i);
        for v in ["a}", "a{", "}{", "a\\", "a\\\\", "\\}", "\\\\}", "@misc{x, y={z}}", "%", "\"", "{a}{b}"] {
            let r = finish(Draft { kind: "misc".into(), fields: vec![("title".into(), format!("T {v}"))] }).unwrap();
            saved(&Import { format: "RIS", windows_1252: false, entries: vec![(1, r)], unreadable: vec![] });
        }
    }

    #[test]
    fn tex_becomes_text() {
        for (tex, text) in [
            ("M{\\\"u}ller", "Müller"),
            ("M\\\"uller", "Müller"),
            ("{M\\\"{u}ller}", "{Müller}"),
            ("Andr\\'e", "André"),
            ("Wei{\\ss}", "Weiß"),
            ("Stra\\ss e", "Straße"),
            ("\\'{\\i}", "í"),
            ("\\'\\i", "í"),
            ("\\v{S}\\'ikov\\'a", "Šíková"),
            ("\\c c\\c{C}", "çÇ"),
            ("\\O{}sterg{\\aa}rd", "Østergård"),
            ("\\L{}uk", "Łuk"),
            ("$\\alpha_{2}$ {DNA}", "$\\alpha_{2}$ {DNA}"),
            ("\\textit{in vitro} 5\\,\\%", "in vitro 5 %"),
            ("a~b \\~{} c", "a b ~ c"),
            ("{}", ""),
        ] {
            assert_eq!(untex(tex, false), text, "{tex}");
        }
        assert_eq!(untex(&format!("{}a{}", "{".repeat(100_000), "}".repeat(100_000)), false), "a");
        assert_eq!(untex("10.1/a{\\_}b\\_c--d~e", true), "10.1/a_b_c--d~e");
    }

    #[test]
    fn a_file_that_is_not_utf_8_is_windows_1252_or_refused() {
        let i = read(&file("windows-1252.ris")).unwrap();
        assert_eq!(
            (i.windows_1252, get(&i, 0, "author"), get(&i, 0, "title")),
            (true, Some("Lefèvre, Zoë"), Some("L’effet imaginaire – étude"))
        );
        // a byte order mark is no text
        assert_eq!(bib("\u{feff}@misc{a, title={T}}").entries.len(), 1);
        let why = |bytes: &[u8]| read(bytes).unwrap_err();
        assert!(why(b"\xff\xfe@\0m\0").contains("UTF-16"));
        assert!(why(b"PK\x03\x04\0\0").contains("not a text file"));
        assert!(why(b"@misc{a, title={\x81\x8d}}").contains("neither UTF-8 nor Windows-1252"));
        let mut cut = "@misc{a, title={é è à}}".as_bytes().to_vec();
        cut.remove(cut.len() - 3);
        assert!(why(&cut).contains("damaged"));
    }
}
