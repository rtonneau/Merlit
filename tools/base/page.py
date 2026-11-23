#!/usr/bin/env python3
"""Locate (and optionally render) one page of a paper's PDF in the PDF store.

Usage: python tools/base/page.py KEY PAGE [--png] [ROOT]

KEY is the paper's key from its card (e.g. Chappuis_2024). PAGE is the PDF page
index, 1-based: the same "PDF p. N" convention as the `<!-- page N -->` markers
in the .lite.md files. Prints the PDF path in the store ($LITERARTHUR_PDF_ROOT)
and the page index. With --png the page is also rendered to a PNG in the OS
temp directory and its path printed (needs pypdfium2 and Pillow, see
tools/requirements.txt). ROOT defaults to the repository root.
"""

import os
import re
import sys
import tempfile
from pathlib import Path

sys.path.insert(0, str(Path(__file__).resolve().parent))
from build import STORE_VAR, load_cards  # noqa: E402
from check import PAPERS_DIR, REPO_ROOT  # noqa: E402

RENDER_SCALE = 2.0  # 72 dpi * 2


class PageError(Exception):
    pass


def find_pdf(root, key):
    """(folder, PDF path in the store) for a card key."""
    store = os.environ.get(STORE_VAR, "").strip()
    if not store:
        raise PageError(f"environment variable {STORE_VAR} is not set (the PDF store root); set it and retry")
    folders = [folder for fm, folder in load_cards(root) if fm["key"] == key]
    if not folders:
        raise PageError(f"no paper with key {key!r} in {Path(root) / PAPERS_DIR}")
    folder = folders[0]
    pdf_dir = Path(store) / PAPERS_DIR / folder / "not_to_use"
    pdfs = sorted(pdf_dir.glob("*.pdf")) if pdf_dir.is_dir() else []
    if not pdfs:
        raise PageError(f"no PDF for {key} in the PDF store: {pdf_dir}")
    if len(pdfs) > 1:
        raise PageError(f"several PDFs for {key} in the PDF store: {pdf_dir}")
    return folder, pdfs[0]


def open_pdf(pdf):
    try:
        import pypdfium2
    except ImportError:
        raise PageError("pypdfium2 is required: pip install -r tools/requirements.txt") from None
    return pypdfium2.PdfDocument(str(pdf))


def render_png(doc, page, key):
    safe = re.sub(r"[^A-Za-z0-9_.-]", "_", key)
    out = Path(tempfile.gettempdir()) / f"literarthur_{safe}_p{page}.png"
    doc[page - 1].render(scale=RENDER_SCALE).to_pil().save(out)
    return out


def run(key, page, png, root):
    _, pdf = find_pdf(root, key)
    doc = open_pdf(pdf)
    try:
        count = len(doc)
        if page < 1 or page > count:
            raise PageError(f"page {page} out of range: {pdf.name} has {count} pages (PDF page index 1-{count})")
        print(f"PDF: {pdf}")
        print(f"PDF p. {page} of {count}")
        if png:
            print(f"PNG: {render_png(doc, page, key)}")
    finally:
        doc.close()


def main(argv):
    args = [a for a in argv[1:] if a != "--png"]
    png = len(args) != len(argv) - 1
    if len(args) not in (2, 3) or not args[1].isdigit():
        print(__doc__)
        return 2
    root = Path(args[2]) if len(args) == 3 else REPO_ROOT
    try:
        run(args[0], int(args[1]), png, root)
    except PageError as err:
        print(f"error: {err}", file=sys.stderr)
        return 1
    return 0


if __name__ == "__main__":
    sys.exit(main(sys.argv))
