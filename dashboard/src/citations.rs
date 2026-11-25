//! Citations inside the base: which papers of the base a paper's bibliography cites, and which
//! papers cite it. Read-only; computed per request from the cards and `assets/references.md`
//! (about 15 papers and 900 entries, so there is nothing to cache or invalidate).
//!
//! An entry of `references.md` is the text after its `<a id="ref-N"></a>` anchor up to the next
//! anchor. It is matched to a base paper
//!
//! 1. by DOI: every DOI written in the entry (`[doi:...]`, `https://doi.org/...`) and the DOI of
//!    entry N of `references.bib` (the `% [N]` block), against the card's `doi:`; lowercase,
//!    `https://doi.org/` and `doi:` stripped;
//! 2. else by title: the normalised title (lowercase alphanumerics) of the card equals that of
//!    the bib entry N, or is contained in the normalised entry text (titles of 20 characters or
//!    more only, so a short title cannot match by chance).
//!
//! A paper matching itself is dropped.

use std::collections::{BTreeSet, HashMap};
use std::fs;
use std::path::Path;

use serde::Serialize;

use crate::frontmatter::{self, Value};

/// A paper of the base, as far as matching needs it.
#[derive(Debug, Clone, PartialEq)]
pub struct BasePaper {
    pub folder: String,
    pub key: String,
    pub doi: Option<String>,
    pub title: String,
}

/// One entry of a paper's bibliography.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct RefEntry {
    pub n: u32,
    pub dois: Vec<String>,
    /// Normalised text of the entry (lowercase alphanumerics).
    pub text: String,
    /// Normalised title of the bib entry N, when there is one.
    pub bib_title: Option<String>,
}

#[derive(Debug, Serialize, PartialEq)]
pub struct Cite {
    pub n: u32,
    pub key: String,
    pub folder: String,
}

#[derive(Debug, Serialize, PartialEq)]
pub struct CitedBy {
    pub key: String,
    pub folder: String,
    /// The first entry of the citing paper's bibliography that matches this paper.
    pub n: u32,
}

#[derive(Debug, Serialize, PartialEq, Default)]
pub struct Citations {
    pub cites: Vec<Cite>,
    pub cited_by: Vec<CitedBy>,
}

/// Lowercase alphanumerics only.
pub fn normalise_title(t: &str) -> String {
    t.replace("&amp;", "&")
        .chars()
        .filter(|c| c.is_alphanumeric())
        .flat_map(|c| c.to_lowercase())
        .collect()
}

/// A DOI in its comparison form: lowercase, without the resolver prefix or `doi:`.
pub fn normalise_doi(d: &str) -> String {
    let mut d = d.trim().to_lowercase();
    for p in ["https://doi.org/", "http://doi.org/", "https://dx.doi.org/", "http://dx.doi.org/", "doi:"] {
        if let Some(r) = d.strip_prefix(p) {
            d = r.trim().to_string();
        }
    }
    d.trim_end_matches(['.', ',', ';', ')', ']', '>', '"', '*']).to_string()
}

/// Every DOI written in `s` (`10.NNNN/suffix`), normalised and without repeats.
pub fn find_dois(s: &str) -> Vec<String> {
    let mut out: Vec<String> = Vec::new();
    let b = s.as_bytes();
    let mut i = 0;
    while let Some(off) = s[i..].find("10.") {
        let at = i + off;
        i = at + 3;
        let digits = b[i..].iter().take_while(|c| c.is_ascii_digit()).count();
        if !(4..=9).contains(&digits) || b.get(i + digits) != Some(&b'/') {
            continue;
        }
        // not in the middle of a number or word
        if at > 0 && (b[at - 1].is_ascii_alphanumeric() || b[at - 1] == b'.') {
            continue;
        }
        let start = at;
        let end = s[i + digits + 1..]
            .find(|c: char| c.is_whitespace() || matches!(c, ')' | ']' | '>' | '"' | '<' | '\u{201d}'))
            .map_or(s.len(), |e| i + digits + 1 + e);
        let doi = normalise_doi(&s[start..end]);
        if doi.len() > digits + 4 && !out.contains(&doi) {
            out.push(doi);
        }
        i = end.max(i);
    }
    out
}

/// The entries of `references.md`, with the DOI and title of the matching `references.bib` block.
pub fn parse_entries(md: &str, bib: Option<&str>) -> Vec<RefEntry> {
    const A: &str = "<a id=\"ref-";
    let mut starts: Vec<(usize, usize, u32)> = Vec::new(); // (anchor start, text start, n)
    let mut i = 0;
    while let Some(off) = md[i..].find(A) {
        let at = i + off;
        let num_at = at + A.len();
        let digits = md[num_at..].bytes().take_while(|c| c.is_ascii_digit()).count();
        let after = num_at + digits;
        if let (Ok(n), Some(rest)) = (md[num_at..after].parse::<u32>(), md[after..].strip_prefix("\"></a>")) {
            starts.push((at, md.len() - rest.len(), n));
        }
        i = after.max(at + 1);
    }
    let bibs = bib.map(parse_bib).unwrap_or_default();
    let mut out = Vec::new();
    for (k, &(_, text_at, n)) in starts.iter().enumerate() {
        let end = starts.get(k + 1).map_or(md.len(), |s| s.0);
        let text = &md[text_at..end];
        let mut dois = find_dois(text);
        let mut bib_title = None;
        if let Some((d, t)) = bibs.get(&n) {
            if let Some(d) = d {
                if !dois.contains(d) {
                    dois.push(d.clone());
                }
            }
            bib_title = t.clone();
        }
        out.push(RefEntry { n, dois, text: normalise_title(text), bib_title });
    }
    out
}

/// `% [N] ...` blocks of a references.bib: N -> (DOI, normalised title).
fn parse_bib(bib: &str) -> HashMap<u32, (Option<String>, Option<String>)> {
    let mut out = HashMap::new();
    let mut cur: Option<u32> = None;
    let mut body = String::new();
    let mut flush = |cur: &mut Option<u32>, body: &mut String| {
        if let Some(n) = cur.take() {
            let doi = field(body, "doi").map(|d| normalise_doi(&d)).filter(|d| !d.is_empty());
            let title = field(body, "title").map(|t| normalise_title(&t)).filter(|t| !t.is_empty());
            out.insert(n, (doi, title));
        }
        body.clear();
    };
    for line in bib.lines() {
        let n = line
            .strip_prefix("% [")
            .and_then(|r| r.split_once(']'))
            .and_then(|(n, _)| n.parse::<u32>().ok());
        if let Some(n) = n {
            flush(&mut cur, &mut body);
            cur = Some(n);
        } else if cur.is_some() {
            body.push_str(line);
            body.push('\n');
        }
    }
    flush(&mut cur, &mut body);
    out
}

/// The value of a BibTeX field written `name={...}` or `name="..."` (case-insensitive name).
fn field(body: &str, name: &str) -> Option<String> {
    let lower = body.to_lowercase();
    let mut from = 0;
    while let Some(off) = lower[from..].find(name) {
        let at = from + off;
        from = at + name.len();
        if at > 0 && (lower.as_bytes()[at - 1] as char).is_ascii_alphanumeric() {
            continue;
        }
        let rest = body[from..].trim_start();
        let Some(rest) = rest.strip_prefix('=') else { continue };
        let rest = rest.trim_start();
        let mut chars = rest.char_indices();
        match chars.next() {
            Some((_, '{')) => {
                let mut depth = 1;
                for (j, c) in chars {
                    match c {
                        '{' => depth += 1,
                        '}' => {
                            depth -= 1;
                            if depth == 0 {
                                return Some(rest[1..j].to_string());
                            }
                        }
                        _ => {}
                    }
                }
            }
            Some((_, '"')) => return rest[1..].split('"').next().map(str::to_string),
            _ => {}
        }
    }
    None
}

/// The base papers an entry cites: those with a DOI found in the entry, else those whose title
/// matches. A paper never matches itself.
pub fn match_entry<'a>(e: &RefEntry, base: &'a [BasePaper], own_folder: &str) -> Vec<&'a BasePaper> {
    let by_doi: Vec<&BasePaper> = base
        .iter()
        .filter(|p| p.folder != own_folder)
        .filter(|p| p.doi.as_ref().is_some_and(|d| e.dois.contains(d)))
        .collect();
    if !by_doi.is_empty() {
        return by_doi;
    }
    base.iter()
        .filter(|p| p.folder != own_folder)
        .filter(|p| {
            let t = normalise_title(&p.title);
            !t.is_empty()
                && (e.bib_title.as_deref() == Some(t.as_str()) || (t.len() >= 20 && e.text.contains(&t)))
        })
        .collect()
}

/// Every paper of the base with a card: folder, key, DOI, title.
pub fn base_papers(root: &Path) -> Vec<BasePaper> {
    let Ok(entries) = fs::read_dir(root.join("papers")) else {
        return vec![];
    };
    let mut dirs: Vec<String> = entries
        .flatten()
        .filter(|e| e.path().is_dir())
        .map(|e| e.file_name().to_string_lossy().into_owned())
        .collect();
    dirs.sort();
    let mut out = Vec::new();
    for folder in dirs {
        let Ok(bytes) = fs::read(root.join("papers").join(&folder).join("card.md")) else {
            continue;
        };
        let (fm, _) = frontmatter::parse(&String::from_utf8_lossy(&bytes));
        let text = |k: &str| match fm.get(k) {
            Some(Value::Text(t)) if !t.is_empty() => Some(t.clone()),
            _ => None,
        };
        let (Some(key), Some(title)) = (text("key"), text("title")) else {
            continue;
        };
        out.push(BasePaper { folder, key, doi: text("doi").map(|d| normalise_doi(&d)).filter(|d| !d.is_empty()), title });
    }
    out
}

fn entries_of(root: &Path, folder: &str) -> Vec<RefEntry> {
    let assets = root.join("papers").join(folder).join("assets");
    let read = |n: &str| fs::read(assets.join(n)).ok().map(|b| String::from_utf8_lossy(&b).into_owned());
    match read("references.md") {
        Some(md) => parse_entries(&md, read("references.bib").as_deref()),
        None => vec![],
    }
}

/// The citations of one folder; `base` comes from [`base_papers`].
pub fn for_paper(root: &Path, base: &[BasePaper], folder: &str) -> Citations {
    let mut c = Citations::default();
    for e in entries_of(root, folder) {
        for p in match_entry(&e, base, folder) {
            c.cites.push(Cite { n: e.n, key: p.key.clone(), folder: p.folder.clone() });
        }
    }
    let mut seen = BTreeSet::new();
    for other in base.iter().filter(|p| p.folder != folder) {
        for e in entries_of(root, &other.folder) {
            if match_entry(&e, base, &other.folder).iter().any(|p| p.folder == folder)
                && seen.insert(other.folder.clone())
            {
                c.cited_by.push(CitedBy { key: other.key.clone(), folder: other.folder.clone(), n: e.n });
            }
        }
    }
    c.cites.sort_by(|a, b| (a.n, &a.key).cmp(&(b.n, &b.key)));
    c.cited_by.sort_by(|a, b| a.key.cmp(&b.key));
    c
}

#[cfg(test)]
mod tests {
    use super::*;

    fn bp(folder: &str, key: &str, doi: Option<&str>, title: &str) -> BasePaper {
        BasePaper { folder: folder.into(), key: key.into(), doi: doi.map(normalise_doi), title: title.into() }
    }

    const MD: &str = "# References\n\n<a id=\"ref-1\"></a>**[1]** A. B, “Alpha beta,” J., 2020. [doi:10.1021/ACS.est.9b05565](https://doi.org/10.1021/ACS.est.9b05565)\n\n<a id=\"ref-2\"></a>**[2]** C. D, “Some Long Title About Radiolysis,” J., 2021.\n\n<a id=\"ref-3\"></a>**[3]** E. F, “Unrelated,” J., 2019.\n";
    const BIB: &str = "% [1] A. B\n@article{A_2020, title={Alpha &amp; beta}, DOI={10.1021/acs.est.9b05565} }\n\n% [3] E. F\n@article{E_2019, title={Unrelated}, DOI={10.9999/zzz.1} }\n";

    #[test]
    fn doi_and_title_normalisation() {
        assert_eq!(normalise_doi("https://doi.org/10.1021/ACS.est.9b05565."), "10.1021/acs.est.9b05565");
        assert_eq!(normalise_doi("DOI:10.1/X"), "10.1/x");
        assert_eq!(normalise_title("Per- and  Poly-fluoro (PFAS): A Review!"), "perandpolyfluoropfasareview");
        assert_eq!(find_dois("see [doi:10.1021/a.b-1](https://doi.org/10.1021/a.b-1) and 1210.5555/x"), vec!["10.1021/a.b-1"]);
    }

    #[test]
    fn entries_carry_dois_text_and_bib() {
        let e = parse_entries(MD, Some(BIB));
        assert_eq!(e.iter().map(|e| e.n).collect::<Vec<_>>(), vec![1, 2, 3]);
        assert_eq!(e[0].dois, vec!["10.1021/acs.est.9b05565"]);
        assert_eq!(e[0].bib_title.as_deref(), Some("alphabeta"));
        assert_eq!(e[2].dois, vec!["10.9999/zzz.1"]); // from the bib only
        assert!(e[1].dois.is_empty() && e[1].bib_title.is_none());
    }

    #[test]
    fn matches_by_doi_then_title_and_drops_self() {
        let e = parse_entries(MD, Some(BIB));
        let base = vec![
            bp("f_a", "A_2020", Some("10.1021/acs.est.9b05565"), "Alpha beta"),
            bp("f_t", "T_2021", None, "Some long title about radiolysis"),
            bp("f_s", "S_2019", Some("10.9999/zzz.1"), "Unrelated"),
            bp("f_short", "Sh_2000", None, "Alpha"),
        ];
        let m = |i: usize, own: &str| match_entry(&e[i], &base, own).iter().map(|p| p.key.clone()).collect::<Vec<_>>();
        assert_eq!(m(0, "x"), vec!["A_2020"]); // DOI, case-insensitive
        assert_eq!(m(1, "x"), vec!["T_2021"]); // title contained in the entry
        assert_eq!(m(2, "x"), vec!["S_2019"]);
        assert!(m(0, "f_a").is_empty()); // self-citation dropped
        // short titles never match by containment
        assert!(!m(0, "x").contains(&"Sh_2000".to_string()));
        // title equal to the bib title
        let e2 = RefEntry { n: 1, bib_title: Some("alpha".into()), ..Default::default() };
        assert_eq!(match_entry(&e2, &base, "x")[0].key, "Sh_2000");
    }

    #[test]
    fn for_paper_lists_cites_and_cited_by() {
        let root = std::env::temp_dir().join(format!("literarthur-cit-{}", std::process::id()));
        let _ = fs::remove_dir_all(&root);
        let card = |key: &str, doi: &str, title: &str| {
            format!("---\nkey: {key}\ntitle: {title}\ntopic: PFAS\ndoi: {doi}\n---\n")
        };
        for (f, k, d, t) in [("p_a", "A_2020", "10.1000/a", "Paper A about things"), ("p_b", "B_2021", "10.1000/b", "Paper B about stuff")] {
            fs::create_dir_all(root.join("papers").join(f).join("assets")).unwrap();
            fs::write(root.join("papers").join(f).join("card.md"), card(k, d, t)).unwrap();
        }
        // B cites A twice and itself once
        fs::write(
            root.join("papers/p_b/assets/references.md"),
            "<a id=\"ref-1\"></a>**[1]** x [doi:10.1000/a](https://doi.org/10.1000/a)\n\n<a id=\"ref-2\"></a>**[2]** y https://doi.org/10.1000/B\n\n<a id=\"ref-3\"></a>**[3]** z https://doi.org/10.1000/a\n",
        )
        .unwrap();
        let base = base_papers(&root);
        let b = for_paper(&root, &base, "p_b");
        assert_eq!(b.cites.iter().map(|c| (c.n, c.key.as_str())).collect::<Vec<_>>(), vec![(1, "A_2020"), (3, "A_2020")]);
        assert!(b.cited_by.is_empty());
        let a = for_paper(&root, &base, "p_a");
        assert!(a.cites.is_empty());
        assert_eq!(a.cited_by, vec![CitedBy { key: "B_2021".into(), folder: "p_b".into(), n: 1 }]);
        let _ = fs::remove_dir_all(&root);
    }

    #[test]
    fn real_base_gao_cites_cui_and_winchell_not_itself() {
        let root = Path::new(env!("CARGO_MANIFEST_DIR")).parent().unwrap().to_path_buf();
        let base = base_papers(&root);
        let gao = base.iter().find(|p| p.key == "Gao_2020").unwrap().folder.clone();
        let cui = base.iter().find(|p| p.key == "Cui_2020").unwrap().folder.clone();
        let g = for_paper(&root, &base, &gao);
        let ns: Vec<u32> = g.cites.iter().filter(|c| c.key == "Cui_2020").map(|c| c.n).collect();
        assert_eq!(ns, vec![54, 70]);
        let c = for_paper(&root, &base, &cui);
        assert!(c.cited_by.iter().any(|x| x.key == "Gao_2020"));
        let win = base.iter().find(|p| p.key.starts_with("Winchell")).unwrap().folder.clone();
        let w = for_paper(&root, &base, &win);
        assert!(w.cites.iter().all(|x| x.folder != win));
        assert!(w.cited_by.iter().all(|x| x.folder != win));
    }
}
