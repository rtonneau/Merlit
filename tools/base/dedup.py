"""Is a PDF already in the base? The two duplicate checks, now answered by `literarthur dedup`.

- Before the cost is approved (`.claude/skills/ingest-papers/scan.py`, free): a byte-identical copy
  in the PDF store (`stored_copies`), else the text layer of the PDF (`match_text`): its first DOI
  against the cards' DOIs, and the cards' titles against page 1.
- Before the full OCR (`tools/ocr/mistral-ocr.py`): the DOI and titles read from the OCR of the
  first pages (`match_identity`).

The matching rules (case, accent and punctuation-blind titles, the DOI pattern, the title ratio)
live in the Rust core, `crates/core/src/dedup.rs`; this module runs the `literarthur` command and
turns its JSON into Records. What stays here is the part that needs a PDF library: `pdf_text` and
`pdf_page_count` (pypdfium2, tools/requirements.txt; they raise NoText), and `sha256`. This shim
goes with mistral-ocr.py and scan.py when they are ported (ticket 23 of the Rust migration).
"""
import hashlib
import json
import subprocess
from collections import namedtuple
from pathlib import Path

Record = namedtuple("Record", "key folder title doi")  # key is None for a folder with no card yet


class NoText(Exception):
    """The PDF's text or page count cannot be read on this machine, with the reason."""


def _command(*args, payload=None):
    """The JSON answer of `literarthur [--root R] dedup ...`; RuntimeError when the command is not
    installed, OSError when it refuses (its message is the reason)."""
    from tasks import literarthur_bin  # noqa: PLC0415  (tasks imports check: only when needed)
    cmd = [literarthur_bin(), "dedup", *args]
    data = None if payload is None else json.dumps(payload).encode("utf-8")
    r = subprocess.run(cmd, input=data, capture_output=True)
    if r.returncode != 0:
        raise OSError(r.stderr.decode("utf-8", "replace").strip().removeprefix("literarthur: "))
    return json.loads(r.stdout.decode("utf-8"))


def _record(d):
    return Record(d.get("key"), d["folder"], d.get("title") or "", d.get("doi"))


def _hits(answer):
    return [(_record(h), h["reason"]) for h in answer["hits"]]


def first_doi(pages):
    """The first DOI in the pages' text, in page order."""
    return _command("match-text", payload={"pages": list(pages), "records": []})["first_doi"]


def base_records(papers):
    """One Record per card in the base's papers/ folder."""
    return [_record(d) for d in _command("records", "--papers", str(papers))]


def match_text(pages, records):
    """[(Record, reason)] for the text of a PDF's first pages (page 1 first)."""
    return _hits(_command("match-text", payload={"pages": list(pages), "records": [r._asdict() for r in records]}))


def match_identity(doi, titles, records):
    """[(Record, reason)] for a paper's own DOI and the titles read from its first pages."""
    return _hits(_command("match-identity", payload={"doi": doi, "titles": list(titles),
                                                     "records": [r._asdict() for r in records]}))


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
    pdfs = [Path(p) for p in pdfs]
    if not pdfs:
        return {}
    found = _command("stored-copies", "--store", str(store), *map(str, pdfs))
    return {pdf: found[str(pdf)] for pdf in pdfs if str(pdf) in found}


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
