//! Python's `difflib.SequenceMatcher` (no junk function, the "popular element" heuristic on, as
//! `difflib.unified_diff` uses it) and `unified_diff`, ported so that a diff lists the same lines
//! in the same order as the Python tools printed them.

use std::collections::HashMap;
use std::hash::Hash;

/// One opcode of [`SequenceMatcher::opcodes`]: `a[i1..i2]` becomes `b[j1..j2]`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Opcode {
    pub tag: Tag,
    pub i1: usize,
    pub i2: usize,
    pub j1: usize,
    pub j2: usize,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Tag {
    Equal,
    Replace,
    Delete,
    Insert,
}

/// `difflib.SequenceMatcher(None, a, b)` (autojunk on).
pub struct SequenceMatcher<'a, T: Eq + Hash> {
    a: &'a [T],
    b: &'a [T],
    /// The positions in `b` of each element, popular elements excluded.
    b2j: HashMap<&'a T, Vec<usize>>,
}

impl<'a, T: Eq + Hash> SequenceMatcher<'a, T> {
    pub fn new(a: &'a [T], b: &'a [T]) -> Self {
        let mut b2j: HashMap<&'a T, Vec<usize>> = HashMap::new();
        for (j, elt) in b.iter().enumerate() {
            b2j.entry(elt).or_default().push(j);
        }
        // Purge the popular elements: more than 1% (+1) of a sequence of 200 or more.
        let n = b.len();
        if n >= 200 {
            let ntest = n / 100 + 1;
            b2j.retain(|_, idxs| idxs.len() <= ntest);
        }
        SequenceMatcher { a, b, b2j }
    }

    /// The longest matching block in `a[alo..ahi]` and `b[blo..bhi]`: the earliest in `a`, then in
    /// `b`, among the longest; extended over popular elements on each side.
    pub fn find_longest_match(&self, alo: usize, ahi: usize, blo: usize, bhi: usize) -> (usize, usize, usize) {
        let (a, b) = (self.a, self.b);
        let (mut besti, mut bestj, mut bestsize) = (alo, blo, 0);
        let mut j2len: HashMap<usize, usize> = HashMap::new();
        for (i, elt) in a.iter().enumerate().take(ahi).skip(alo) {
            let mut newj2len: HashMap<usize, usize> = HashMap::new();
            if let Some(js) = self.b2j.get(elt) {
                for &j in js {
                    if j < blo {
                        continue;
                    }
                    if j >= bhi {
                        break;
                    }
                    let k = if j > 0 { j2len.get(&(j - 1)).copied().unwrap_or(0) } else { 0 } + 1;
                    newj2len.insert(j, k);
                    if k > bestsize {
                        besti = i + 1 - k;
                        bestj = j + 1 - k;
                        bestsize = k;
                    }
                }
            }
            j2len = newj2len;
        }
        // No junk: the extension runs over equal elements, popular ones included.
        while besti > alo && bestj > blo && a[besti - 1] == b[bestj - 1] {
            besti -= 1;
            bestj -= 1;
            bestsize += 1;
        }
        while besti + bestsize < ahi && bestj + bestsize < bhi && a[besti + bestsize] == b[bestj + bestsize] {
            bestsize += 1;
        }
        (besti, bestj, bestsize)
    }

    /// The matching blocks `(i, j, n)`, adjacent ones joined, ending with `(len(a), len(b), 0)`.
    pub fn matching_blocks(&self) -> Vec<(usize, usize, usize)> {
        let (la, lb) = (self.a.len(), self.b.len());
        let mut queue = vec![(0, la, 0, lb)];
        let mut blocks = Vec::new();
        while let Some((alo, ahi, blo, bhi)) = queue.pop() {
            let (i, j, k) = self.find_longest_match(alo, ahi, blo, bhi);
            if k > 0 {
                blocks.push((i, j, k));
                if alo < i && blo < j {
                    queue.push((alo, i, blo, j));
                }
                if i + k < ahi && j + k < bhi {
                    queue.push((i + k, ahi, j + k, bhi));
                }
            }
        }
        blocks.sort_unstable();
        let (mut i1, mut j1, mut k1) = (0, 0, 0);
        let mut joined = Vec::new();
        for (i2, j2, k2) in blocks {
            if i1 + k1 == i2 && j1 + k1 == j2 {
                k1 += k2;
            } else {
                if k1 > 0 {
                    joined.push((i1, j1, k1));
                }
                (i1, j1, k1) = (i2, j2, k2);
            }
        }
        if k1 > 0 {
            joined.push((i1, j1, k1));
        }
        joined.push((la, lb, 0));
        joined
    }

    /// How to turn `a` into `b`.
    pub fn opcodes(&self) -> Vec<Opcode> {
        let (mut i, mut j) = (0, 0);
        let mut out = Vec::new();
        for (ai, bj, size) in self.matching_blocks() {
            let tag = match (i < ai, j < bj) {
                (true, true) => Some(Tag::Replace),
                (true, false) => Some(Tag::Delete),
                (false, true) => Some(Tag::Insert),
                (false, false) => None,
            };
            if let Some(tag) = tag {
                out.push(Opcode { tag, i1: i, i2: ai, j1: j, j2: bj });
            }
            (i, j) = (ai + size, bj + size);
            if size > 0 {
                out.push(Opcode { tag: Tag::Equal, i1: ai, i2: i, j1: bj, j2: j });
            }
        }
        out
    }

    /// The change clusters with up to `n` elements of context.
    pub fn grouped_opcodes(&self, n: usize) -> Vec<Vec<Opcode>> {
        let mut codes = self.opcodes();
        if codes.is_empty() {
            codes.push(Opcode { tag: Tag::Equal, i1: 0, i2: 1, j1: 0, j2: 1 });
        }
        if let Some(c) = codes.first_mut().filter(|c| c.tag == Tag::Equal) {
            c.i1 = c.i1.max(c.i2.saturating_sub(n));
            c.j1 = c.j1.max(c.j2.saturating_sub(n));
        }
        if let Some(c) = codes.last_mut().filter(|c| c.tag == Tag::Equal) {
            c.i2 = c.i2.min(c.i1 + n);
            c.j2 = c.j2.min(c.j1 + n);
        }
        let nn = n + n;
        let mut groups = Vec::new();
        let mut group = Vec::new();
        for mut c in codes {
            if c.tag == Tag::Equal && c.i2 - c.i1 > nn {
                group.push(Opcode {
                    tag: Tag::Equal,
                    i1: c.i1,
                    i2: c.i2.min(c.i1 + n),
                    j1: c.j1,
                    j2: c.j2.min(c.j1 + n),
                });
                groups.push(std::mem::take(&mut group));
                c.i1 = c.i1.max(c.i2.saturating_sub(n));
                c.j1 = c.j1.max(c.j2.saturating_sub(n));
            }
            group.push(c);
        }
        if !group.is_empty() && !(group.len() == 1 && group[0].tag == Tag::Equal) {
            groups.push(group);
        }
        groups
    }
}

/// `difflib._format_range_unified`.
fn unified_range(start: usize, stop: usize) -> String {
    let length = stop - start;
    let beginning = start + 1;
    match length {
        1 => beginning.to_string(),
        0 => format!("{},0", beginning - 1),
        _ => format!("{beginning},{length}"),
    }
}

/// `difflib.unified_diff(a, b, fromfile, tofile, n=n, lineterm="")`: the diff lines, headers included.
pub fn unified_diff(a: &[&str], b: &[&str], fromfile: &str, tofile: &str, n: usize) -> Vec<String> {
    let matcher = SequenceMatcher::new(a, b);
    let mut out = Vec::new();
    for group in matcher.grouped_opcodes(n) {
        if out.is_empty() {
            out.push(format!("--- {fromfile}"));
            out.push(format!("+++ {tofile}"));
        }
        let (first, last) = (group[0], group[group.len() - 1]);
        out.push(format!("@@ -{} +{} @@", unified_range(first.i1, last.i2), unified_range(first.j1, last.j2)));
        for c in group {
            if c.tag == Tag::Equal {
                out.extend(a[c.i1..c.i2].iter().map(|l| format!(" {l}")));
                continue;
            }
            if matches!(c.tag, Tag::Replace | Tag::Delete) {
                out.extend(a[c.i1..c.i2].iter().map(|l| format!("-{l}")));
            }
            if matches!(c.tag, Tag::Replace | Tag::Insert) {
                out.extend(b[c.j1..c.j2].iter().map(|l| format!("+{l}")));
            }
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn lines(s: &str) -> Vec<&str> {
        s.split('\n').collect()
    }

    /// Outputs of Python 3.14's `difflib.unified_diff(a, b, "current", "rebuilt", lineterm="", n=...)`.
    #[test]
    fn unified_diff_is_pythons() {
        let a = lines("a\nb\nc\nd\ne\nf\ng");
        let b = lines("a\nB\nc\nd\ne\nf\nG\nh");
        assert_eq!(
            unified_diff(&a, &b, "current", "rebuilt", 0),
            ["--- current", "+++ rebuilt", "@@ -2 +2 @@", "-b", "+B", "@@ -7 +7,2 @@", "-g", "+G", "+h"]
        );
        assert_eq!(
            unified_diff(&a, &b, "current", "rebuilt", 1),
            [
                "--- current",
                "+++ rebuilt",
                "@@ -1,3 +1,3 @@",
                " a",
                "-b",
                "+B",
                " c",
                "@@ -6,2 +6,3 @@",
                " f",
                "-g",
                "+G",
                "+h"
            ]
        );
        assert!(unified_diff(&a, &a, "x", "y", 0).is_empty());
        assert_eq!(unified_diff(&[], &["x"], "c", "r", 0), ["--- c", "+++ r", "@@ -0,0 +1 @@", "+x"]);
    }

    /// The popular-element heuristic (200 lines or more) changes which lines match, as in Python.
    #[test]
    fn popular_elements_are_purged() {
        let mut a: Vec<String> = Vec::new();
        let mut b: Vec<String> = Vec::new();
        for i in 0..150 {
            a.push(String::new());
            a.push(format!("line {i}"));
            b.push(String::new());
            b.push(if i % 50 == 7 { format!("LINE {i}") } else { format!("line {i}") });
        }
        let a: Vec<&str> = a.iter().map(String::as_str).collect();
        let b: Vec<&str> = b.iter().map(String::as_str).collect();
        let changed: Vec<String> =
            unified_diff(&a, &b, "c", "r", 0).into_iter().filter(|d| !d.starts_with("@@")).collect();
        assert_eq!(changed, ["--- c", "+++ r", "-line 7", "+LINE 7", "-line 57", "+LINE 57", "-line 107", "+LINE 107"]);
    }
}
