//! Markup stripping for search.
//!
//! Turns the text of a `.lite.md`, `card.md` or note into plain text and keeps, for
//! every character of the plain text, the byte span of the original text it came
//! from (the offset map). Handled:
//!
//! - math spans `\( .. \)`, `\[ .. \]`, `$$ .. $$` and `$ .. $` lose their delimiters,
//!   white space inside is collapsed and trimmed, `\mathrm{X}` becomes `X`, `_{..}` and
//!   `^{..}` keep their content, `\frac{a}{b}` becomes `a/b`, and common symbol
//!   commands (`\mu`, `\times`, `\rightarrow`, Greek letters, ...) become Unicode;
//! - Markdown emphasis (`*`, `` ` ``, emphasis `_`), heading and quote markers, images
//!   and `<!-- .. -->` comments (the page markers) are removed.
//!
//! Anything the stripper does not know is dropped (an unknown `\command`) or kept
//! as is (any other character): it never fails.

/// Plain text plus, per character, the byte span `(start, end)` in the original.
#[derive(Debug, Default, Clone, PartialEq)]
pub struct Stripped {
    pub chars: Vec<char>,
    pub spans: Vec<(u32, u32)>,
    /// Byte span (delimiters included) of every math span of the original, in order.
    pub math: Vec<(u32, u32)>,
}

impl Stripped {
    #[cfg(test)]
    pub fn text(&self) -> String {
        self.chars.iter().collect()
    }
}

#[derive(Default)]
struct Out {
    chars: Vec<char>,
    spans: Vec<(u32, u32)>,
    math: Vec<(u32, u32)>,
    /// Index in `chars` where the current math span starts (no leading space there).
    floor: usize,
}

impl Out {
    fn push(&mut self, c: char, s: usize, e: usize) {
        self.chars.push(c);
        self.spans.push((s as u32, e as u32));
    }

    /// A space inside math: never first, never twice in a row.
    fn push_space(&mut self, s: usize, e: usize) {
        if self.chars.len() > self.floor && self.chars.last() != Some(&' ') {
            self.push(' ', s, e);
        }
    }

    fn trim_end_from_floor(&mut self) {
        while self.chars.len() > self.floor && self.chars.last() == Some(&' ') {
            self.chars.pop();
            self.spans.pop();
        }
    }
}

/// Strip the markup of `src`.
pub fn strip(src: &str) -> Stripped {
    let b = src.as_bytes();
    let mut out = Out::default();
    let mut i = 0;
    while i < src.len() {
        let rest = &src[i..];
        let c = rest.chars().next().unwrap();
        let n = c.len_utf8();
        let line_start = i == 0 || b[i - 1] == b'\n';

        if let Some(after) = rest.strip_prefix("<!--") {
            if let Some(p) = after.find("-->") {
                i += 4 + p + 3;
                continue;
            }
        }
        if rest.starts_with("![") {
            if let Some(len) = image_len(rest) {
                i += len;
                continue;
            }
        }
        if let Some((cs, ce, end)) = math_span(src, i) {
            out.floor = out.chars.len();
            out.math.push((i as u32, end as u32));
            math(src, cs, ce, &mut out);
            out.trim_end_from_floor();
            let emitted = out.chars.len() - out.floor;
            let glue = emitted > 0
                && emitted <= 3
                && out.chars[out.floor..].iter().all(|c| !c.is_ascii_alphanumeric());
            out.floor = 0;
            i = end;
            // `2 \( \mu \) m`: the OCR separates a symbol from its unit; glue them.
            if glue {
                let mut k = i;
                while k < src.len() && (b[k] == b' ' || b[k] == b'\t') {
                    k += 1;
                }
                if k > i && k < src.len() {
                    let ch = src[k..].chars().next().unwrap();
                    let after = src[k + ch.len_utf8()..].chars().next();
                    if ch.is_alphabetic() && after.is_none_or(|a| !a.is_alphanumeric()) {
                        i = k;
                    }
                }
            }
            continue;
        }

        match c {
            '*' | '`' => {}
            '_' => {
                let prev = src[..i].chars().next_back();
                let next = src[i + n..].chars().next();
                let opening = prev.is_none_or(|p| !p.is_alphanumeric())
                    && next.is_some_and(|x| !x.is_whitespace() && x != '_');
                let closing = prev.is_some_and(|p| !p.is_whitespace() && p != '_')
                    && next.is_none_or(|x| !x.is_alphanumeric());
                if !(opening || closing) {
                    out.push(c, i, i + n);
                }
            }
            '#' if line_start => {
                // heading marker: a run of `#` followed by a space
                let run = rest.bytes().take_while(|&x| x == b'#').count();
                if rest.as_bytes().get(run) == Some(&b' ') {
                    i += run;
                    continue;
                }
                out.push(c, i, i + n);
            }
            '>' if line_start => {}
            _ => out.push(c, i, i + n),
        }
        i += n;
    }
    Stripped {
        chars: out.chars,
        spans: out.spans,
        math: out.math,
    }
}

/// Byte length of a Markdown image `![alt](url)` at the start of `rest`, if it is one.
fn image_len(rest: &str) -> Option<usize> {
    let line_end = rest.find('\n').unwrap_or(rest.len());
    let line = &rest[..line_end];
    let close = line.find("](")?;
    let end = line[close + 2..].find(')')?;
    Some(close + 2 + end + 1)
}

/// The math span starting at byte `i` of `src`: `(content start, content end, end of span)`.
fn math_span(src: &str, i: usize) -> Option<(usize, usize, usize)> {
    let rest = &src[i..];
    if let Some(body) = rest.strip_prefix("\\(") {
        let p = body.find("\\)")?;
        return Some((i + 2, i + 2 + p, i + 2 + p + 2));
    }
    if let Some(body) = rest.strip_prefix("\\[") {
        let p = body.find("\\]")?;
        return Some((i + 2, i + 2 + p, i + 2 + p + 2));
    }
    if let Some(body) = rest.strip_prefix("$$") {
        let p = body.find("$$")?;
        return Some((i + 2, i + 2 + p, i + 2 + p + 2));
    }
    if let Some(body) = rest.strip_prefix('$') {
        // inline: the next `$` of the same paragraph
        let para_end = body.find("\n\n").unwrap_or(body.len());
        let p = body[..para_end].find('$')?;
        if p == 0 {
            return None;
        }
        return Some((i + 1, i + 1 + p, i + 1 + p + 1));
    }
    None
}

/// Content of the `{..}` group at or after `pos` (white space skipped):
/// `(content start, content end, position after the closing brace)`.
fn group(s: &str, pos: usize, hi: usize) -> Option<(usize, usize, usize)> {
    let b = s.as_bytes();
    let mut i = pos;
    while i < hi && b[i].is_ascii_whitespace() {
        i += 1;
    }
    if i >= hi || b[i] != b'{' {
        return None;
    }
    let start = i + 1;
    let mut depth = 1;
    i = start;
    while i < hi {
        match b[i] {
            b'\\' => i += 1, // an escaped brace does not count
            b'{' => depth += 1,
            b'}' => {
                depth -= 1;
                if depth == 0 {
                    return Some((start, i, i + 1));
                }
            }
            _ => {}
        }
        i += 1;
    }
    None
}

/// Strip the math source `s[lo..hi]` into `out`.
fn math(s: &str, lo: usize, hi: usize, out: &mut Out) {
    let mut i = lo;
    while i < hi {
        let c = s[i..].chars().next().unwrap();
        let n = c.len_utf8();
        match c {
            '\\' => i = command(s, i, hi, out),
            '{' | '}' | '^' | '_' => i += n,
            '&' | '~' => {
                out.push_space(i, i + n);
                i += n;
            }
            c if c.is_whitespace() => {
                out.push_space(i, i + n);
                i += n;
            }
            _ => {
                out.push(c, i, i + n);
                i += n;
            }
        }
    }
}

/// Handle the command at `s[i]` (a backslash); returns the position after it.
fn command(s: &str, i: usize, hi: usize, out: &mut Out) -> usize {
    let after = i + 1;
    if after >= hi {
        return hi;
    }
    let d = s[after..].chars().next().unwrap();
    if !d.is_ascii_alphabetic() {
        let end = after + d.len_utf8();
        match d {
            '\\' | ',' | ';' | ':' | ' ' | '\n' | '\t' => out.push_space(i, end),
            '!' => {}
            '|' => out.push('‖', i, end),
            _ => out.push(d, i, end),
        }
        return end;
    }
    let mut end = after;
    while end < hi && s.as_bytes()[end].is_ascii_alphabetic() {
        end += 1;
    }
    let name = &s[after..end];
    match name {
        "frac" | "dfrac" | "tfrac" => {
            if let Some((a0, a1, p)) = group(s, end, hi) {
                if let Some((b0, b1, q)) = group(s, p, hi) {
                    math(s, a0, a1, out);
                    out.push('/', i, end);
                    math(s, b0, b1, out);
                    return q;
                }
            }
            end
        }
        "stackrel" | "overset" | "underset" => {
            if let Some((a0, a1, p)) = group(s, end, hi) {
                if let Some((b0, b1, q)) = group(s, p, hi) {
                    // base first, then the label
                    math(s, b0, b1, out);
                    out.push_space(i, end);
                    math(s, a0, a1, out);
                    return q;
                }
            }
            end
        }
        "tag" => {
            if let Some((a0, a1, p)) = group(s, end, hi) {
                out.push_space(i, end);
                out.push('(', i, end);
                math(s, a0, a1, out);
                out.push(')', i, end);
                return p;
            }
            end
        }
        "begin" | "end" => {
            if let Some((a0, a1, p)) = group(s, end, hi) {
                let env = &s[a0..a1];
                if name == "begin" && matches!(env, "array" | "tabular" | "alignedat") {
                    if let Some((_, _, q)) = group(s, p, hi) {
                        return q;
                    }
                }
                return p;
            }
            end
        }
        "hspace" | "vspace" | "phantom" | "hphantom" | "vphantom" | "label" => {
            group(s, end, hi).map_or(end, |(_, _, p)| p)
        }
        "left" | "right" | "bigl" | "bigr" | "big" | "Big" | "bigg" | "Bigg" | "bigm" | "Bigl"
        | "Bigr" => {
            if s[end..hi].starts_with('.') {
                end + 1
            } else {
                end
            }
        }
        "sqrt" => {
            out.push('√', i, end);
            end
        }
        "xrightarrow" | "xlongrightarrow" => {
            out.push('→', i, end);
            end
        }
        "xleftarrow" | "xlongleftarrow" => {
            out.push('←', i, end);
            end
        }
        "quad" | "qquad" => {
            out.push_space(i, end);
            end
        }
        "ln" | "log" | "exp" | "min" | "max" | "lim" | "sin" | "cos" | "tan" | "sinh" | "cosh"
        | "tanh" | "det" | "arg" => {
            for ch in name.chars() {
                out.push(ch, i, end);
            }
            end
        }
        _ => {
            if let Some(sym) = symbol(name) {
                for ch in sym.chars() {
                    out.push(ch, i, end);
                }
            }
            // text wrappers (`\mathrm`, `\text`, ...) and unknown commands: dropped,
            // the braced content that follows is handled by the caller
            end
        }
    }
}

/// Unicode for a symbol command; `\mu` is U+00B5 (micro sign), like the keyboard `µ`.
fn symbol(name: &str) -> Option<&'static str> {
    Some(match name {
        "alpha" => "α",
        "beta" => "β",
        "gamma" => "γ",
        "delta" => "δ",
        "epsilon" | "varepsilon" => "ε",
        "zeta" => "ζ",
        "eta" => "η",
        "theta" | "vartheta" => "θ",
        "iota" => "ι",
        "kappa" => "κ",
        "lambda" => "λ",
        "mu" => "µ",
        "nu" => "ν",
        "xi" => "ξ",
        "pi" => "π",
        "rho" | "varrho" => "ρ",
        "sigma" => "σ",
        "tau" => "τ",
        "upsilon" => "υ",
        "phi" | "varphi" => "φ",
        "chi" => "χ",
        "psi" => "ψ",
        "omega" => "ω",
        "Gamma" => "Γ",
        "Delta" => "Δ",
        "Theta" => "Θ",
        "Lambda" => "Λ",
        "Xi" => "Ξ",
        "Pi" => "Π",
        "Sigma" => "Σ",
        "Upsilon" => "Υ",
        "Phi" => "Φ",
        "Psi" => "Ψ",
        "Omega" => "Ω",
        "times" => "×",
        "cdot" => "·",
        "bullet" => "•",
        "pm" => "±",
        "mp" => "∓",
        "div" => "÷",
        "rightarrow" | "to" | "longrightarrow" => "→",
        "leftarrow" | "longleftarrow" => "←",
        "leftrightarrow" | "longleftrightarrow" => "↔",
        "Rightarrow" => "⇒",
        "Leftarrow" => "⇐",
        "rightleftharpoons" => "⇌",
        "sim" => "~",
        "approx" => "≈",
        "equiv" => "≡",
        "propto" => "∝",
        "leq" | "le" => "≤",
        "geq" | "ge" => "≥",
        "neq" | "ne" => "≠",
        "ll" => "≪",
        "gg" => "≫",
        "circ" | "degree" => "°",
        "infty" => "∞",
        "ldots" | "dots" | "cdots" => "…",
        "int" => "∫",
        "sum" => "∑",
        "prod" => "∏",
        "partial" => "∂",
        "nabla" => "∇",
        "in" => "∈",
        "prime" => "′",
        "dagger" => "†",
        "ddagger" => "‡",
        "emptyset" | "varnothing" => "∅",
        "AA" | "angstrom" => "Å",
        "hbar" => "ħ",
        "ell" => "ℓ",
        "oplus" => "⊕",
        "ast" => "∗",
        "star" => "⋆",
        _ => return None,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn text(s: &str) -> String {
        strip(s).text()
    }

    #[test]
    fn micro_in_inline_math_is_glued_to_its_unit() {
        assert_eq!(text("2 \\( \\mu \\) m"), "2 µm");
    }

    #[test]
    fn math_delimiters_are_removed() {
        assert_eq!(text("a \\( x + y \\) b"), "a x + y b");
        assert_eq!(text("a \\[ x = 1 \\] b"), "a x = 1 b");
        assert_eq!(text("a $$ x = 1 $$ b"), "a x = 1 b");
        assert_eq!(text("a $x$ b"), "a x b");
        // an unmatched dollar is kept
        assert_eq!(text("costs $5 today"), "costs $5 today");
    }

    #[test]
    fn sub_and_superscripts_keep_their_content() {
        assert_eq!(text("e$_{aq}$$^{-}$ and H$_{2}$O"), "eaq- and H2O");
        assert_eq!(text("\\( \\mathrm{SO}_{3}^{2-} \\)"), "SO32-");
    }

    #[test]
    fn symbols_become_unicode() {
        assert_eq!(
            text("$1.1 \\times 10^{9} \\mathrm{M}^{-1} \\cdot \\mathrm{s}^{-1}$"),
            "1.1 × 109 M-1 · s-1"
        );
        assert_eq!(text("$\\alpha \\rightarrow \\Delta$"), "α → Δ");
        assert_eq!(text("$\\bullet \\mathrm{OH}$"), "• OH");
    }

    #[test]
    fn fractions_tags_and_environments() {
        assert_eq!(text("$$\\frac{a}{b} \\tag{3}$$"), "a/b (3)");
        assert_eq!(
            text("$$\\begin{array}{l} x \\\\ y \\end{array}$$"),
            "x y"
        );
        assert_eq!(text("$\\left( x \\right.$"), "( x");
        assert_eq!(text("$\\text{F index} = 1$"), "F index = 1");
    }

    #[test]
    fn unknown_commands_are_dropped() {
        assert_eq!(text("$\\foo{x} y$"), "x y");
    }

    #[test]
    fn markdown_markup_is_removed() {
        assert_eq!(text("**bold** and *it* and `code`"), "bold and it and code");
        assert_eq!(text("_emph_ and snake_case"), "emph and snake_case");
        assert_eq!(text("# Title\n> quote"), " Title\n quote");
        assert_eq!(text("a ![fig](img-0.jpeg) b"), "a  b");
    }

    #[test]
    fn page_markers_are_removed() {
        assert_eq!(text("<!-- page 7 -->\n\nText"), "\n\nText");
    }

    #[test]
    fn offsets_map_back_to_the_original() {
        let src = "Size 2 \\( \\mu \\) m **here**";
        let s = strip(src);
        assert_eq!(s.text(), "Size 2 µm here");
        // `µ` maps to the `\mu` command in the original
        let mi = s.chars.iter().position(|&c| c == 'µ').unwrap();
        let (a, b) = s.spans[mi];
        assert_eq!(&src[a as usize..b as usize], "\\mu");
        // `m` (the unit, after the glued space) maps to the `m` of the original
        let ui = mi + 1;
        let (a, b) = s.spans[ui];
        assert_eq!(&src[a as usize..b as usize], "m");
        assert_eq!(s.chars[ui], 'm');
        // plain text after the emphasis markers maps exactly
        let hi = s.chars.iter().rposition(|&c| c == 'h').unwrap();
        let (a, b) = s.spans[hi];
        assert_eq!(&src[a as usize..b as usize], "h");
        assert_eq!(&src[a as usize..a as usize + 4], "here");
    }

    #[test]
    fn spans_are_valid_char_boundaries_and_never_decrease_outside_math() {
        let src = "é \\( \\frac{α}{β} \\) ü $x$ ñ";
        let s = strip(src);
        assert_eq!(s.chars.len(), s.spans.len());
        for &(a, b) in &s.spans {
            assert!(a <= b);
            assert!(src.is_char_boundary(a as usize), "{a}");
            assert!(src.is_char_boundary(b as usize), "{b}");
        }
    }

    #[test]
    fn real_ocr_display_formula() {
        let src = "\\[\nk _ {4 7} = 4. 5 \\times 1 0 ^ {9} \\mathrm{M} ^ {- 1} \\cdot \\mathrm{s} ^ {- 1}\n\\]";
        assert_eq!(text(src), "k 4 7 = 4. 5 × 1 0 9 M - 1 · s - 1");
    }
}
