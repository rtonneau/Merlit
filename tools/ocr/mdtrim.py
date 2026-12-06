"""Trim Mistral OCR markdown: drop page furniture and back matter.

Shared by mistral-trim-md.py and mistral-ocr.py (--lite). Ported line for line to
crates/core/src/mdtrim.rs, which `literarthur build lite` uses: the two must give the same text
(the Rust tests port tests/test_lite.py's mdtrim cases) until mistral-ocr.py is ported (ticket 23)
and this file goes.

Page markers: a line `<!-- page N -->` (N = 1-based page index in the PDF)
opens each page's text. Trimming never counts them as text, and a marker whose
page was cut with a back-matter section is kept when the text resumes on that
page, so the markers that remain always match the page they precede.
"""

import re
from collections import Counter

BACK = re.compile(
    r"^(?:#+\s*)?\**\s*(acknowledge?ments?|references|bibliography|funding|"
    r"author contributions?|author declarations|declarations|"
    r"conflicts? of interest|competing interests?|"
    r"data availability(?: statement)?|open access)\b",
    re.I,
)
MARKER = re.compile(r"^<!-- page (\d+) -->$")
PAGE = re.compile(
    r"^\d*\s*Page \d+ of \d+\s*\d*$|^\d{1,2} \w+ \d{4} \d\d:\d\d:\d\d$"
)


def page_marker(index):
    """The marker line of the page with 1-based PDF page index `index`."""
    return f"<!-- page {index} -->"


def is_marker(line):
    return MARKER.match(line.strip()) is not None


def strip_markers(text):
    """The text without its page markers (each with the blank line after it)."""
    text = re.sub(r"^<!-- page \d+ -->[ \t]*\n(?:[ \t]*\n)?", "", text, flags=re.M)
    return re.sub(r"\n{3,}", "\n\n", text).strip() + "\n"


def strip_back_matter(lines):
    """Drop back-matter sections found in the last half of the file.

    A cut ends at the next heading that is not back matter, so
    appendices placed after the acknowledgements survive. A page marker and
    the blank line after it are not text: they do not count toward the
    "last half", so markers never move a cut.
    """
    spacer = set()  # indexes of markers and of the blank line after each
    for i, ln in enumerate(lines):
        if is_marker(ln):
            spacer.add(i)
            if i + 1 < len(lines) and not lines[i + 1].strip():
                spacer.add(i + 1)
    total = len(lines) - len(spacer)
    keep, cut, skipping, pending, seen = [], [], False, None, 0
    for n, ln in enumerate(lines):
        if n in spacer:
            if is_marker(ln):
                if skipping:
                    pending = ln.strip()  # the page the cut runs into
                else:
                    keep.append(ln)
            elif not skipping:
                keep.append(ln)
            continue
        i, seen = seen, seen + 1
        st = ln.strip()
        if BACK.match(st) and i > total * 0.5:
            if not skipping:
                cut.append(st[:25])
            skipping = True
        elif skipping and st.startswith("#"):
            skipping = False
            if pending:
                keep += [pending, ""]
            pending = None
        if not skipping:
            keep.append(ln)
    return keep, cut


def strip_running_lines(lines):
    """Drop page furniture: page counters and text lines repeated >= 4x."""
    cnt = Counter(ln.strip() for ln in lines)

    def is_noise(ln):
        s = ln.strip()
        if not s:
            return False
        if PAGE.match(s):
            return True
        return (
            cnt[s] >= 4
            and 12 <= len(s) < 100
            and re.search(r"[A-Za-z]{3}", s)
            and not s.startswith(("\\", "$", "!", "#", "|", "-", "<"))
            and "=" not in s
        )

    removed = Counter(ln.strip() for ln in lines if is_noise(ln))
    return [ln for ln in lines if not is_noise(ln)], removed


def trim(text):
    lines, cut = strip_back_matter(text.split("\n"))
    lines, removed = strip_running_lines(lines)
    out = re.sub(r"\n{3,}", "\n\n", "\n".join(lines)).rstrip() + "\n"
    return out, removed, cut
