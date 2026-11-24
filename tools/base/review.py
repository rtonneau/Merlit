#!/usr/bin/env python3
"""Extract and resolve the `[@...]` citations of a draft against the LiterArthur base.

Usage:
  python tools/base/review.py extract <draft.md> [--root ROOT]
  python tools/base/review.py resolve <draft.md> [--root ROOT]
  python tools/base/review.py search <terms...> [--limit N] [--root ROOT]

extract and resolve print JSON on stdout. The draft may live anywhere; the base (papers/) is read from ROOT,
which defaults to the repository root. Citations inside fenced or inline code are ignored.

`extract` prints a list with one entry per citation:
  raw       the citation text, e.g. "[@Key#rate-1, unverified]"
  key       the card key (null when the citation is malformed)
  record    the record number part after '#', e.g. "rate-1" (null when none)
  suffix    the text after the first comma, e.g. "unverified", "PDF p. 3, §Results", "card",
            "proposed" (null when none)
  line      1-based line of the citation in the draft
  sentence  the sentence of the draft that holds the citation

`resolve` adds to each entry:
  folder, card      the paper folder name and the path of its card.md (null when the key is unknown)
  page              the PDF page for a "PDF p. N" suffix (else null)
  page_text         the .lite.md text of that page, between its marker and the next (else null)
  record_data       the record: id, type, the type's text field, page, quantities (k, g, energy),
                    conditions, verified, note (else null)
  errors            list of strings: malformed citation, unknown key, unknown record, missing page

`search` prints {"terms", "records", "cards"}: candidates for a claim, by case-insensitive substring
match, each list ranked by the number of distinct terms matched (then by id / key) and capped at
--limit (default 20). A record hit (read from ROOT/records.sqlite; terms are looked for in its id,
text field and note) has id, paper, type, text, verified (bool), matched. A card hit has key,
folder, title, matched and lines (the card lines that contain a term, with 1-based numbers).

The citation grammar comes from check.py (CITE_RE, CITE_PDF_RE, MARKER_RE).
"""
import json
import re
import sqlite3
import sys
from pathlib import Path

sys.path.insert(0, str(Path(__file__).resolve().parent))
import check  # noqa: E402
import records  # noqa: E402

REPO_ROOT = check.REPO_ROOT
TEXT_FIELDS = ("reaction", "species", "particle", "statement")
QUANTITY_FIELDS = ("k", "g", "energy")
CONDITION_FIELDS = ("dose", "dose_rate", "dpp", "pulse_length", "frequency", "o2", "ph", "temperature", "time")
LOCATE_RE = re.compile(r"\[@[^\]\n]*\]?")  # finds a citation candidate; check.CITE_RE judges it
SENTENCE_END_RE = re.compile(r"(?<=[.!?])\s+")


def _blank_code(text):
    """The text with fenced and inline code blanked out, keeping every offset and line break."""
    def blank(m):
        return re.sub(r"[^\n]", " ", m.group(0))
    text = re.sub(r"^(```|~~~).*?^\1[ \t]*$", blank, text, flags=re.S | re.M)
    return re.sub(r"`[^`\n]*`", blank, text)


def _sentence(text, pos):
    """The sentence of the paragraph of `text` that holds offset `pos`."""
    start = text.rfind("\n\n", 0, pos)
    start = 0 if start < 0 else start + 2
    end = text.find("\n\n", pos)
    end = len(text) if end < 0 else end
    para = text[start:end]
    at = pos - start
    begin = 0
    for m in SENTENCE_END_RE.finditer(para):
        if m.end() <= at:
            begin = m.end()
        else:
            return re.sub(r"\s+", " ", para[begin:m.start()]).strip()
    return re.sub(r"\s+", " ", para[begin:]).strip()


def extract_citations(text):
    """The citations of a draft text, in order, as dicts (see the module docstring)."""
    body = _blank_code(text)
    out = []
    for m in LOCATE_RE.finditer(body):
        raw = m.group(0)
        c = check.CITE_RE.match(raw)
        out.append({
            "raw": raw,
            "key": c.group(1) if c else None,
            "record": c.group(2) if c else None,
            "suffix": c.group(3).strip() if c and c.group(3) is not None else None,
            "line": body.count("\n", 0, m.start()) + 1,
            "sentence": _sentence(body, m.start()),
        })
    return out


def cards_by_key(root):
    """{card key: paper folder Path} of the base at `root`."""
    out = {}
    for card in sorted((Path(root) / check.PAPERS_DIR).glob("*/card.md")):
        fm = check.parse_frontmatter(card.read_text(encoding="utf-8")) or {}
        if fm.get("key"):
            out[fm["key"]] = card.parent
    return out


def page_text(lite, number):
    """The text of PDF page `number` of a .lite.md (marker excluded), or None without that marker."""
    chunk, inside = [], False
    for line in lite.read_text(encoding="utf-8").splitlines():
        m = check.MARKER_RE.match(line)
        if m:
            if inside:
                break
            inside = int(m.group(1)) == number
        elif inside:
            chunk.append(line)
    return "\n".join(chunk).strip() if inside else None


def record_data(rec):
    """The public view of a parsed record: no parser bookkeeping."""
    data = {"id": rec.get("id"), "type": rec.get("type"), "page": rec.get("page")}
    for f in TEXT_FIELDS:
        if f in rec:
            data[f] = rec[f]
    data["quantities"] = {f: rec[f] for f in QUANTITY_FIELDS if f in rec}
    data["conditions"] = {f: rec[f] for f in CONDITION_FIELDS if f in rec}
    data["verified"] = rec.get("verified")
    if "note" in rec:
        data["note"] = rec["note"]
    return data


def resolve_citations(text, root):
    """extract_citations plus folder, card, page, page_text, record_data and errors for each."""
    cards = cards_by_key(root)
    loaded = {}

    def paper_records(key):
        if key not in loaded:
            doc, _ = records.load_records(cards[key])
            loaded[key] = {r["id"]: r for r in (doc or {}).get("records") or [] if isinstance(r, dict) and "id" in r}
        return loaded[key]

    out = []
    for cit in extract_citations(text):
        cit.update({"folder": None, "card": None, "page": None, "page_text": None, "record_data": None, "errors": []})
        errs = cit["errors"]
        key = cit["key"]
        if key is None:
            errs.append(f"malformed citation '{cit['raw']}'")
        elif key not in cards:
            errs.append(f"unknown key '{key}'")
        else:
            folder = cards[key]
            cit["folder"] = folder.name
            cit["card"] = str(folder / "card.md")
            if cit["record"] is not None:
                rec = paper_records(key).get(f"{key}#{cit['record']}")
                if rec is None:
                    errs.append(f"unknown record {key}#{cit['record']}")
                else:
                    cit["record_data"] = record_data(rec)
            elif cit["suffix"] and (p := check.CITE_PDF_RE.match(cit["suffix"])):
                cit["page"] = int(p.group(1))
                lite = folder / f"{folder.name}.lite.md"
                cit["page_text"] = page_text(lite, cit["page"]) if lite.is_file() else None
                if cit["page_text"] is None:
                    errs.append(f"missing page: no '<!-- page {cit['page']} -->' marker in {lite.name}")
        out.append(cit)
    return out


def _matched(terms, text):
    low = text.lower()
    return [t for t in terms if t in low]


def search_records(terms, root):
    """Record hits for `terms` (lower-cased) in ROOT/records.sqlite, unranked and uncapped."""
    db = Path(root) / records.DB_NAME
    if not db.is_file():
        return []
    conn = sqlite3.connect(f"file:{db.as_posix()}?mode=ro", uri=True)
    try:
        rows = conn.execute("SELECT id, paper, type, reaction, species, particle, statement, "
                            "verified_date, note FROM records").fetchall()
    finally:
        conn.close()
    out = []
    for rid, paper, rtype, *fields, verified, note in rows:
        text = next((f for f in fields if f), "")
        matched = _matched(terms, " ".join([rid, text, note or ""]))
        if matched:
            out.append({"id": rid, "paper": paper, "type": rtype, "text": text,
                        "verified": verified is not None, "matched": len(matched)})
    return out


def search_cards(terms, root):
    """Card hits for `terms` (lower-cased), unranked and uncapped."""
    out = []
    for card in sorted((Path(root) / check.PAPERS_DIR).glob("*/card.md")):
        text = card.read_text(encoding="utf-8")
        fm = check.parse_frontmatter(text) or {}
        matched = _matched(terms, text)
        if not matched:
            continue
        lines = [{"line": n, "text": ln.strip()} for n, ln in enumerate(text.splitlines(), 1)
                 if _matched(terms, ln)]
        out.append({"key": fm.get("key"), "folder": card.parent.name, "title": fm.get("title"),
                    "matched": len(matched), "lines": lines})
    return out


def search(terms, root, limit=20):
    """{"terms", "records", "cards"}: hits ranked by matched terms, each list capped at `limit`."""
    terms = [t.lower() for t in terms]
    rank = lambda item, name: (-item["matched"], item[name] or "")  # noqa: E731
    recs = sorted(search_records(terms, root), key=lambda r: rank(r, "id"))
    cards = sorted(search_cards(terms, root), key=lambda c: rank(c, "key"))
    return {"terms": terms, "records": recs[:limit], "cards": cards[:limit]}


def main(argv):
    args = argv[1:]
    root = REPO_ROOT
    if "--root" in args:
        i = args.index("--root")
        if i + 1 >= len(args):
            print("error: --root needs a path", file=sys.stderr)
            return 2
        root = Path(args[i + 1])
        del args[i:i + 2]
    limit = 20
    if "--limit" in args:
        i = args.index("--limit")
        try:
            limit = int(args[i + 1])
            if limit < 0:
                raise ValueError
        except (IndexError, ValueError):
            print("error: --limit needs a non-negative integer", file=sys.stderr)
            return 2
        del args[i:i + 2]
    if args and args[0] == "search":
        if len(args) < 2:
            print("Usage: review.py search <terms...> [--limit N] [--root ROOT]", file=sys.stderr)
            return 2
        sys.stdout.reconfigure(encoding="utf-8")
        print(json.dumps(search(args[1:], root, limit), ensure_ascii=False, indent=2))
        return 0
    if len(args) != 2 or args[0] not in ("extract", "resolve"):
        print("Usage: review.py extract|resolve <draft.md> | search <terms...> [--limit N] [--root ROOT]", file=sys.stderr)
        return 2
    draft = Path(args[1])
    if not draft.is_file():
        print(f"error: no draft file {draft}", file=sys.stderr)
        return 2
    text = draft.read_text(encoding="utf-8")
    result = extract_citations(text) if args[0] == "extract" else resolve_citations(text, root)
    sys.stdout.reconfigure(encoding="utf-8")
    print(json.dumps(result, ensure_ascii=False, indent=2))
    return 0


if __name__ == "__main__":
    sys.exit(main(sys.argv))
