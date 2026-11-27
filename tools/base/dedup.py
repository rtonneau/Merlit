"""Is a PDF already in the base? The matching rules shared by the two duplicate checks.

- Before the cost is approved (`.claude/skills/ingest-papers/scan.py`, free): a byte-identical copy
  in the PDF store (`stored_copies`), else the text layer of the PDF (`match_text`): its first DOI
  against the cards' DOIs, and the cards' titles against page 1.
- Before the full OCR (`tools/ocr/mistral-ocr.py`): the DOI and titles read from the OCR of the
  first pages (`match_identity`).

Titles are compared without case, accents, spaces and punctuation. A match is a likely duplicate
for a person to judge, not a proof: a different edition of a paper can share its title, and a first
page can print another paper's DOI. A text title found only after page 1 is ignored (citations).
Only `pdf_text` and `pdf_page_count` need pypdfium2 (tools/requirements.txt); they raise NoText.
"""
import difflib
import hashlib
import re
import unicodedata
from collections import namedtuple
from pathlib import Path

Record = namedtuple("Record", "key folder title doi")  # key is None for a folder with no card yet

DOI = re.compile(r"\b10\.\d{4,9}/[^\s\]\[<>\"'{}()]+(?:\([^\s()]*\)[^\s\]\[<>\"'{}()]*)*", re.I)
TITLE_MIN = 25      # shorter normalised titles are too generic to match
TITLE_RATIO = 0.92  # two extracted titles this alike are the same (OCR slips)


class NoText(Exception):
    """The PDF's text or page count cannot be read on this machine, with the reason."""


def normalise(text):
    folded = unicodedata.normalize("NFKD", text).lower()
    return re.sub(r"[^a-z0-9]", "", folded)


def clean_doi(doi):
    return doi.rstrip(".,;:").lower() if doi else None


def first_doi(pages):
    """The first DOI in the pages' text, in page order."""
    return next((clean_doi(m.group(0)) for text in pages for m in DOI.finditer(text)), None)


def card_record(card):
    """The Record of one card.md, or None when it has no title."""
    text = Path(card).read_text(encoding="utf-8", errors="replace")

    def field(name):
        match = re.search(rf"^{name}:[ \t]*(.*)$", text, re.M)
        return match.group(1).strip() if match else ""

    title = field("title")
    quoted = re.match(r'"((?:[^"\\]|\\.)*)"', title)
    title = quoted.group(1).replace('\\"', '"') if quoted else title.split(" #")[0].strip()
    doi = DOI.match(field("doi").strip("\"'"))
    return Record(field("key") or None, Path(card).parent.name, title,
                  clean_doi(doi.group(0)) if doi else None) if title else None


def base_records(papers):
    """One Record per card in the base's papers/ folder."""
    records = (card_record(card) for card in sorted(Path(papers).glob("*/card.md")))
    return [r for r in records if r]


def match_text(pages, records):
    """[(Record, reason)] for the text of a PDF's first pages (page 1 first)."""
    own = first_doi(pages)
    first = normalise(pages[0]) if pages else ""
    hits = []
    for record in records:
        title = normalise(record.title)
        if own and record.doi == own:
            hits.append((record, "same DOI"))
        elif len(title) >= TITLE_MIN and title in first:
            hits.append((record, "same title on page 1"))
    return hits


def match_identity(doi, titles, records):
    """[(Record, reason)] for a paper's own DOI and the titles read from its first pages."""
    doi = clean_doi(doi)
    wanted = [t for t in map(normalise, titles) if len(t) >= TITLE_MIN]
    hits = []
    for record in records:
        title = normalise(record.title)
        if doi and record.doi == doi:
            hits.append((record, "same DOI"))
        elif len(title) >= TITLE_MIN and any(
                difflib.SequenceMatcher(None, title, t, autojunk=False).ratio() >= TITLE_RATIO for t in wanted):
            hits.append((record, "same title"))
    return hits


def describe(record, reason):
    name = f"{record.key} ({record.folder})" if record.key else f"folder {record.folder}, no card yet"
    return f"likely {name}: {reason}"


def sha256(path):
    digest = hashlib.sha256()
    with open(path, "rb") as handle:
        for block in iter(lambda: handle.read(1 << 20), b""):
            digest.update(block)
    return digest.hexdigest()


def stored_copies(pdfs, store):
    """{pdf: paper folder} for the PDFs with a byte-identical file in the PDF store.

    Only stored files of the same size are read, so OneDrive downloads no other file."""
    sizes = {}
    for pdf in pdfs:
        sizes.setdefault(Path(pdf).stat().st_size, []).append(pdf)
    found = {}
    for kept in sorted(Path(store).glob("papers/*/not_to_use/*.pdf")):
        same_size = sizes.get(kept.stat().st_size)
        if not same_size:
            continue
        digest = sha256(kept)
        for pdf in same_size:
            if sha256(pdf) == digest:
                found.setdefault(pdf, kept.parent.parent.name)
    return found


def _pdfium():
    try:
        import pypdfium2
    except ImportError:
        raise NoText("pypdfium2 is not installed (pip install -r tools/requirements.txt)") from None
    return pypdfium2


def _open(pdf, read):
    pdfium = _pdfium()
    try:
        document = pdfium.PdfDocument(str(pdf))
        try:
            return read(document)
        finally:
            document.close()
    except Exception as error:  # pypdfium2 raises its own error types
        raise NoText(f"unreadable PDF ({type(error).__name__})") from None


def pdf_page_count(pdf):
    return _open(pdf, len)


def pdf_text(pdf, pages=3):
    """The text layer of the first `pages` pages (a scanned page gives an empty string)."""
    return _open(pdf, lambda d: [d[i].get_textpage().get_text_range() for i in range(min(pages, len(d)))])
