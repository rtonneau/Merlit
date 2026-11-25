"""List loose PDFs to ingest, with page counts and an OCR cost estimate.

Usage: python scan.py [TARGET ...] [--rate USD_PER_1000_PAGES] [--root DIR] [--json]

TARGET is a PDF path (relative to the root or absolute); default: every loose
PDF, that is every *.pdf sitting directly in papers/, not in a paper folder.
A PDF directly inside a paper folder (papers/<folder>/x.pdf) is a supplement (SI)
of that paper: it is listed in a separate table, as an SI target. Non-PDF
supplement files are never listed (they are not converted).
Also lists the paper folders that need backfill (a .lite.md but no card.md).
Mistral bills OCR per processed page; the rate is a parameter because the
price of mistral-ocr-latest changes (check https://mistral.ai/pricing/api/).
With --json, prints one JSON object instead (the Dashboard's scan):
{rate, papers: [ROW], supplements: [ROW], backfill: [folder]}, ROW =
{pdf (relative to the root, with /), folder, name, pages (null if unknown), mib, usd
(null if unknown), note}.
Standard library only; nothing is uploaded or written.
"""

import argparse
import json
import os
import re
import sys
import zlib
from pathlib import Path

PAPERS = "papers"
DEFAULT_RATE = 4.0  # USD per 1000 pages, Mistral pricing page, 2026-11
MAX_BYTES = 50 * 1024 * 1024  # Mistral OCR upload limit

STREAM = re.compile(rb"<<(.{0,400}?)>>\s*stream\r?\n", re.S)
PAGES_COUNT = re.compile(rb"/Type\s*/Pages\b[^>]*?/Count\s+(\d+)|/Count\s+(\d+)[^>]*?/Type\s*/Pages\b", re.S)
PAGE = re.compile(rb"/Type\s*/Page(?!s)\b")


def object_streams(data):
    """Decompressed bodies of compressed object streams (/ObjStm), where page objects often hide."""
    for m in STREAM.finditer(data):
        head = m.group(1)
        if b"/ObjStm" not in head or b"/FlateDecode" not in head:
            continue
        start = m.end()
        end = data.find(b"endstream", start)
        try:
            yield zlib.decompressobj().decompress(data[start:end])
        except zlib.error:
            continue


def page_count(pdf):
    """(pages, method) or (None, reason)."""
    try:
        import pypdf  # exact when available
        return len(pypdf.PdfReader(str(pdf)).pages), "pypdf"
    except ImportError:
        pass
    except Exception as e:
        return None, f"unreadable ({type(e).__name__})"
    data = pdf.read_bytes()
    if not data.startswith(b"%PDF"):
        return None, "not a PDF"
    texts = [data, *object_streams(data)]
    counts = [int(a or b) for t in texts for a, b in PAGES_COUNT.findall(t)]
    if counts:
        return max(counts), "page tree"
    pages = sum(len(PAGE.findall(t)) for t in texts)
    return (pages, "page objects") if pages else (None, "page count not found")


def win_long(p):
    """p with the \\\\?\\ prefix on Windows, so paths over 260 characters (OneDrive + long titles) still open."""
    s = str(p)
    if os.name == "nt" and not s.startswith("\\\\?\\") and len(s) >= 240:
        return Path("\\\\?\\" + s)
    return p


def is_si_target(root, pdf):
    """True for a PDF directly inside an existing paper folder: papers/<folder>/x.pdf."""
    papers = root.resolve() / PAPERS
    parent = Path(str(pdf.parent).removeprefix("\\\\?\\"))
    return parent.parent == papers and parent.is_dir()


def loose_pdfs(root, targets):
    """The PDFs to ingest: the given paths, else every *.pdf directly in papers/.

    A PDF directly inside a paper folder is a supplement, listed by si_pdfs instead."""
    return [p for p in _pdfs(root, targets) if not is_si_target(root, p)]


def si_pdfs(root, targets):
    """The supplement PDFs: the given paths inside a paper folder, else every *.pdf directly in
    a papers/<folder>/ that holds a card.md or a .lite.md (never not_to_use/ or assets/)."""
    if targets:
        return [p for p in _pdfs(root, targets) if is_si_target(root, p)]
    papers = root.resolve() / PAPERS
    if not papers.is_dir():
        return []
    out = []
    for d in sorted(x for x in papers.iterdir() if x.is_dir()):
        out.extend(sorted(p for p in map(win_long, d.iterdir())
                          if p.suffix.lower() == ".pdf" and p.is_file()))
    return out


def _pdfs(root, targets):
    found = []
    for t in targets or [PAPERS]:
        p = win_long((root / t).resolve())
        if p.is_file() and p.suffix.lower() == ".pdf":
            found.append(p)
        elif p.is_dir() and p.name == PAPERS:
            found.extend(sorted(x for x in map(win_long, p.iterdir())
                                if x.suffix.lower() == ".pdf" and x.is_file()))
        else:
            print(f"warning: not a PDF: {t}", file=sys.stderr)
    seen, out = set(), []
    for p in found:
        if p not in seen:
            seen.add(p)
            out.append(p)
    return out


def needs_backfill(root):
    """Paper folders with a .lite.md (or .md) but no card.md."""
    papers = root.resolve() / PAPERS
    if not papers.is_dir():
        return []
    return sorted(d for d in papers.iterdir()
                  if d.is_dir() and not (d / "card.md").is_file()
                  and (any(d.glob("*.lite.md")) or any(d.glob("*.md"))))


def main(argv=None):
    if hasattr(sys.stdout, "reconfigure"):
        sys.stdout.reconfigure(encoding="utf-8", errors="backslashreplace")
    ap = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    ap.add_argument("targets", nargs="*", metavar="TARGET")
    ap.add_argument("--rate", type=float, default=DEFAULT_RATE, help=f"USD per 1000 pages (default {DEFAULT_RATE})")
    ap.add_argument("--root", type=Path, default=Path(__file__).resolve().parents[3], help="knowledge-base root")
    ap.add_argument("--json", action="store_true", help="print one JSON object instead of tables")
    args = ap.parse_args(argv)

    root = args.root.resolve()
    pdfs = loose_pdfs(root, args.targets)
    sis = si_pdfs(root, args.targets)
    backfill = needs_backfill(args.root)
    if args.json:
        print(json.dumps({"rate": args.rate,
                          "papers": [row(root, p, args.rate) for p in pdfs],
                          "supplements": [row(root, p, args.rate) for p in sis],
                          "backfill": [d.name for d in backfill]}, ensure_ascii=False))
        return 0
    if backfill:
        print("Needs backfill (no card.md): " + ", ".join(d.name for d in backfill) + "\n")
    if not pdfs and not sis:
        print("No loose PDFs found.")
        return 0
    if pdfs:
        print("Loose papers\n")
        table(pdfs, args.rate)
    if sis:
        print("\nSupplements (SI target: the PDF sits in its paper's folder; converted into that folder)\n")
        table(sis, args.rate)
    return 0


def describe(pdf):
    """(pages or None, size in bytes, note) of one PDF."""
    pages, how = page_count(pdf)
    size = pdf.stat().st_size
    note = ""
    if len(str(pdf).removeprefix("\\\\?\\")) >= 260:
        note = "path over 260 chars: shorten the file name before mistral-ocr"
    if size > MAX_BYTES:
        note = "over 50 MiB: Mistral will refuse it"
    if pages is None:
        note = note or how
    return pages, size, note


def row(root, pdf, rate):
    """One PDF as a JSON row (--json)."""
    pages, size, note = describe(pdf)
    try:
        rel = pdf.resolve().relative_to(root).as_posix()
    except ValueError:
        rel = str(pdf)
    return {"pdf": rel, "folder": pdf.parent.name, "name": pdf.name, "pages": pages,
            "mib": round(size / 1048576, 1),
            "usd": None if pages is None else round(pages * rate / 1000, 3), "note": note}


def table(pdfs, rate):
    """Print the numbered table and the total for these PDFs."""
    rows, total_pages, unknown = [], 0, 0
    for i, pdf in enumerate(pdfs, 1):
        pages, size, note = describe(pdf)
        if pages is None:
            unknown += 1
            cost = "?"
        else:
            total_pages += pages
            cost = f"{pages * rate / 1000:.3f}"
        rows.append((str(i), pdf.parent.name, pdf.name, "?" if pages is None else str(pages),
                     f"{size / 1048576:.1f}", cost, note))
    head = ("#", "Folder", "PDF", "Pages", "MiB", "USD", "Note")
    print("| " + " | ".join(head) + " |")
    print("|" + "|".join("---" for _ in head) + "|")
    for r in rows:
        print("| " + " | ".join(r) + " |")
    print(f"\nTotal: {len(rows)} PDFs, {total_pages} pages, about USD {total_pages * rate / 1000:.2f} "
          f"at USD {rate:g} / 1000 pages" + (f"; {unknown} PDF(s) with unknown page count" if unknown else ""))


if __name__ == "__main__":
    sys.exit(main())
