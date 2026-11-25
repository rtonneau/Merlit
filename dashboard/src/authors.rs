//! Authors of the base, from the cards and `library.bib`, by the same rule as the `authors`
//! table of records.sqlite (`tools/base/build.py`: `card_authors`, and `records.build_db`):
//!
//! - a name is the card's "Surname I." form, trimmed and with inner whitespace collapsed;
//!   variants are never merged;
//! - its full name is the bib author "Surname, Given" at the same position, when that author's
//!   surname equals the card's (diacritics, case and non-alphanumerics ignored);
//! - when papers give different full names for one name, the longest wins, then the
//!   alphabetically first.
//!
//! Read-only; the dashboard has no sqlite dependency, so the rule is mirrored here and a test
//! compares it with `records.sql`.

use std::collections::{BTreeMap, HashMap};
use std::fs;
use std::path::Path;

use serde::Serialize;

use crate::frontmatter::{self, Value};

/// A card author as the database stores it: trimmed, inner whitespace collapsed.
pub fn normalise(name: &str) -> String {
    name.split_whitespace().collect::<Vec<_>>().join(" ")
}

/// Diacritics removed from the letters the base is likely to meet (what NFKD + dropping the
/// combining marks gives in Python).
const BASES: [(&str, &str); 22] = [
    ("àáâãäåāăąǎ", "a"),
    ("çćĉċč", "c"),
    ("ďđ", "d"),
    ("èéêëēĕėęě", "e"),
    ("ĝğġģ", "g"),
    ("ĥħ", "h"),
    ("ìíîïĩīĭįıǐ", "i"),
    ("ĵ", "j"),
    ("ķ", "k"),
    ("ĺļľŀł", "l"),
    ("ñńņňŉ", "n"),
    ("òóôõöøōŏőǒ", "o"),
    ("ŕŗř", "r"),
    ("śŝşš", "s"),
    ("ţťŧ", "t"),
    ("ùúûüũūŭůűųǔ", "u"),
    ("ŵ", "w"),
    ("ýÿŷ", "y"),
    ("źżž", "z"),
    ("ß", "ss"),
    ("æ", "ae"),
    ("œ", "oe"),
];

fn fold_char(c: char, out: &mut String) {
    for l in c.to_lowercase() {
        match BASES.iter().find(|(set, _)| set.contains(l)) {
            Some((_, base)) => out.push_str(base),
            None if l.is_alphanumeric() => out.push(l),
            None => {}
        }
    }
}

/// Surname for comparing: diacritics, case, braces, spaces and punctuation ignored.
fn fold(text: &str) -> String {
    let mut out = String::new();
    for c in text.chars() {
        fold_char(c, &mut out);
    }
    out
}

/// `J.`, `J`, `J.-P.`, `J-P`, `JP.`-style tokens: one letter (with an optional dot and an
/// optional `-` second initial), or two or more `X.` pairs.
fn is_initials(token: &str) -> bool {
    let c: Vec<char> = token.chars().collect();
    let letter = |i: usize| c.get(i).is_some_and(|ch| ch.is_alphabetic());
    let dot = |i: usize| c.get(i) == Some(&'.');
    // one letter, optional dot, optional "-letter" with optional dot
    if letter(0) {
        let mut i = 1;
        if dot(i) {
            i += 1;
        }
        if c.get(i) == Some(&'-') && letter(i + 1) {
            i += 2;
            if dot(i) {
                i += 1;
            }
        }
        if i == c.len() {
            return true;
        }
    }
    // two or more "X." pairs
    c.len() >= 4 && c.len() % 2 == 0 && c.chunks(2).all(|p| p[0].is_alphabetic() && p[1] == '.')
}

/// 'da Silva G.' -> 'da Silva': the card name without its trailing initials.
fn card_surname(name: &str) -> String {
    let mut parts: Vec<&str> = name.split_whitespace().collect();
    while parts.len() > 1 && is_initials(parts[parts.len() - 1]) {
        parts.pop();
    }
    parts.join(" ")
}

/// [(surname, 'Surname, Given' as in the bib)] of a bib author value, delimiters and braces removed.
fn bib_authors(raw: &str) -> Vec<(String, String)> {
    let v = raw.trim();
    let v = v.strip_prefix(['{', '"']).unwrap_or(v);
    let v = v.strip_suffix(['}', '"']).unwrap_or(v);
    let mut parts: Vec<Vec<&str>> = vec![vec![]];
    for w in v.split_whitespace() {
        if w == "and" {
            parts.push(vec![]);
        } else {
            parts.last_mut().unwrap().push(w);
        }
    }
    let mut out = vec![];
    for words in parts {
        let part = words.join(" ").replace(['{', '}'], "");
        let part = normalise(&part);
        if part.is_empty() || part == "others" {
            continue;
        }
        let surname = match part.split_once(',') {
            Some((s, _)) => s.to_string(),
            None => part.split(' ').next_back().unwrap_or("").to_string(),
        };
        out.push((surname, part));
    }
    out
}

fn is_word(c: char) -> bool {
    c.is_alphanumeric() || c == '_'
}

/// `{ bib key -> raw author value }` of a BibTeX text (only the `author` field is kept).
fn bib_author_fields(text: &str) -> HashMap<String, String> {
    let s: Vec<char> = text.chars().collect();
    let skip_ws = |mut i: usize| {
        while i < s.len() && s[i].is_whitespace() {
            i += 1;
        }
        i
    };
    let mut entries = HashMap::new();
    let mut pos = 0;
    while let Some(off) = s[pos..].iter().position(|&c| c == '@') {
        let at = pos + off;
        // @type { key ,
        let mut i = at + 1;
        let t0 = i;
        while i < s.len() && is_word(s[i]) {
            i += 1;
        }
        if i == t0 {
            pos = at + 1;
            continue;
        }
        i = skip_ws(i);
        if s.get(i) != Some(&'{') {
            pos = at + 1;
            continue;
        }
        i = skip_ws(i + 1);
        let k0 = i;
        while i < s.len() && s[i] != ',' && !s[i].is_whitespace() {
            i += 1;
        }
        let key: String = s[k0..i].iter().collect();
        i = skip_ws(i);
        if key.is_empty() || s.get(i) != Some(&',') {
            pos = at + 1;
            continue;
        }
        i += 1;
        let mut author = None;
        loop {
            i = skip_ws(i);
            while s.get(i) == Some(&',') {
                i = skip_ws(i + 1);
            }
            if i >= s.len() || s[i] == '}' {
                i += 1;
                break;
            }
            // field name = value
            let n0 = i;
            let mut j = i;
            while j < s.len() && (is_word(s[j]) || s[j] == '-') {
                j += 1;
            }
            let after = skip_ws(j);
            if j == n0 || s.get(after) != Some(&'=') {
                i += 1;
                continue;
            }
            let name: String = s[n0..j].iter().collect::<String>().to_lowercase();
            i = skip_ws(after + 1);
            let raw: String;
            if s.get(i) == Some(&'{') {
                let (mut depth, mut j) = (0, i);
                loop {
                    if j >= s.len() {
                        break;
                    }
                    let esc = j > 0 && s[j - 1] == '\\';
                    if s[j] == '{' && !esc {
                        depth += 1;
                    } else if s[j] == '}' && !esc {
                        depth -= 1;
                        if depth == 0 {
                            j += 1;
                            break;
                        }
                    }
                    j += 1;
                }
                raw = s[i..j.min(s.len())].iter().collect();
                i = j;
            } else if s.get(i) == Some(&'"') {
                let mut j = i + 1;
                while j < s.len() && !(s[j] == '"' && s[j - 1] != '\\') {
                    j += 1;
                }
                raw = s[i..(j + 1).min(s.len())].iter().collect();
                i = j + 1;
            } else {
                let mut j = i;
                while j < s.len() && s[j] != ',' && s[j] != '}' {
                    j += 1;
                }
                raw = s[i..j].iter().collect::<String>().trim().to_string();
                i = j;
            }
            if name == "author" {
                author = Some(raw);
            }
        }
        if let Some(a) = author {
            entries.insert(key, a);
        }
        pos = i.max(at + 1);
    }
    entries
}

/// One card's authors, in card order: (name, full name or None).
type CardAuthors = (String, String, Vec<(String, Option<String>)>);

/// (card key, folder, authors) for every card whose `authors` is a list, sorted by key.
fn card_authors(root: &Path) -> Vec<CardAuthors> {
    let bib = fs::read(root.join("library.bib"))
        .map(|b| bib_author_fields(&String::from_utf8_lossy(&b)))
        .unwrap_or_default();
    let mut out = vec![];
    let Ok(entries) = fs::read_dir(root.join("papers")) else {
        return out;
    };
    for e in entries.flatten() {
        let folder = e.file_name().to_string_lossy().into_owned();
        let Ok(bytes) = fs::read(e.path().join("card.md")) else {
            continue;
        };
        let (fm, _) = frontmatter::parse(&String::from_utf8_lossy(&bytes));
        let Some(Value::Text(key)) = fm.get("key") else {
            continue;
        };
        let Some(Value::List(names)) = fm.get("authors") else {
            continue;
        };
        let from_bib = bib.get(key).map(|a| bib_authors(a)).unwrap_or_default();
        let row = names
            .iter()
            .enumerate()
            .map(|(i, n)| {
                let name = normalise(n);
                let full = from_bib
                    .get(i)
                    .filter(|(sur, _)| fold(sur) == fold(&card_surname(&name)))
                    .map(|(_, full)| full.clone());
                (name, full)
            })
            .collect();
        out.push((key.clone(), folder, row));
    }
    out.sort();
    out
}

#[derive(Debug, Serialize, PartialEq)]
pub struct PaperRef {
    pub key: String,
    pub folder: String,
}

#[derive(Debug, Serialize, PartialEq)]
pub struct AuthorInfo {
    /// As the card writes it, "Surname I.".
    pub name: String,
    /// "Surname, Given" from library.bib when known.
    pub full_name: Option<String>,
    pub count: usize,
    pub papers: Vec<PaperRef>,
}

/// Every author of the base, sorted by name. A paper that lists a name twice counts once.
pub fn list(root: &Path) -> Vec<AuthorInfo> {
    let mut by_name: BTreeMap<String, AuthorInfo> = BTreeMap::new();
    for (key, folder, names) in card_authors(root) {
        for (name, full) in names {
            let a = by_name.entry(name.clone()).or_insert_with(|| AuthorInfo {
                name,
                full_name: None,
                count: 0,
                papers: vec![],
            });
            if let Some(f) = full {
                let better = match &a.full_name {
                    None => true,
                    Some(c) => (std::cmp::Reverse(f.chars().count()), &f) < (std::cmp::Reverse(c.chars().count()), c),
                };
                if better {
                    a.full_name = Some(f);
                }
            }
            if !a.papers.iter().any(|p| p.key == key) {
                a.papers.push(PaperRef { key: key.clone(), folder: folder.clone() });
            }
        }
    }
    by_name
        .into_values()
        .map(|mut a| {
            a.count = a.papers.len();
            a
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn repo_root() -> std::path::PathBuf {
        Path::new(env!("CARGO_MANIFEST_DIR")).parent().unwrap().to_path_buf()
    }

    #[test]
    fn surnames_and_initials() {
        assert_eq!(card_surname("da Silva G."), "da Silva");
        assert_eq!(card_surname("Jay-Gerin J.-P."), "Jay-Gerin");
        assert_eq!(card_surname("Cui J."), "Cui");
        assert_eq!(card_surname("Smith J.R."), "Smith");
        assert_eq!(card_surname("Madonna"), "Madonna");
        assert_eq!(normalise("  Cui   J. "), "Cui J.");
        assert_eq!(fold("Müller-Ñandú"), fold("muller nandu"));
        let b = bib_authors("{Cui, Junkui and {da Silva}, Gabriel and Jay-Gerin, Jean-Paul and others}");
        assert_eq!(b.len(), 3);
        assert_eq!(b[1], ("da Silva".to_string(), "da Silva, Gabriel".to_string()));
    }

    #[test]
    fn full_name_by_position_and_longest_wins() {
        let root = std::env::temp_dir().join(format!("literarthur-authors-{}", std::process::id()));
        let _ = fs::remove_dir_all(&root);
        for (folder, key, authors) in [
            ("a", "A_2001", "[Cui J., Müller K., Solo S.]"),
            ("b", "B_2002", "[Cui J., Cui J.]"),
            ("c", "C_2003", "[Other O., Cui   J.]"),
        ] {
            fs::create_dir_all(root.join("papers").join(folder)).unwrap();
            fs::write(
                root.join("papers").join(folder).join("card.md"),
                format!("---\nkey: {key}\ntitle: T\nauthors: {authors}\ntopic: PFAS\n---\n"),
            )
            .unwrap();
        }
        fs::write(
            root.join("library.bib"),
            "@article{A_2001,\n  author = {Cui, J. and Mueller, Karl and Solo, Sam},\n}\n\
             @article{B_2002,\n  author = {Cui, Junkui and Cui, Jun},\n}\n\
             @article{C_2003,\n  author = \"Other, Olga and Zed, Zoe\",\n}\n",
        )
        .unwrap();
        let l = list(&root);
        let _ = fs::remove_dir_all(&root);
        let find = |n: &str| l.iter().find(|a| a.name == n).unwrap();
        // longest full name wins; same-position surname mismatch (Müller / Mueller) gives none
        assert_eq!(find("Cui J.").full_name.as_deref(), Some("Cui, Junkui"));
        assert_eq!(find("Cui J.").count, 3);
        assert_eq!(find("Müller K.").full_name, None);
        assert_eq!(find("Solo S.").full_name.as_deref(), Some("Solo, Sam"));
        assert_eq!(find("Other O.").full_name.as_deref(), Some("Other, Olga"));
        assert_eq!(l.len(), 4);
    }

    /// The `authors` rows of records.sql (the Python rule's output) against this implementation.
    #[test]
    fn agrees_with_records_sql_on_the_real_repo() {
        let root = repo_root();
        let sql = fs::read_to_string(root.join("records.sql")).unwrap();
        let unq = |s: &str| -> Option<String> {
            let s = s.trim();
            if s == "NULL" {
                return None;
            }
            Some(s.strip_prefix('\'')?.strip_suffix('\'')?.replace("''", "'"))
        };
        let mut want: Vec<(String, Option<String>)> = vec![];
        for line in sql.lines() {
            // columns: name, full_name, orcid, affiliation, email (only the first two are compared here)
            let Some(rest) = line.strip_prefix("INSERT INTO authors (name, full_name, orcid, affiliation, email) VALUES (") else {
                continue;
            };
            let rest = rest.strip_suffix(");").unwrap();
            // the name is quoted and may hold `'` (doubled); the full name follows `', `,
            // and is itself followed by `, ` and the orcid literal (NULL or quoted)
            let (name, rest) = rest.split_once("', ").unwrap();
            let full = if let Some(quoted) = rest.strip_prefix('\'') {
                // scan to the closing quote (a doubled `''` is an escaped quote)
                let b = quoted.as_bytes();
                let mut i = 0;
                loop {
                    if b[i] == b'\'' {
                        if b.get(i + 1) == Some(&b'\'') {
                            i += 2;
                            continue;
                        }
                        break;
                    }
                    i += 1;
                }
                format!("'{}'", &quoted[..i])
            } else {
                rest.split(", ").next().unwrap().to_string()
            };
            want.push((unq(&format!("{name}'")).unwrap(), unq(&full)));
        }
        assert!(want.len() > 50, "only {} authors in records.sql", want.len());
        let got: Vec<(String, Option<String>)> = list(&root).into_iter().map(|a| (a.name, a.full_name)).collect();
        assert_eq!(got, want);
        let find = |n: &str| got.iter().find(|a| a.0 == n).unwrap().1.clone();
        assert_eq!(find("da Silva G."), Some("da Silva, Gabriel".to_string()));
        assert_eq!(find("Jay-Gerin J.-P."), Some("Jay-Gerin, Jean-Paul".to_string()));
    }
}
