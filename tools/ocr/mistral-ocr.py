"""Convert scientific PDFs to markdown with the Mistral OCR API.

Usage: mistral-ocr PDF [PDF ...] [-o PARENT] [--no-lite] [--pages SPEC] [--model NAME]
                   [--no-resolve] [--no-rename] [--keywords N] [--from-json [PATH]]
                   [--force] [--allow-duplicate] [--dry-run] [--no-cache] [--no-color]
       mistral-ocr --si PDF [PDF ...] [--pages SPEC] [--model NAME] [--from-json [PATH]]
                   [--force] [--dry-run] [--no-color]

Each PDF argument is a file, a wildcard pattern the script expands itself (so
"papers/*.pdf" works in PowerShell too) or a folder (the *.pdf files directly
inside it). A PDF named twice is converted once. With several PDFs, each one's
output follows an `[i/n] <name>.pdf` header, a failure is reported and the batch
goes on, and a final table lists converted, already done and failed PDFs (exit 1
when any failed; Ctrl-C stops the batch). The API key is checked once.
--from-json PATH needs a single PDF; a bare --from-json works for each.

In the LiterArthur base, PDFs are dropped loose in papers/ and each output is
papers/<stem>/ (flat; the topic is set in card.md, not by a folder).

Writes DIR for each PDF: <pdf-stem>/ next to the PDF, or PARENT/<pdf-stem>/ with
-o PARENT (created when missing):
  <stem>.lite.md         the text to read: the main text without page
                         furniture and back matter (acknowledgements, funding, ...)
  not_to_use/<stem>.pdf  the original PDF, moved out of its folder (with -o too)
  not_to_use/<stem>.md   full text: LaTeX equations, inline tables, figures
                         linked to ../assets/, numeric citations linked to the
                         reference list (--no-lite: <stem>.md at DIR's root)
  assets/img-*           figures cropped by the OCR
  assets/references.md   the full reference list, one anchor per entry
  assets/references.bib  BibTeX resolved on Crossref (skip: --no-resolve; Crossref is
                         asked through tools/base/crossref.py: Contact e-mail, Metadata
                         Plus key, backoff, pacing, 30-day cache, --no-cache to bypass it)
  assets/ocr.json        raw OCR response; --from-json rebuilds from it
                         without calling Mistral again

After a successful conversion the PDF is moved to DIR/not_to_use/ and renamed
<year>_<Author>_<keywords>.pdf, and DIR and <stem> take that name too. A file
already in not_to_use/ is never replaced: the PDF then stays where it was, with a
warning. A PDF given as DIR/not_to_use/<stem>.pdf, or by its old path, finds DIR.
Title, year and first author come from Crossref when page 1 prints the paper's
own DOI, else from the first heading, the line of names under it and the first
year on page 1. <Author> is the first author's family name (left out when not
found); <keywords> are the first N title words (--keywords, default 5) without
filler words (of, the, on, ...). Accents are folded to ASCII, only letters,
digits and '-' are kept, capped at 60 characters. When the title or year is
unknown or the new name is taken, the original name is kept with a warning.
--no-rename keeps the original name.
The chosen name is printed (`Name: <stem>`) before anything is written.

A second run on the same PDF converts nothing: when DIR already holds
assets/ocr.json it says so and exits 0 without any check or API call (--force
redoes the OCR, --from-json --force rebuilds from the saved response for free).
It only tidies a DIR made before not_to_use/: the PDF still outside DIR and, when
<stem>.lite.md exists, the root <stem>.md move into not_to_use/, and that
markdown's assets/ links become ../assets/ (--dry-run previews it).
A folder argument only lists the PDFs directly inside it, so a folder of
converted papers is re-run with a pattern: mistral-ocr "papers/*/not_to_use/*.pdf".

--si converts a paper's supplementary information (SI) into the paper's own folder.
The PDF sits inside an existing paper folder, directly (papers/<stem>/x.pdf) or in its
not_to_use/. Writes, in that folder (never renamed, the main text never touched):
  <stem>.si.lite.md      the SI text, page markers = the SI PDF's page index
  assets/ocr.si.json     raw OCR response of the SI (--from-json rebuilds from it)
  assets/<image>         SI figures, only those whose name is still free
  not_to_use/<stem>.si.pdf  the SI PDF, moved there
The text is exactly what `literarthur build lite <stem>` rebuilds from
assets/ocr.si.json (crates/core/src/lite.rs ports this converter's pipeline); run that
command afterwards when corrections.yaml has SI corrections. A folder that already holds assets/ocr.si.json is left alone unless
--force (which replaces only the SI files). No references, no Crossref, no rename.

Duplicate guard: in a papers/ folder that holds cards, a full conversion first OCRs pages 1-3
only and compares the paper's own DOI and its titles with the cards (rules of
`literarthur dedup` through tools/base/dedup.py), and their text with the converted folders that have no card yet (most runs
of 5 words shared). A match stops there: only those
pages are billed, nothing is written, the PDF stays, and the exit code is 3 (--allow-duplicate
converts it anyway). Otherwise only the remaining pages are OCR'd, from the same upload, and the
two responses are joined into one (the second one's figure numbers continue the first's), so no
page is billed twice. No guard with --pages, --from-json, --si or --allow-duplicate; when the
page count cannot be read locally (pypdfium2) it is skipped with a warning.

Nothing is billed until every check passes: the PDF is a real PDF within
Mistral's 50 MiB limit, the output folder takes a probe as deep as the deepest
output path, and Mistral accepts the API key (a free call). The paid OCR
response is saved next to the PDF, or next to DIR when the PDF is inside it
(<pdf-stem>.ocr-<timestamp>.json), as soon as it arrives; if a later step fails, the error names it and the --from-json
command that rebuilds without a new API call. It is removed once the output,
which holds the same response in assets/ocr.json, is written.

An existing DIR is refused unless --force, which moves it to
DIR.bak.<timestamp> first. --dry-run previews every action without network
access or writes. Requires: pip install --upgrade mistralai rich, and
MISTRAL_API_KEY in the environment, or the key in the OS keyring
(python -m keyring set mistral api_key); not needed with --from-json.
"""

import argparse
import base64
import binascii
import contextlib
from datetime import datetime, timezone
import errno
import glob
import html
import json
import os
from pathlib import Path
import re
import shutil
import sys
import time
import unicodedata

sys.path.insert(0, str(Path(__file__).resolve().parent))
import mdtrim  # noqa: E402
import mistralkey  # noqa: E402

sys.path.insert(0, str(Path(__file__).resolve().parents[1] / "base"))
import crossref  # noqa: E402  (tools/base/crossref.py: every Crossref request of the base)
import dedup  # noqa: E402  (tools/base/dedup.py: runs `literarthur dedup`: is this paper already in the base?)

DEFAULT_MODEL = "mistral-ocr-latest"
PAGES = re.compile(r"^\d+(-\d+)?(,\d+(-\d+)?)*$")
REF_HEADING = re.compile(
    r"^(?:#+\s*)?(?:\d+\.?\s*)?\**\s*(references(?: and notes)?|bibliography|"
    r"literature cited|works cited|cited literature)\s*\**\s*:?\s*$",
    re.I,
)
REF_ENTRY = (
    re.compile(r"^\s*(?:[-*]\s*)?\[(\d{1,4})\]\s*(.+)$"),
    re.compile(r"^\s*(?:[-*]\s*)?(\d{1,4})[.)]\s+(.+)$"),
    re.compile(r"^\s*(?:[-*]\s*)?(\d{1,4})\s+(?=[A-Z])(.+)$"),
)
LIST_ITEM = re.compile(r"^\s*[-*]\s+(.+)$")
MATH = re.compile(r"\$\$.*?\$\$|\$[^$\n]+\$|\\\(.*?\\\)|\\\[.*?\\\]", re.S)
CITATION = re.compile(r"(?<![\]!\\\w])\[(\d{1,4}(?:\s*[-–,]\s*\d{1,4})*)\](?![(\[:])")
TABLE_RULE = re.compile(r"^\s*\|?\s*:?-{3,}:?\s*(\|\s*:?-{3,}:?\s*)*\|?\s*$", re.M)
REFS_LINK = "assets/references.md"
ORIGINALS = "not_to_use"  # DIR/not_to_use/ keeps the PDF and the full markdown out of the way
DOI = re.compile(r"\b(10\.\d{4,9}/[^\s\]\[<>\"'{}]+)", re.I)
WORD = re.compile(r"[a-z0-9]{3,}")
PROBE_PAGES = 3  # pages OCR'd before the duplicate guard decides about the rest
EXIT_DUPLICATE = 3
SAME_TEXT_MIN = 50       # fewer 5-word runs say too little about two texts
SAME_TEXT_SHARE = 0.6    # of the shorter text's runs found in the other: the same paper
OCR_ID = re.compile(r"^((?:img|tbl)-)(\d+)(\.\w+)$")
STEM_MAX = 60 # the stem appears twice in a path (folder and file): stay under MAX_PATH
KEYWORDS_MAX = 5
STOPWORDS = frozenset("""
a an the of on in at to for and or with by from under into onto over via as its their is are be
using based between toward towards new novel study
de la le les des du d l et en un une sur par pour au aux dans
""".split())
PDF_MAX_BYTES = 50 * 1024 * 1024  # Mistral's upload limit for OCR documents
NAME_WORD = re.compile(r"^[A-Z][\w.'-]*$")
HEADING = re.compile(r"^\s{0,3}#{1,6}\s+(.+?)\s*#*\s*$", re.M)
NOT_TITLE = re.compile(r"^(?:\d+\.?\s*)?(abstract|introduction|keywords?|highlights|contents|"
                       r"article info(?:rmation)?|graphical abstract|research article|original article)\b", re.I)
YEAR = re.compile(r"(?<!\d)((?:19|20)\d\d)(?!\d)")
DASHES = re.compile(r"[‐-―−]")
MATH_FORMAT = re.compile(r"\\(?:mathrm|mathbf|mathit|mathsf|mathcal|text|textit|textbf|textrm|emph|"
                         r"operatorname|rm|it|bf|left|right)\b|[\\${}^~]")


# ---------------------------------------------------------------- terminal UI

class UI:
    """Action lines, warnings, a spinner and a summary table.

    Uses rich when it is installed and colour is wanted; plain lines otherwise.
    """

    def __init__(self, color=True):
        self.warnings = []
        self.console = None
        if color and sys.stdout.isatty() and not os.environ.get("NO_COLOR"):
            try:
                from rich.console import Console
                self.console = Console(highlight=False)
            except ImportError:
                pass

    def _line(self, mark, style, text, stream=None):
        if self.console and stream is None:
            from rich.markup import escape
            self.console.print(f"[{style}]{mark}[/] {escape(text)}")
        else:
            print(f"{mark} {text}", file=stream or sys.stdout)

    def ok(self, text):
        self._line("✔", "green", text)

    def plan(self, text):
        self._line("·", "cyan", text)

    def warn(self, text):
        self.warnings.append(text)
        self._line("⚠", "yellow", text)

    def error(self, text):
        if self.console:
            from rich.console import Console
            from rich.markup import escape
            Console(stderr=True, highlight=False).print(f"[bold red]✖[/] {escape(text)}")
        else:
            print(f"Error: {text}", file=sys.stderr)

    def header(self, text):
        if self.console:
            self.console.rule(text, align="left")
        else:
            print(f"\n== {text}")

    def status(self, text):
        if self.console:
            return self.console.status(text, spinner="dots")
        print(f"… {text}")
        return _NullContext()

    def summary(self, title, rows):
        if self.console:
            from rich.table import Table
            table = Table(title=title, show_header=False, title_justify="left")
            table.add_column(style="bold")
            table.add_column()
            for key, value in rows:
                table.add_row(key, str(value))
            self.console.print(table)
        else:
            print(title)
            width = max(len(key) for key, _ in rows)
            for key, value in rows:
                print(f"  {key.ljust(width)}  {value}")


class _NullContext:
    def __enter__(self):
        return self

    def __exit__(self, *exc):
        return False

    def update(self, *_args, **_kwargs):
        pass


# ---------------------------------------------------------------- OCR call

def api_error(err, what="Upload to Mistral"):
    """Message for a failed Mistral call, from the HTTP status alone (never the body)."""
    status = getattr(err, "status_code", None)
    if status == 401:
        return ("Mistral rejected the API key (HTTP 401). Store a valid key with "
                "python -m keyring set mistral api_key, or check MISTRAL_API_KEY, "
                "which wins when set.")
    if status is not None:
        return f"{what} failed (HTTP {status})."
    return f"{what} failed. Check connectivity."


# ---------------------------------------------------------------- pre-flight
# Everything that can fail is checked before the first billed call.

def check_pdf(pdf):
    """Refuse an empty, oversized or non-PDF file before it is uploaded."""
    size = pdf.stat().st_size
    if size == 0:
        raise ValueError(f"The PDF is empty: {pdf}")
    if size > PDF_MAX_BYTES:
        raise ValueError(f"The PDF is {human_size(size)}; Mistral accepts at most "
                         f"{human_size(PDF_MAX_BYTES)}. Split it or use --pages on a smaller copy.")
    with pdf.open("rb") as handle:
        if b"%PDF-" not in handle.read(1024):
            raise ValueError(f"Not a PDF (no %PDF header): {pdf}")


def check_writable(folders, name_len, ui):
    """Write and remove a probe as deep as the deepest output path in each folder.

    The probe has the shape of the staging folder (`.<name>.partial-<stamp>/assets/<file>`)
    with names of the longest length the run can produce, so a path-length, permission or
    sync-client problem shows up now rather than after the OCR is paid for.
    """
    for folder in folders:
        if not folder.is_dir():
            raise ValueError(f"Output parent folder does not exist: {folder}")
        probe = long_path(folder) / f".mistral-ocr-probe-{stamp()}".ljust(name_len + 32, "x")
        target = probe / "assets" / ("x" * name_len + ".lite.md")
        try:
            target.parent.mkdir(parents=True)
            target.write_bytes(b"probe")
        except OSError as error:
            raise ValueError(f"Cannot write the output in {folder} ({error.strerror or error}). "
                             "Use -o with a shorter or writable folder.") from None
        finally:
            shutil.rmtree(probe, ignore_errors=True)  # only the probe created just above
    ui.ok("Output folder is writable")


def connect(ui):
    """A Mistral client whose API key the server accepts (a free models.list call)."""
    key = mistralkey.get_key()
    try:
        from mistralai.client import Mistral
    except ImportError:
        raise ValueError("Install the SDK: python -m pip install --upgrade mistralai") from None
    client = Mistral(api_key=key)
    with ui.status("Checking the Mistral API key…"):
        try:
            client.models.list()
        except Exception as err:
            raise ValueError(api_error(err, "Checking the Mistral API key")) from None
    ui.ok("Mistral API key accepted")
    return client


def save_response(pdf, raw, folder):
    """Save the paid OCR response in folder at once, so a later failure loses nothing."""
    cache = folder / f"{pdf.stem}.ocr-{stamp()}.json"
    with long_path(cache).open("w", encoding="utf-8", newline="\n") as handle:
        handle.write(raw)
    return cache


# ---------------------------------------------------------------- OCR call

def run_ocr(client, pdf, model, pages, ui, guard=None):
    """Upload PDF, run OCR, delete the upload; return the response as a dict.

    guard = (total page count, check): OCR the first PROBE_PAGES, call check(response), which
    raises Duplicate to stop, then OCR the remaining pages and join the two responses."""
    with ui.status(f"Uploading {pdf.name} to Mistral…"):
        try:
            with pdf.open("rb") as content:
                uploaded = client.files.upload(
                    file={"file_name": pdf.name, "content": content}, purpose="ocr")
        except Exception as err:
            # SDK error bodies may contain credentials or document details: use the status only.
            raise ValueError(api_error(err)) from None
    ui.ok(f"Uploaded {pdf.name} ({human_size(pdf.stat().st_size)})")
    try:
        if guard is None:
            return request_ocr(client, uploaded.id, model, pages, ui)
        total, check = guard
        first = list(range(min(PROBE_PAGES, total)))
        data = request_ocr(client, uploaded.id, model, first, ui)
        check(data)
        if total > len(first):
            data = merge_responses(data, request_ocr(client, uploaded.id, model,
                                                     list(range(len(first), total)), ui))
        return data
    finally:
        try:
            client.files.delete(file_id=uploaded.id)
        except Exception:
            ui.warn(f"Could not delete the uploaded file {uploaded.id} from Mistral; remove it in Mistral Studio.")


def request_ocr(client, file_id, model, pages, ui):
    """One OCR request on an uploaded file: all its pages, or `pages` (list or spec)."""
    with ui.status(f"Running OCR ({model})… this can take a minute"):
        request = dict(
            model=model,
            document={"type": "file", "file_id": file_id},
            include_image_base64=True,
            extract_header=True,
            extract_footer=True,
        )
        if pages:
            request["pages"] = pages
        try:
            result = client.ocr.process(**request)
        except Exception:
            raise ValueError("Mistral OCR failed. Check the model name, page range and PDF.") from None
    try:
        data = json.loads(result.model_dump_json(by_alias=True))
    except (AttributeError, TypeError, ValueError):
        raise ValueError("Mistral returned an unreadable OCR response.") from None
    ui.ok(f"OCR done: {len(data.get('pages') or [])} page(s)")
    return data


def page_ids(page):
    return [str(item.get("id") or "") for kind in ("images", "tables") for item in page.get(kind) or []]


def replace_ids(value, pattern, names):
    """value with every old id replaced, in all its strings, in one pass."""
    if isinstance(value, str):
        return pattern.sub(lambda m: names[m.group(0)], value)
    if isinstance(value, list):
        return [replace_ids(v, pattern, names) for v in value]
    if isinstance(value, dict):  # an image's base64 payload holds no id
        return {k: v if k == "image_base64" else replace_ids(v, pattern, names) for k, v in value.items()}
    return value


def merge_responses(first, rest):
    """One response from two requests on the same PDF.

    Mistral numbers figures and tables from 0 in each response, so the second's numbers are
    moved after the first's, as in a single response."""
    following = {}
    for page in first.get("pages") or []:
        for match in filter(None, map(OCR_ID.match, page_ids(page))):
            prefix = match.group(1)
            following[prefix] = max(following.get(prefix, 0), int(match.group(2)) + 1)
    pages = []
    for page in rest.get("pages") or []:
        names = {}
        for match in filter(None, map(OCR_ID.match, page_ids(page))):
            prefix, number, suffix = match.groups()
            names[match.group(0)] = f"{prefix}{int(number) + following.get(prefix, 0)}{suffix}"
        if names:
            pattern = re.compile(r"(?<![\w-])(?:" + "|".join(map(re.escape, names)) + r")(?!\w)")
            page = replace_ids(page, pattern, names)
        pages.append(page)
    merged = {**first, "pages": (first.get("pages") or []) + pages}
    usage, more = first.get("usage_info") or {}, rest.get("usage_info") or {}
    if usage:
        merged["usage_info"] = {**usage, "pages_processed": (usage.get("pages_processed") or 0)
                                + (more.get("pages_processed") or 0)}
    return merged


# ---------------------------------------------------------------- conversion

class Conversion:
    def __init__(self):
        self.markdown = ""
        self.images = {}          # asset name -> bytes
        self.references = []      # (number, text)
        self.numbered = False
        self.citations = 0
        self.tables = 0
        self.pages = 0
        self.dois = {}            # reference number -> DOI
        self.resolved = None      # (resolved, total) after Crossref, None if skipped


def decode_image(data):
    if not isinstance(data, str) or not data:
        return None
    if data.startswith("data:"):
        data = data.split(",", 1)[-1]
    try:
        return base64.b64decode(data, validate=True)
    except (binascii.Error, ValueError):
        return None


def assemble_pages(doc, conv, ui):
    """Join page markdown, extract images to assets/, inline linked tables."""
    pages = doc.get("pages")
    if not isinstance(pages, list) or not pages:
        raise ValueError("OCR response has no pages; nothing was written.")
    seen = set()
    parts = []
    for position, page in enumerate(pages):
        text = page.get("markdown") or ""
        index = page.get("index", position)  # 0-based page index in the PDF
        for image in page.get("images") or []:
            image_id = str(image.get("id") or "")
            if not image_id:
                continue
            name = Path(image_id).name
            if name in seen:
                name = f"p{index}-{name}"
            seen.add(name)
            blob = decode_image(image.get("image_base64"))
            if blob is None:
                ui.warn(f"Page {index}: image {image_id} has no usable data; its link is left as is.")
                continue
            conv.images[name] = blob
            text = re.sub(r"\]\(\s*" + re.escape(image_id) + r"\s*\)", f"](assets/{name})", text)
        for table in page.get("tables") or []:
            table_id, content = table.get("id"), table.get("content")
            if table_id and isinstance(content, str):
                text = re.sub(r"\[[^\]]*\]\(\s*" + re.escape(table_id) + r"\s*\)",
                              lambda _m: content.strip(), text)
        # Each page opens with its marker (1-based PDF page index), see mdtrim.py.
        text = text.strip()
        parts.append(mdtrim.page_marker(index + 1) + ("\n\n" + text if text else ""))
    conv.pages = len(pages)
    return "\n\n".join(parts)


def parse_references(lines):
    """Split reference lines into entries; return (entries, numbered)."""
    entries = []
    for pattern in REF_ENTRY:
        found = []
        for line in lines:
            match = pattern.match(line)
            if match:
                found.append([int(match.group(1)), match.group(2).strip()])
            elif found and line.strip() and not line.lstrip().startswith("#"):
                found[-1][1] += " " + line.strip()
        if len(found) >= max(1, len([ln for ln in lines if ln.strip()]) // 3):
            if len(found) > len(entries):
                entries = found
    if entries:
        return [(n, t) for n, t in entries], True
    # Unnumbered list: list items, else blank-line separated paragraphs.
    items, current = [], []
    for line in lines + [""]:
        bullet = LIST_ITEM.match(line)
        if bullet or not line.strip():
            if current:
                items.append(" ".join(current))
            current = [bullet.group(1).strip()] if bullet else []
        else:
            current.append(line.strip())
    return [(i + 1, t) for i, t in enumerate(items) if t], False


def split_references(markdown, doc, conv):
    """Move the reference section out of the main text into conv.references."""
    lines = markdown.split("\n")
    heads = [i for i, ln in enumerate(lines) if REF_HEADING.match(ln.strip())]
    if heads:
        start = heads[-1]
        end = next((i for i in range(start + 1, len(lines)) if lines[i].lstrip().startswith("#")),
                   len(lines))
        body = [ln for ln in lines[start + 1:end] if not mdtrim.is_marker(ln)]
        entries, numbered = parse_references(body)
        if entries:
            conv.references, conv.numbered = entries, numbered
            hashes = re.match(r"\s*(#+)", lines[start])
            level = hashes.group(1) if hashes else "##"
            pointer = [f"{level} References", "",
                       f"{len(entries)} entries, see [{REFS_LINK}]({REFS_LINK}).", ""]
            runs_into = [ln.strip() for ln in lines[start + 1:end] if mdtrim.is_marker(ln)][-1:]
            if runs_into and end < len(lines):  # the text after the references continues on that page
                pointer += runs_into + [""]
            return "\n".join(lines[:start] + pointer + lines[end:])
    # Fallback: the OCR's own reference blocks, when no heading was found.
    blocks = [b.get("content", "") for p in doc.get("pages") or []
              for b in (p.get("blocks") or []) if isinstance(b, dict) and b.get("type") == "references"]
    text = "\n".join(b for b in blocks if b)
    if text.strip():
        entries, numbered = parse_references(text.split("\n"))
        if entries:
            conv.references, conv.numbered = entries, numbered
            for block in blocks:
                if block.strip() and block in markdown:
                    markdown = markdown.replace(block, "")
            markdown = markdown.rstrip() + (
                f"\n\n## References\n\n{len(entries)} entries, see [{REFS_LINK}]({REFS_LINK}).\n")
    return markdown


def expand_numbers(spec):
    """'3-5, 9' -> [3, 4, 5, 9]; None for a malformed or huge range."""
    numbers = []
    for part in spec.split(","):
        bounds = [int(x) for x in re.split(r"\s*[-–]\s*", part.strip())]
        if len(bounds) == 1:
            numbers.append(bounds[0])
        elif len(bounds) == 2 and bounds[0] < bounds[1] <= bounds[0] + 200:
            numbers.extend(range(bounds[0], bounds[1] + 1))
        else:
            return None
    return numbers


def link_citations(markdown, conv):
    """Link numeric citations [12], [3-5], [1, 4] outside math to references.md."""
    if not conv.numbered or not conv.references:
        return markdown
    known = {n for n, _ in conv.references}

    def link(match):
        numbers = expand_numbers(match.group(1))
        if not numbers or not set(numbers) <= known:
            return match.group(0)
        conv.citations += 1
        inner = re.sub(r"\d+", lambda m: f"[{m.group(0)}]({REFS_LINK}#ref-{m.group(0)})", match.group(1))
        return f"[{inner}]"

    out, last = [], 0
    for math in MATH.finditer(markdown):
        out.append(CITATION.sub(link, markdown[last:math.start()]))
        out.append(math.group(0))
        last = math.end()
    out.append(CITATION.sub(link, markdown[last:]))
    return "".join(out)


def references_markdown(conv, source):
    lines = ["# References", "", f"Source: {source} ({len(conv.references)} entries)", ""]
    for number, text in conv.references:
        label = f"[{number}]" if conv.numbered else f"{number}."
        doi = conv.dois.get(number)
        link = f" [doi:{doi}](https://doi.org/{doi})" if doi and doi.lower() not in text.lower() else ""
        lines += [f'<a id="ref-{number}"></a>**{label}** {text}{link}', ""]
    return "\n".join(lines).rstrip() + "\n"


def convert(doc, ui):
    conv = Conversion()
    markdown = assemble_pages(doc, conv, ui)
    markdown = split_references(markdown, doc, conv)
    markdown = link_citations(markdown, conv)
    conv.tables = len(TABLE_RULE.findall(markdown))
    conv.markdown = re.sub(r"\n{3,}", "\n\n", markdown).strip() + "\n"
    if not conv.references:
        ui.warn("No reference list found; assets/references.md is not written.")
    return conv


# ---------------------------------------------------------------- bibliography

_CROSSREF = {"client": None, "cache": True, "warn": None}  # main() sets cache and warn; tests set client


def crossref_client():
    """The shared Crossref client (tools/base/crossref.py: pool, backoff, pacing, cache), built on first use."""
    if _CROSSREF["client"] is None:
        _CROSSREF["client"] = crossref.Client(cache=_CROSSREF["cache"], warn=_CROSSREF["warn"])
    return _CROSSREF["client"]


def find_doi(text):
    match = DOI.search(text)
    return match.group(1).rstrip(".,;:)") if match else None


def title_matches(title, text):
    """True when nearly every word of the Crossref title appears in the reference."""
    words = WORD.findall(title.lower())
    if len(words) < 2:
        return False
    found = set(WORD.findall(text.lower()))
    return sum(w in found for w in words) / len(words) >= 0.8


def evidence(item, text):
    """How many of year, volume, first page and first author the reference text confirms."""
    lowered = text.lower()
    words = set(re.findall(r"\w+", lowered))
    year = ((item.get("issued") or {}).get("date-parts") or [[None]])[0][0]
    page = str(item.get("page") or "").split("-")[0]
    author = ((item.get("author") or [{}])[0].get("family") or "").lower()
    checks = [str(year) in words if year else False,
              str(item.get("volume") or "") in words if item.get("volume") else False,
              page in words if page else False,
              bool(author) and author in lowered]
    return sum(checks)


def search_doi(text):
    """Best Crossref match whose title matches and at least two other fields agree."""
    items = crossref_client().search(text[:500], rows=5, select="DOI,title,issued,volume,page,author")
    best, best_score = None, 1
    for item in items:
        titles = item.get("title") or []
        if not titles or not title_matches(titles[0], text):
            continue
        score = evidence(item, text)
        if score > best_score:
            best, best_score = item["DOI"], score
    return best


def bibtex_for(doi):
    """Crossref's BibTeX of a DOI; None when Crossref does not know it."""
    try:
        return crossref_client().bibtex(doi)
    except crossref.NotFound:
        return None


def lookup(text):
    """(bibtex, doi) for one reference: its own DOI first, then a bibliographic search."""
    doi = find_doi(text)
    entry = bibtex_for(doi) if doi else None
    if not entry:
        doi = search_doi(text)
        entry = bibtex_for(doi) if doi else None
    return entry, doi


def rekey(entry, used):
    """Make the entry's citation key unique (Crossref keys can repeat)."""
    match = re.match(r"\s*@(\w+)\s*\{\s*([^,\s]+)\s*,", entry)
    if not match:
        return None
    key, suffix = match.group(2), ""
    while f"{key}{suffix}" in used:
        suffix = chr(ord(suffix or "a") + 1) if suffix else "a"
    used.add(f"{key}{suffix}")
    return entry[:match.start(2)] + f"{key}{suffix}" + entry[match.end(2):]


def raw_entry(number, text):
    note = re.sub(r"[{}]", "", text).replace("\\", "")
    return f"@misc{{ref{number},\n  note = {{{note}}}\n}}"


def resolve_bibliography(conv, ui, enabled, pause=0.1):
    """Resolve each reference on Crossref; return BibTeX text, or None when skipped."""
    if not enabled or not conv.references:
        return None
    entries, used, missing = [], set(), []
    online = True
    total = len(conv.references)
    with ui.status(f"Resolving {total} references on Crossref…") as status:
        for done, (number, text) in enumerate(conv.references, 1):
            status.update(f"Resolving references on Crossref ({done}/{total})…")
            entry = None
            if online:
                try:
                    entry, doi = lookup(text)
                    entry = rekey(entry, used) if entry else None
                    if entry:
                        conv.dois[number] = doi
                except crossref.CrossrefError as error:  # the client already retried 429 and 503
                    if error.status is None or error.status == 200:
                        online = False
                        ui.warn("Crossref is unreachable or returned bad data; remaining references stay unresolved.")
                    elif error.status == 429 or error.status >= 500:
                        online = False
                        ui.warn(f"Crossref answered HTTP {error.status}; remaining references stay unresolved.")
                    # any other status (a 4xx for this one reference): it stays unresolved
                except (OSError, ValueError, KeyError, IndexError, TypeError):
                    online = False
                    ui.warn("Crossref is unreachable or returned bad data; remaining references stay unresolved.")
                time.sleep(pause)
            if entry:
                entries.append(f"% [{number}] {text}\n{entry}")
            else:
                missing.append(number)
                entries.append(f"% [{number}] UNRESOLVED\n{raw_entry(number, text)}")
    conv.resolved = (total - len(missing), total)
    if missing:
        shown = ", ".join(map(str, missing[:15])) + (" …" if len(missing) > 15 else "")
        ui.warn(f"{len(missing)} of {total} references not resolved on Crossref (kept as @misc): {shown}")
    ui.ok(f"Resolved {total - len(missing)}/{total} references on Crossref")
    return "\n\n".join(entries) + "\n"


# ---------------------------------------------------------------- paper name

def ascii_words(text):
    """Words of a title or name: markup and math removed, accents folded, only ASCII letters, digits, '-'."""
    text = unicodedata.normalize("NFKC", html.unescape(text))
    text = re.sub(r"<[^>]+>", "", text)                   # Crossref markup: <i>, <sub>, ...
    text = re.sub(r"\]\([^)]*\)", "]", text)               # markdown link targets
    text = re.sub(r"\$([^$]*)\$", lambda m: MATH_FORMAT.sub("", m.group(1)).replace("_", ""), text)
    text = MATH_FORMAT.sub("", text)                       # \mathrm, \textit, ...
    text = DASHES.sub("-", text)
    text = re.sub(r"['’`_/]", " ", text)                   # l'eau -> l eau, snake_case -> snake case
    text = unicodedata.normalize("NFKD", text).encode("ascii", "ignore").decode()
    text = re.sub(r"[^A-Za-z0-9\s-]", "", text)
    return [w.strip("-") for w in text.split() if w.strip("-")]


def paper_stem(title, year, author=None, keywords=KEYWORDS_MAX):
    """`<year>_<Author>_<keywords>` file stem: at most `keywords` title words, filler words dropped."""
    words = ascii_words(title)
    kept = [w for w in words if w.lower() not in STOPWORDS] or words
    surname = "".join(w[:1].upper() + w[1:] for w in ascii_words(author or ""))
    stem = "_".join([str(year)] + ([surname] if surname else []) + kept[:keywords])
    if len(stem) > STEM_MAX:
        boundary = stem[:STEM_MAX + 1].rfind("_")
        stem = stem[:boundary] if boundary > len(str(year)) else stem[:STEM_MAX]
    return stem.strip("_-")


def first_page_text(doc):
    """Header, footer and markdown of the first page, the markdown cut before any reference list."""
    first = (doc.get("pages") or [{}])[0] or {}
    lines = []
    for line in (first.get("markdown") or "").splitlines():
        if REF_HEADING.match(line.strip()):
            break
        lines.append(line)
    return "\n".join(str(first.get(part) or "") for part in ("header", "footer")) + "\n" + "\n".join(lines)


def crossref_identity(doi, text):
    """(title, year, first author's family name or None) of a DOI on Crossref when its title
    matches the page text, else None."""
    item = crossref_client().work(doi)
    title = re.sub(r"<[^>]+>", "", ((item.get("title") or [""])[0]))
    year = ((item.get("issued") or {}).get("date-parts") or [[None]])[0][0]
    authors = [a for a in item.get("author") or [] if isinstance(a, dict) and a.get("family")]
    first = next((a for a in authors if a.get("sequence") == "first"), authors[0] if authors else None)
    if title and year and title_matches(title, text):
        return title, int(year), first["family"] if first else None
    return None


def ocr_author(after_title):
    """First author's surname from the first line under the title, if that line looks like names."""
    line = next((l.strip() for l in after_title.splitlines() if l.strip()), "")
    if not line or line.startswith("#") or len(line) > 400:
        return None
    line = re.sub(r"\$[^$]*\$|<sup>.*?</sup>|\^\{[^}]*\}|\[[^\]]*\]\([^)]*\)", " ", line)
    line = re.sub(r"[*†‡§¶#\d]", " ", line)
    first = re.split(r",|;|&|\band\b", line)[0].split()
    if not 2 <= len(first) <= 5 or not all(NAME_WORD.match(w) for w in first):
        return None
    surname = first[-1].strip(".")
    return surname if len(surname) >= 2 and not first[-1].endswith(".") else None


def ocr_identity(text):
    """(title, year, first author or None) from the first page: its first content heading,
    the line of names under it, and the first plausible year."""
    title = author = None
    for match in HEADING.finditer(text):
        candidate = match.group(1).strip(" *_#")
        if candidate and not NOT_TITLE.match(candidate) and len(WORD.findall(candidate.lower())) >= 2:
            title, author = candidate, ocr_author(text[match.end():])
            break
    latest = datetime.now(timezone.utc).year + 1
    plain = re.sub(r"https?://\S+", "", DOI.sub("", text))  # years inside DOIs and URLs are not dates
    years = [int(y) for y in YEAR.findall(plain) if 1900 <= int(y) <= latest]
    return (title, years[0], author) if title and years else None


def paper_identity(doc, online=True):
    """(title, year, first author or None): the paper's own DOI on Crossref first, the OCR text
    otherwise; None if the title or year is unknown."""
    text = first_page_text(doc)
    doi = find_doi(text)
    if doi and online:
        try:
            found = crossref_identity(doi, text)
            if found:
                if not found[2]:
                    local = ocr_identity(text)
                    found = found[:2] + (local[2] if local else None,)
                return found
        except (crossref.CrossrefError, OSError, ValueError, KeyError, IndexError, TypeError):
            pass
    return ocr_identity(text)


# ---------------------------------------------------------------- duplicate guard

class Duplicate(Exception):
    """The first pages match a paper already in the base: [(dedup.Record, reason)] and pages billed."""

    def __init__(self, hits, billed):
        super().__init__("; ".join(dedup.describe(*hit) for hit in hits))
        self.billed = billed


def probe_identity(doc):
    """(the paper's own DOI or None, candidate titles) from the OCR of its first pages: the DOI on
    page 1, and every heading before a reference list (a cover page can come before the title)."""
    titles = []
    for page in doc.get("pages") or []:
        lines = (page.get("markdown") or "").splitlines()
        for number, line in enumerate(lines):
            if REF_HEADING.match(line.strip()):
                break
            heading = HEADING.match(line)
            if heading:
                text = heading.group(1)
                for more in lines[number + 1:number + 4]:  # a long title wrapped inside **bold**
                    if text.count("**") % 2 == 0 or not more.strip():
                        break
                    text = f"{text.rstrip()} {more.strip()}"
                titles.append(text.strip(" *_#"))
    identity = ocr_identity(first_page_text(doc))
    if identity:
        titles.append(identity[0])
    return find_doi(first_page_text(doc)), titles


def known_papers(papers, exclude):
    """The Records of the cards; `exclude` is the output folder."""
    return [r for r in dedup.base_records(papers) if exclude is None or r.folder != exclude.name]


def shingles(doc):
    """The runs of 5 words in the text of a response's first pages."""
    text = " ".join(p.get("markdown") or "" for p in (doc.get("pages") or [])[:PROBE_PAGES])
    words = WORD.findall(text.lower())
    return {tuple(words[i:i + 5]) for i in range(len(words) - 4)}


def same_text_as(papers, exclude, doc):
    """[(Record, reason)] for the converted folders with no card yet (from earlier in this batch)
    whose first pages hold the same text. Their headings are not compared: journal cover pages
    share ads and boilerplate headings between different papers."""
    mine, found = shingles(doc), []
    for ocr in sorted(Path(papers).glob("*/assets/ocr.json")):
        folder = ocr.parent.parent
        if (folder / "card.md").is_file() or (exclude is not None and folder.name == exclude.name):
            continue
        try:
            theirs = shingles(json.loads(ocr.read_text(encoding="utf-8")))
        except (OSError, ValueError, AttributeError, TypeError):
            continue
        smaller = min(len(mine), len(theirs))
        if smaller >= SAME_TEXT_MIN and len(mine & theirs) / smaller >= SAME_TEXT_SHARE:
            found.append((dedup.Record(None, folder.name, "", None), "same text on its first pages"))
    return found


def guarded(out, args):
    """True for a full conversion into a papers/ folder that holds cards."""
    return not args.allow_duplicate and not args.pages and any(out.parent.glob("*/card.md"))


def duplicate_guard(pdf, out, args, ui):
    """(page count, check) for run_ocr when this conversion is guarded, else None."""
    if not guarded(out, args):
        return None
    try:
        total = dedup.pdf_page_count(pdf)
    except dedup.NoText as reason:
        ui.warn(f"Duplicate check before the full OCR skipped: {reason}.")
        return None

    def check(doc):
        records = known_papers(out.parent, out)
        doi, titles = probe_identity(doc)
        found = dedup.match_identity(doi, titles, records)
        if not found and doi:  # the title as Crossref has it, when the OCR's headings miss it
            identity = paper_identity(doc)
            if identity:
                found = dedup.match_identity(doi, [identity[0]], records)
        found += same_text_as(out.parent, out, doc)
        if found:
            unique = list({(r.key, r.folder): (r, why) for r, why in found}.values())
            raise Duplicate(unique, len(doc.get("pages") or []))
        ui.ok("No duplicate in the base from the first pages")

    return total, check


# ---------------------------------------------------------------- output

def human_size(n):
    for unit in ("B", "KiB", "MiB"):
        if n < 1024 or unit == "MiB":
            return f"{n} {unit}" if unit == "B" else f"{n:.1f} {unit}"
        n /= 1024


def stamp():
    return datetime.now(timezone.utc).strftime("%Y%m%dT%H%M%S%fZ")


def backup_path(path):
    candidate = path.with_name(f"{path.name}.bak.{stamp()}")
    counter = 1
    while candidate.exists():
        candidate = path.with_name(f"{path.name}.bak.{stamp()}.{counter}")
        counter += 1
    return candidate


def planned_files(stem, conv, raw, lite, bib):
    """Relative path -> text or bytes, in write order."""
    files = {}
    if lite:  # the lite text is the one to use; the full one goes to not_to_use/
        files[f"{stem}.lite.md"] = mdtrim.trim(conv.markdown)[0]
        files[f"{ORIGINALS}/{stem}.md"] = from_originals(conv.markdown)
    else:
        files[f"{stem}.md"] = conv.markdown
    for name, blob in conv.images.items():
        files[f"assets/{name}"] = blob
    if conv.references:
        files["assets/references.md"] = None  # filled by caller
    if bib:
        files["assets/references.bib"] = bib
    files["assets/ocr.json"] = raw
    return files


def from_originals(markdown):
    """The markdown with its assets/ links made relative to DIR/not_to_use/."""
    return mdtrim.strip_markers(markdown).replace("](assets/", "](../assets/")


def markdown_paths(stem, lite):
    """Where the markdown goes, relative to DIR."""
    return [f"{stem}.lite.md", f"{ORIGINALS}/{stem}.md"] if lite else [f"{stem}.md"]


def long_path(path, windows=os.name == "nt"):
    """On Windows, the extended-length form of path, so writes are not cut at 260 characters."""
    if not windows:
        return path
    text = os.path.abspath(path)
    if text.startswith("\\\\?\\"):
        return Path(text)
    if text.startswith("\\\\"):  # UNC share: \\server\share -> \\?\UNC\server\share
        return Path("\\\\?\\UNC\\" + text[2:])
    return Path("\\\\?\\" + text)


def write_tree(out, files, force, ui):
    """Write files into a staging dir, back up an existing out, then swap. Returns the backup or None."""
    shown, out, backup = out, long_path(out), None
    staging = out.with_name(f".{out.name}.partial-{stamp()}")
    try:
        for rel, content in files.items():
            target = staging / rel
            target.parent.mkdir(parents=True, exist_ok=True)
            if isinstance(content, bytes):
                target.write_bytes(content)
            else:
                with target.open("w", encoding="utf-8", newline="\n") as handle:
                    handle.write(content)
        if out.exists():
            if not force:
                raise ValueError(f"Output exists: {out}. Pass --force to back it up and rewrite.")
            backup = backup_path(out)
            rename(out, backup)
            ui.ok(f"Backed up: {shown} -> {backup.name}")
        rename(staging, out)
    except BaseException:
        # Only the staging dir created by this run is removed; user files are never touched.
        shutil.rmtree(staging, ignore_errors=True)
        raise
    for rel in files:
        ui.ok(f"Wrote: {shown / rel}")
    return backup


def rename(src, dst, tries=10, wait=1.0):
    """Path.rename, retried on Windows while a sync client or antivirus holds a file inside src."""
    for attempt in range(tries):
        try:
            return src.rename(dst)
        except PermissionError:
            if os.name != "nt" or attempt == tries - 1:
                raise
            time.sleep(wait)


def move(src, dst):
    """Move a file to dst, also to another drive; never onto an existing file."""
    if dst.exists():
        raise FileExistsError(f"{dst} already exists")
    try:
        rename(src, dst)
    except OSError as error:
        if error.errno != errno.EXDEV:
            raise
        shutil.move(str(src), str(dst))  # another drive: copy, then remove the source


def tidy(pdf, out, ui, dry_run):
    """Bring a conversion made before not_to_use/ to that layout, without any API call.

    Moves a PDF still outside DIR into DIR/not_to_use/, and the full markdown there too
    when DIR has the lite one, then makes its assets/ links relative to not_to_use/.
    A file already in not_to_use/ is never replaced. Returns False when already tidy.
    """
    kept = out / ORIGINALS
    full = kept / f"{out.name}.md"
    moves = [(pdf, kept / pdf.name)] if pdf.is_file() and pdf.parent != kept else []
    if (out / full.name).is_file() and (out / f"{out.name}.lite.md").is_file():
        moves.append((out / full.name, full))
    # The full markdown as it will be once moved: read it where it is now.
    text_at = next((src for src, dst in moves if dst == full and not dst.exists()), full)
    text = text_at.read_text(encoding="utf-8") if text_at.is_file() else None
    relink = text is not None and from_originals(text) != text
    if not moves and not relink:
        return False
    (ui.plan if dry_run else ui.ok)(
        f"Already converted: {out}. {'Would tidy' if dry_run else 'Tidying'} it to the {ORIGINALS}/ "
        "layout (no API call).")
    for src, dst in moves:
        if dst.exists():
            ui.warn(f"{dst} already exists; {src} is left where it is.")
        elif dry_run:
            ui.plan(f"Would move: {src} -> {dst}")
        else:
            try:
                kept.mkdir(exist_ok=True)
                move(src, dst)
                ui.ok(f"Moved: {src} -> {dst}")
            except OSError as exc:
                ui.warn(f"Could not move {src} ({exc}); it stays where it is.")
    if relink and dry_run:
        ui.plan(f"Would fix links: {full} (assets/ -> ../assets/)")
    elif relink and full.is_file():
        partial = long_path(full.with_name(f".{full.name}.partial-{stamp()}"))
        with partial.open("w", encoding="utf-8", newline="") as handle:
            handle.write(from_originals(full.read_text(encoding="utf-8")))
        os.replace(partial, long_path(full))
        ui.ok(f"Fixed links: {full} (assets/ -> ../assets/)")
    return True


def same_file(a, b):
    try:
        return os.path.samefile(a, b)
    except OSError:
        return False


def choose_name(pdf, out, args, doc, ui):
    """(stem, output folder, new PDF path or None) from the paper's year and title.

    The original names are kept when renaming is off, the PDF is missing, the
    title or year is unknown, or the new output folder is taken.
    """
    keep = (pdf.stem, out, None)
    if args.no_rename or not pdf.is_file():
        return keep
    identity = paper_identity(doc, online=not args.dry_run)
    if not identity:
        ui.warn(f"Title or year not found on the first page; kept the name {pdf.name}.")
        return keep
    stem = paper_stem(*identity, keywords=args.keywords)
    if not stem or stem == pdf.stem:
        return keep
    new_out = out.with_name(stem)  # the output folder always follows the paper's name
    new_pdf = new_out / ORIGINALS / f"{stem}.pdf"
    if new_out != out and new_out.exists() and not same_file(new_out, out) and (
            not args.force or not new_out.is_dir()):
        ui.warn(f"{new_out} already exists; kept the name {pdf.name}"
                + (" (pass --force to replace it)." if new_out.is_dir() else "."))
        return keep
    return stem, new_out, new_pdf


# ---------------------------------------------------------------- CLI

def help_text():
    """The module docstring without its Usage block, which argparse prints itself."""
    parts = __doc__.strip().split("\n\n")
    return "\n\n".join(part for part in parts if not part.startswith("Usage:"))


def parse_args(argv):
    parser = argparse.ArgumentParser(
        prog="mistral-ocr",
        description=help_text(),
        formatter_class=argparse.RawDescriptionHelpFormatter,
        epilog='Examples: mistral-ocr paper.pdf --dry-run | mistral-ocr a.pdf b.pdf | '
               'mistral-ocr "papers/*.pdf" -o notes | mistral-ocr "papers/*/not_to_use/*.pdf" --dry-run',
    )
    parser.add_argument("inputs", nargs="+", metavar="PDF",
                        help='PDF file, wildcard pattern (e.g. "papers/*.pdf", expanded by the script) '
                             "or folder (its *.pdf files, not subfolders)")
    parser.add_argument("-o", "--output", type=Path, metavar="DIR",
                        help="parent folder of the outputs: each PDF goes to DIR/<name>/ "
                             "(default: <name>/ next to the PDF)")
    parser.add_argument("--no-lite", dest="lite", action="store_false",
                        help="do not write <stem>.lite.md (the main text without page furniture "
                             "and back matter); the full <stem>.md then stays at DIR's root "
                             "instead of DIR/not_to_use/")
    parser.add_argument("--lite", dest="lite", action="store_true",
                        help="write <stem>.lite.md (the default; kept for old commands)")
    parser.add_argument("--pages", metavar="SPEC",
                        help="0-based pages to OCR, e.g. 0-5 or 0,2-4 (default: all)")
    parser.add_argument("--model", default=DEFAULT_MODEL, help=f"OCR model (default: {DEFAULT_MODEL})")
    parser.add_argument("--no-resolve", action="store_true",
                        help="do not look references up on Crossref (no references.bib)")
    parser.add_argument("--no-cache", action="store_true",
                        help="ask Crossref again instead of reusing its answers cached in .scratch/cache/crossref/")
    parser.add_argument("--from-json", nargs="?", const="", type=str, metavar="PATH",
                        help="rebuild from a saved OCR response instead of calling Mistral "
                             "(default PATH: DIR/assets/ocr.json; an explicit PATH needs a single PDF)")
    parser.add_argument("--force", action="store_true",
                        help="replace an existing output folder (it is moved to DIR.bak.<timestamp>)")
    parser.add_argument("--allow-duplicate", action="store_true",
                        help="convert even when the paper looks already in the base (no first-pages check)")
    parser.add_argument("--no-rename", action="store_true",
                        help="keep the PDF name (default: rename it, the output folder and the markdown "
                             "to <year>_<Author>_<keywords>)")
    parser.add_argument("--keywords", type=int, default=KEYWORDS_MAX, metavar="N",
                        help=f"title keywords in the new name, 1-12 (default: {KEYWORDS_MAX})")
    parser.add_argument("--dry-run", action="store_true",
                        help="show what would happen; no network, no writes")
    parser.add_argument("--si", action="store_true",
                        help="the PDF is the supplementary information of the paper whose folder holds "
                             "it: write <stem>.si.lite.md and assets/ocr.si.json there (see above)")
    parser.add_argument("--no-color", action="store_true", help="plain output, no colours or spinner")
    parser.set_defaults(lite=True)
    return parser.parse_intermixed_args(argv)


def expand_inputs(inputs):
    """(PDF paths, [(argument, reason)]) from files, wildcard patterns and folders.

    A folder gives the *.pdf files directly inside it, a pattern the .pdf files it
    matches (both sorted); anything else is taken as a file and checked later. A PDF
    named twice is kept once. An argument that matches no PDF is a failure of its own.
    """
    pdfs, failures, seen = [], [], set()
    for text in inputs:
        path = Path(text).expanduser()
        if path.is_dir():
            found = sorted(p for p in path.iterdir() if p.is_file() and p.suffix.lower() == ".pdf")
            if not found:
                kept = any(path.glob(f"*/{ORIGINALS}/*.pdf"))
                hint = (f'; its papers are already converted, re-run them with "{path / "*" / ORIGINALS / "*.pdf"}"'
                        if kept else "")
                failures.append((text, f"No PDF in folder {path}{hint}"))
        elif not path.exists() and glob.has_magic(text):
            found = sorted(Path(m) for m in glob.glob(str(path))
                           if Path(m).is_file() and Path(m).suffix.lower() == ".pdf")
            if not found:
                failures.append((text, f"No PDF matches {text}"))
        else:
            found = [path]
        for pdf in found:
            key = os.path.normcase(str(pdf.resolve()))
            if key not in seen:
                seen.add(key)
                pdfs.append(pdf)
    return pdfs, failures


def main(argv=None) -> int:
    if hasattr(sys.stdout, "reconfigure"):
        sys.stdout.reconfigure(errors="backslashreplace")
    args = parse_args(argv)
    ui = UI(color=not args.no_color)
    _CROSSREF.update(client=None, cache=not args.no_cache, warn=lambda m: ui.warn(m.removeprefix("WARNING ")))
    pdfs, failures = expand_inputs(args.inputs)
    batch = len(pdfs) + len(failures) > 1
    if args.from_json and batch:
        ui.error("--from-json PATH reads one saved response: give a single PDF, or a bare "
                 "--from-json to read each output folder's assets/ocr.json.")
        return 2
    client = []  # the Mistral client, or why it failed: its key check is made once per batch

    def get_client():
        if not client:
            try:
                client.append(connect(ui))
            except ValueError as error:
                client.append(error)
        if isinstance(client[0], Exception):
            raise ValueError(str(client[0]))
        return client[0]

    results = []
    for name, reason in failures:
        ui.error(reason)
        results.append((name, "failed", reason))
    code = 1 if failures else 0
    for i, pdf in enumerate(pdfs, 1):
        if batch:
            ui.header(f"[{i}/{len(pdfs)}] {pdf.name}")
        status, detail, result = convert_one(pdf, args, ui, get_client)
        results.append((pdf.name, status, detail))
        if result == 130:
            if batch:
                ui.error(f"Batch stopped: {len(pdfs) - i} PDF(s) not converted.")
            return 130
        code = result if result == 1 or code == 0 else code  # a failure outranks a duplicate
    if batch:
        count = {s: sum(1 for _, status, _ in results if status == s)
                 for s in ("converted", "previewed", "already done", "duplicate", "failed")}
        title = ", ".join(f"{n} {s}" for s, n in count.items() if n or s in ("converted", "failed"))
        ui.summary(f"Batch: {title}",
                   [(name, status + (f": {detail}" if detail else "")) for name, status, detail in results])
    return code


def convert_one(pdf, args, ui, get_client):
    """Check, convert and write one PDF. Returns (status, detail, exit code)."""
    ui.warnings = []  # each PDF's summary counts its own warnings
    cache = None  # the saved OCR response of this run, once Mistral has been paid

    def recovery():
        if cache:
            output = f' -o "{args.output}"' if args.output else ""
            ui.warn(f"The paid OCR response is saved in {cache}. Rebuild without a new API call:\n"
                    f'  mistral-ocr "{pdf}"{output}{" --si" if args.si else ""} --from-json "{cache}"')

    try:
        pdf = pdf.expanduser().resolve()
        if args.si:
            return convert_si(pdf, args, ui, get_client)
        stem = pdf.stem
        if args.output:
            parent = args.output.expanduser().resolve()
            if parent.exists() and not parent.is_dir():
                raise ValueError(f"-o is not a folder: {parent}")
            out = parent / stem
        elif pdf.parent.name == ORIGINALS and pdf.parent.parent.name == stem:
            out = pdf.parent.parent  # a PDF already kept in DIR/not_to_use/
        else:
            out = pdf.with_suffix("")
        if not pdf.is_file() and (out / ORIGINALS / pdf.name).is_file():
            pdf = out / ORIGINALS / pdf.name  # named by its old place: it was moved into DIR
        if args.from_json is None and not pdf.is_file():
            raise ValueError(f"PDF does not exist: {pdf}")
        if args.from_json is None and pdf.suffix.lower() != ".pdf":
            raise ValueError(f"Not a .pdf file: {pdf}")
        if out == pdf or (pdf.is_relative_to(out) and pdf.parent != out / ORIGINALS):
            raise ValueError(f"Output folder would contain or replace the PDF: {out}")
        if out.exists() and not out.is_dir():
            raise ValueError(f"Output path exists and is not a folder: {out}")
        if args.pages and not PAGES.match(args.pages.replace(" ", "")):
            raise ValueError(f"Bad --pages value {args.pages!r}; use e.g. 0-5 or 0,2-4.")
        if (args.from_json is None and not args.force and out.is_dir()
                and (out / "assets" / "ocr.json").is_file()):
            # A second run on the same PDF: at most a tidy of an older layout, nothing billed.
            if tidy(pdf, out, ui, args.dry_run):
                return "already done", "would tidy" if args.dry_run else "tidied", 0
            ui.ok(f"Already converted: {out}. Nothing to do "
                  "(--force to redo the OCR, --from-json --force to rebuild for free).")
            return "already done", "", 0
        if out.exists() and not args.force and not args.dry_run:
            raise ValueError(f"Output exists: {out}. Pass --force to back it up and rewrite.")
        if not 1 <= args.keywords <= 12:
            raise ValueError(f"Bad --keywords value {args.keywords}; use 1 to 12.")
        if args.from_json is None:
            check_pdf(pdf)
        if args.output and not args.dry_run and not out.parent.exists():
            out.parent.mkdir(parents=True)
            ui.ok(f"Created folder: {out.parent}")

        if args.from_json is not None:
            source = Path(args.from_json).expanduser().resolve() if args.from_json else out / "assets" / "ocr.json"
            try:
                raw = source.read_text(encoding="utf-8")
                doc = json.loads(raw)
            except (OSError, ValueError) as error:
                raise ValueError(f"Cannot read OCR response {source}: {error}") from None
            ui.ok(f"Loaded saved OCR response: {source}")
        elif args.dry_run:
            ui.plan(f"Would upload {pdf.name} ({human_size(pdf.stat().st_size)}) to Mistral and run {args.model}"
                    + (f" on pages {args.pages}" if args.pages else ""))
            if guarded(out, args):
                ui.plan(f"Would OCR the first {PROBE_PAGES} pages first, and stop there if the paper "
                        "is already in the base")
            if not args.no_resolve:
                ui.plan("Would look the references up on Crossref")
            ui.plan("Would check the output folder is writable and the API key is accepted, "
                    "before uploading")
            if args.no_rename:
                ui.plan(f"Would move: {pdf} -> {out / ORIGINALS / pdf.name}")
            else:
                ui.plan(f"Would move {pdf.name} to {out / ORIGINALS} and rename it, the output folder "
                        "and the markdown to <year>_<Author>_<keywords> once the OCR gives the title")
            if args.output and not out.parent.exists():
                ui.plan(f"Would create folder: {out.parent}")
            if out.exists():
                ui.plan(f"Would back up: {out} -> {backup_path(out).name}" if args.force
                        else f"Would refuse: {out} exists (pass --force)")
            for rel in markdown_paths(stem, args.lite) + [
                    "assets/img-*", "assets/references.md"] + ([] if args.no_resolve else ["assets/references.bib"]) + [
                    "assets/ocr.json"]:
                ui.plan(f"Would write: {out / rel}")
            return "previewed", "", 0
        else:
            folders = {out.parent, pdf.parent}  # the PDF leaves its folder for DIR/not_to_use/
            check_writable(sorted(folders), max(len(out.name), len(pdf.stem), STEM_MAX), ui)
            doc = run_ocr(get_client(), pdf, args.model, args.pages and args.pages.replace(" ", ""), ui,
                          guard=duplicate_guard(pdf, out, args, ui))
            raw = json.dumps(doc, indent=2, ensure_ascii=False)
            # Never inside DIR: with --force, DIR is backed up before the cache is cleared.
            cache = save_response(pdf, raw, out.parent if pdf.is_relative_to(out) else pdf.parent)
            detail = finish(pdf, out, args, ui, doc, raw)
            long_path(cache).unlink()  # this run's own copy; the response is now in assets/ocr.json
            return "converted", detail, 0
        detail = finish(pdf, out, args, ui, doc, raw)
        return ("previewed" if args.dry_run else "converted"), detail, 0
    except Duplicate as found:
        ui.warn(f"Duplicate: {pdf.name} is {found}. Stopped after the first pages: {found.billed} "
                "page(s) billed, nothing written, the PDF is left where it is. If it is another "
                "paper or edition, run again with --allow-duplicate.")
        return "duplicate", str(found), EXIT_DUPLICATE
    except (OSError, ValueError) as error:
        ui.error(str(error))
        recovery()
        return "failed", str(error), 1
    except KeyboardInterrupt:
        ui.error("Interrupted; no output folder was changed.")
        recovery()
        return "failed", "interrupted", 130
    except Exception as error:  # a bug: report it plainly, and keep the paid response usable
        ui.error(f"Unexpected error: {type(error).__name__}: {error}")
        recovery()
        return "failed", f"unexpected error: {type(error).__name__}", 1


SI_IMAGE_PREFIX = "si-"


def prefix_si_images(doc):
    """A copy of an SI OCR response whose image ids carry the si- prefix (img-0.jpeg -> si-img-0.jpeg).

    Mistral names figures img-N.jpeg in every PDF, so the SI's would clash with the main text's
    files in assets/. The ids and their markdown references are renamed before conversion; the
    saved assets/ocr.si.json keeps the original ids. `literarthur build lite` does the same
    (crates/core/src/lite.rs, prefix_si_images), so both give the same text."""
    doc = json.loads(json.dumps(doc))
    for page in doc.get("pages") or []:
        text = page.get("markdown") or ""
        for image in page.get("images") or []:
            old = str(image.get("id") or "")
            if not old:
                continue
            new = SI_IMAGE_PREFIX + Path(old).name
            text = re.sub(r"\]\(\s*" + re.escape(old) + r"\s*\)", lambda _m, n=new: f"]({n})", text)
            image["id"] = new
        page["markdown"] = text
    return doc


def si_folder(pdf):
    """The paper folder of an SI PDF: its folder, or the parent of its not_to_use/."""
    return pdf.parent.parent if pdf.parent.name == ORIGINALS else pdf.parent


def convert_si(pdf, args, ui, get_client):
    """Convert an SI PDF into its paper's folder. Returns (status, detail, exit code)."""
    out = si_folder(pdf)
    stem = out.name
    lite, ocr, kept = f"{stem}.si.lite.md", "assets/ocr.si.json", f"{ORIGINALS}/{stem}.si.pdf"
    if not (out / f"{stem}.lite.md").is_file():
        raise ValueError(f"--si needs the PDF inside an existing paper folder holding {stem}.lite.md; "
                         f"{out} has none.")
    if args.output or args.pages and not PAGES.match(args.pages.replace(" ", "")):
        raise ValueError("--si takes no -o, and --pages must look like 0-5 or 0,2-4.")
    if args.from_json is None and not args.force and (out / ocr).is_file():
        ui.ok(f"SI already converted: {out / ocr} exists. Nothing to do (--force redoes the OCR, "
              "--from-json --force rebuilds for free).")
        return "already done", "", 0
    if args.from_json is not None and not args.force and (out / lite).exists() and not args.dry_run:
        raise ValueError(f"{out / lite} exists. Pass --force to rewrite the SI files.")
    cache = None
    if args.from_json is not None:
        source = Path(args.from_json).expanduser().resolve() if args.from_json else out / ocr
        try:
            raw = source.read_text(encoding="utf-8")
            doc = json.loads(raw)
        except (OSError, ValueError) as error:
            raise ValueError(f"Cannot read OCR response {source}: {error}") from None
        ui.ok(f"Loaded saved OCR response: {source}")
    else:
        if not pdf.is_file():
            raise ValueError(f"PDF does not exist: {pdf}")
        if pdf.suffix.lower() != ".pdf":
            raise ValueError(f"Not a .pdf file: {pdf}")
        if args.dry_run:
            ui.plan(f"Would upload {pdf.name} ({human_size(pdf.stat().st_size)}) to Mistral and run {args.model}"
                    + (f" on pages {args.pages}" if args.pages else "") + f" as the SI of {stem}")
            for rel in (lite, ocr, "assets/<image> (names still free)"):
                ui.plan(f"Would {'replace' if (out / rel).exists() else 'write'}: {out / rel}")
            ui.plan(f"Would move: {pdf} -> {out / kept}")
            return "previewed", "", 0
        check_pdf(pdf)
        check_writable([out], len(stem) + len(".si.lite.md"), ui)
        doc = run_ocr(get_client(), pdf, args.model, args.pages and args.pages.replace(" ", ""), ui)
        raw = json.dumps(doc, indent=2, ensure_ascii=False)
        cache = save_response(pdf, raw, out)
    conv = convert(prefix_si_images(doc), ui)
    files = {lite: mdtrim.trim(conv.markdown)[0], ocr: raw}
    taken = []
    for name, blob in conv.images.items():
        if (out / "assets" / name).exists() and (out / "assets" / name).read_bytes() != blob:
            taken.append(name)  # never overwrite a file that is not this SI's own
        else:
            files[f"assets/{name}"] = blob
    if taken:
        ui.warn(f"{len(taken)} SI figure(s) not written, their names are already used: "
                + ", ".join(taken))
    if args.dry_run:
        for rel in files:
            ui.plan(f"Would {'replace' if (out / rel).exists() else 'write'}: {out / rel}")
        return "previewed", "", 0
    for rel, content in files.items():
        target = long_path(out / rel)
        target.parent.mkdir(parents=True, exist_ok=True)
        partial = target.with_name(f".{target.name}.partial-{stamp()}")
        if isinstance(content, bytes):
            partial.write_bytes(content)
        else:
            with partial.open("w", encoding="utf-8", newline="\n") as handle:
                handle.write(content)
        os.replace(partial, target)
        ui.ok(f"Wrote: {out / rel}")
    if pdf.is_file() and pdf != out / kept:
        destination = out / kept
        if destination.exists():
            ui.warn(f"{destination} already exists; {pdf} is left where it is.")
        else:
            destination.parent.mkdir(exist_ok=True)
            move(pdf, destination)
            ui.ok(f"Moved: {pdf} -> {destination}")
    if cache:
        long_path(cache).unlink()
    if (out / "corrections.yaml").is_file():
        ui.warn(f"{stem} has a corrections.yaml: run `literarthur build lite {stem}` "
                "so its SI corrections are applied.")
    ui.summary(f"Converted SI of {stem}", [("Pages", conv.pages), ("Figures", len(conv.images)),
                                           (lite, human_size(len(files[lite].encode("utf-8"))))])
    return "converted", f"SI -> {out}", 0


def finish(pdf, out, args, ui, doc, raw):
    """Convert an OCR response, name the paper and write the output (or preview it with --dry-run)."""
    stem = pdf.stem
    conv = convert(doc, ui)
    old_out = out
    stem, out, new_pdf = choose_name(pdf, out, args, doc, ui)
    target = out / ORIGINALS / f"{stem}.pdf"  # where the PDF ends, renamed or not
    named = target if pdf.is_file() else pdf
    (ui.plan if args.dry_run else ui.ok)(
        f"{'Would name' if args.dry_run else 'Name'}: {stem}" + ("" if new_pdf else " (unchanged)"))
    bib = None if args.dry_run else resolve_bibliography(conv, ui, enabled=not args.no_resolve)
    files = planned_files(stem, conv, raw, args.lite, bib)
    if conv.references:
        files["assets/references.md"] = references_markdown(conv, named.name)
    # With --force, the old output folder is replaced by the renamed one: back it up too.
    retire = old_out if out != old_out and old_out.exists() and not same_file(old_out, out) else None

    if args.dry_run:
        resolving = conv.references and not args.no_resolve
        if resolving:
            ui.plan(f"Would look {len(conv.references)} references up on Crossref")
            files["assets/references.bib"] = ""
        if out.exists():
            ui.plan(f"Would back up: {out} -> {backup_path(out).name}" if args.force
                    else f"Would refuse: {out} exists (pass --force)")
        for rel in files:
            ui.plan(f"Would write: {out / rel}")
        if retire:
            ui.plan(f"Would back up: {retire} -> {backup_path(retire).name}" if args.force
                    else f"Would refuse: {retire} exists (pass --force)")
        if pdf.is_file():
            backed_up = pdf.is_relative_to(old_out) or pdf.is_relative_to(out)
            ui.plan(f"Would move: {pdf}" + (" (from the backup)" if backed_up else "") + f" -> {target}")
        return f"would be {stem}"

    replaced = {out: write_tree(out, files, args.force, ui)}
    if retire:
        backup = backup_path(retire)
        rename(retire, backup)
        ui.ok(f"Backed up: {retire} -> {backup.name}")
        replaced[retire] = backup
    source = pdf
    for folder, backup in replaced.items():  # a PDF inside a replaced DIR is now in its backup
        if backup and pdf.is_relative_to(folder):
            source = backup / pdf.relative_to(folder)
    if source.is_file():
        created = not target.parent.exists()
        try:
            target.parent.mkdir(exist_ok=True)
            move(source, target)
            ui.ok(f"Moved: {source} -> {target}")
        except OSError as error:
            named = pdf
            if created:
                with contextlib.suppress(OSError):
                    target.parent.rmdir()  # only the empty folder made just above
            ui.warn(f"Could not move {source.name} to {target} ({error}); it stays in "
                    f"{source.parent} and the output is written as {stem}.")
    rows = [("Pages", conv.pages), ("Figures", len(conv.images)), ("Tables", conv.tables),
            ("References", f"{len(conv.references)}" + ("" if conv.numbered or not conv.references
                                                         else " (unnumbered)")),
            ("Citations linked", conv.citations),
            ("BibTeX", "skipped (--no-resolve)" if args.no_resolve
             else f"{conv.resolved[0]}/{conv.resolved[1]} resolved on Crossref" if conv.resolved else "—"),
            (f"{stem}.md", human_size(len(conv.markdown.encode("utf-8"))))]
    if args.lite:
        lite = files[f"{stem}.lite.md"]
        saved = 100 * (len(conv.markdown) - len(lite)) // max(1, len(conv.markdown))
        rows.append((f"{stem}.lite.md", f"{human_size(len(lite.encode('utf-8')))} ({saved}% smaller)"))
    if ui.warnings:
        rows.append(("Warnings", len(ui.warnings)))
    ui.summary(f"Converted {named.name} -> {out}", rows)
    return f"{named.name} -> {out}"


if __name__ == "__main__":
    sys.exit(main())
