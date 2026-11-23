"""Trim Mistral OCR markdown: drop page furniture and back matter.

Shared by mistral-trim-md.py and mistral-ocr.py (--lite).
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
PAGE = re.compile(
    r"^\d*\s*Page \d+ of \d+\s*\d*$|^\d{1,2} \w+ \d{4} \d\d:\d\d:\d\d$"
)


def strip_back_matter(lines):
    """Drop back-matter sections found in the last half of the file.

    A cut ends at the next heading that is not back matter, so
    appendices placed after the acknowledgements survive.
    """
    keep, cut, skipping = [], [], False
    for i, ln in enumerate(lines):
        st = ln.strip()
        if BACK.match(st) and i > len(lines) * 0.5:
            if not skipping:
                cut.append(st[:25])
            skipping = True
        elif skipping and st.startswith("#"):
            skipping = False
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
