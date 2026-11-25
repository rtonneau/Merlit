#!/usr/bin/env python3
"""Generate INDEX.md, library.bib and the .lite.md texts of the LiterArthur base.

Usage: python tools/base/build.py index|bib|db|migrate [ROOT]
       python tools/base/build.py bib --card-wins KEY FIELD[,FIELD...] [ROOT]
       python tools/base/build.py lite [--force] (FOLDER | --all) [ROOT]

ROOT defaults to the repository root. INDEX.md and library.bib are generated:
never edit them by hand, edit a card and rebuild. check.py fails when a
committed file differs from a fresh build.

index  one root INDEX.md, one row per card, sorted by year then key.
bib    library.bib, one entry per card, key = card key, sorted by year then key.
       Fields the cards carry (title, year, doi) follow the card; every other
       field already in library.bib (authors with full names, volume, pages,
       publisher, url, ...) is kept as it is, so a rebuild never drops data.
       A card without an entry yet gets one from its own fields.
       --card-wins KEY FIELDS: for that one card, the named fields follow the
       card too (author from `authors`, journal, volume, number, pages,
       publisher, url, title, year, doi); a field the card leaves empty is
       removed from the entry. The Dashboard's card editor passes the fields
       it changed, so untouched fields (full author names) stay as they are.
db     records.sqlite and records.sql at the root, from every papers/*/records.yaml
       (schema in records.py) and the author details of authors.toml (authors.py;
       orcid, affiliation, email columns, full_name overriding the bib-derived one): rows sorted by paper, type, number, no timestamps,
       VACUUMed, so two runs write the same bytes. records.sql is a text dump of
       the database; check.py fails when it, or the content of records.sqlite,
       differs from a fresh build. An invalid records.yaml writes nothing (exit 1).
migrate every papers/*/records.yaml older than the current schema is upgraded through
       the registered steps (records.MIGRATIONS, one per version) and rewritten
       canonically (records.dump_records): key order fixed, strings double-quoted,
       and COMMENTS DROPPED, so review the diff. Files already at the current
       version are left untouched (comments kept). A file that does not parse,
       is newer than the tools, or does not validate after migrating stops the
       run before anything is written (exit 1). Run `db` afterwards.
lite   rebuild papers/<folder>/<folder>.lite.md from assets/ocr.json (the local
       file, else the PDF store copy) through the converter's own pipeline
       (mistral-ocr.py, mdtrim.py), with page markers, then apply the paper's
       corrections.yaml (see below). When the paper has a supplement (SI), the
       same is done for <folder>.si.lite.md from assets/ocr.si.json (the SI
       PDF's own OCR response, local else PDF store copy; its page markers are
       the SI PDF's page index) with the corrections marked `source: si`. A
       paper with neither an SI text nor an ocr.si.json is built exactly as
       before; the SI is reported on its own line ("<folder> (SI)").
       A text (main or SI) is written only when the new text
       equals the current one apart from page markers, or equals the raw
       rebuild with only some of the corrections applied (entries just added,
       anywhere in the list); otherwise the difference is reported and the file
       is left alone, which protects hand edits.
       --force overwrites a differing text with the rebuild after printing the
       marker-insensitive diff. It is how a correction is retracted or edited:
       remove or change the entry in corrections.yaml, then run
       `build.py lite --force <folder>`, and read the printed diff (it must
       show only that correction). Entries that cannot apply still block it.

corrections.yaml (optional, next to card.md) lists confirmed OCR errors, a YAML
list of entries with three keys; ocr.json is never touched:

    - wrong: "Body tcxt of"     # text as the .lite.md has it, found on the page
      right: "Body text of"
      page: 2                   # PDF page index, as in <!-- page N -->
      source: si                # optional: main (default) or si

`source: si` makes the entry apply to the SI text (<folder>.si.lite.md), and its
`page` is then a page of the SI PDF; without `source` the entry applies to the
main text. Text is plain, 'single-quoted' or "double-quoted"; only this subset of YAML is
read. In double quotes a backslash starts an escape ("\\n" is a line break,
"\\t" a TAB), so write backslashes and LaTeX ('\\alpha', '$x_{\\rm aq}$') in
single quotes, where a quote is doubled (''). A literal tab in the text is an
error, and `right` may not hold a `<!-- page N -->` line. Entries apply in file
order to the text of page N (its marker to the next). A `wrong` text not found
on its page, or found more than once there, is reported and not applied: the
rebuild writes nothing for that paper and exits 1, and check.py fails. For the
ambiguous case, lengthen `wrong` with context until it matches once. An entry
marked `source: si` in a paper without an SI text is reported by check.py.
"""
import difflib
import functools
import importlib.util
import json
import re
import sys
import unicodedata
from pathlib import Path

sys.path.insert(0, str(Path(__file__).resolve().parent))
from check import PAPERS_DIR, REPO_ROOT, parse_frontmatter  # noqa: E402
import settings  # noqa: E402

INDEX_NAME = "INDEX.md"
BIB_NAME = "library.bib"
BIB_HEADER = (
    "% BibTeX of the papers in this knowledge base, one entry per paper.\n"
    "% Keys: FirstAuthorFamilyName_Year (see AGENTS.md).\n"
    "% Generated by `python tools/base/build.py bib` from the cards; do not edit by hand.\n"
)
ENTRY_TYPES = {"preprint": "misc", "thesis": "mastersthesis"}
# optional card fields copied into a new library.bib entry (from the fetched BibTeX)
OPTIONAL_BIB = ("volume", "number", "pages", "publisher", "url")
# bib fields --card-wins may name
CARD_WINS_FIELDS = ("title", "author", "journal", "year", "doi") + OPTIONAL_BIB
OCR_DIR = REPO_ROOT / "tools" / "ocr"


def load_cards(root):
    """[(frontmatter dict, folder name)] sorted by year then key."""
    cards = []
    for card in sorted((Path(root) / PAPERS_DIR).glob("*/card.md")):
        fm = parse_frontmatter(card.read_text(encoding="utf-8"))
        if fm and fm.get("key"):
            cards.append((fm, card.parent.name))
    cards.sort(key=lambda c: (str(c[0].get("year", "")), str(c[0]["key"])))
    return cards


def index_text(root):
    lines = [
        "# Paper index",
        "",
        "One row per paper, sorted by year then key. Generated by",
        "`python tools/base/build.py index` from the cards; do not edit by hand.",
        "",
        "| Key | Year | Title | Topic | Tags | Card |",
        "|---|---|---|---|---|---|",
    ]
    for fm, folder in load_cards(root):
        tags = fm.get("tags", [])
        tags = ", ".join(tags) if isinstance(tags, list) else str(tags)
        title = str(fm.get("title", "")).replace("|", "\\|")
        lines.append(f"| [@{fm['key']}] | {fm.get('year', '')} | {title} | {fm.get('topic', '')} "
                     f"| {tags} | [{folder}]({PAPERS_DIR}/{folder}/card.md) |")
    return "\n".join(lines) + "\n"


# ---- records database -----------------------------------------------------

def records_docs(root):
    """([(card key, parsed doc)], [error]) of every papers/*/records.yaml, sorted by folder; the
    schema is checked (not the pages: check.py does that against the .lite.md)."""
    sys.path.insert(0, str(Path(__file__).resolve().parent))
    import records
    docs, errors = [], []
    for card in sorted((Path(root) / PAPERS_DIR).glob("*/card.md")):
        doc, errs = records.load_records(card.parent)
        if doc is None:
            continue
        fm = parse_frontmatter(card.read_text(encoding="utf-8")) or {}
        key = fm.get("key")
        path = card.parent / records.RECORDS_NAME
        if not key:
            errs = errs + [f"{path}: the card has no key"]
        if not errs:
            errs = [f"{path}: {e}" for e in records.validate_records(doc, key)]
        errors.extend(errs)
        docs.append((key, doc))
    return docs, errors


_INITIALS = re.compile(r"^(?:[^\W\d_]\.?(?:-[^\W\d_]\.?)?|(?:[^\W\d_]\.){2,})$")


def normalise_author(name):
    """A card author as the database stores it: trimmed, inner whitespace collapsed, the card's form."""
    return " ".join(str(name).split())


def _fold(text):
    """Surname for comparing: diacritics, case, braces, spaces and punctuation ignored."""
    text = unicodedata.normalize("NFKD", text)
    return "".join(c for c in text.casefold() if c.isalnum())


def card_surname(name):
    """'da Silva G.' -> 'da Silva': the card name without its trailing initials."""
    parts = name.split()
    while len(parts) > 1 and _INITIALS.match(parts[-1]):
        parts.pop()
    return " ".join(parts)


def bib_authors(raw):
    """[(surname, 'Surname, Given' as in the bib)] of a bib author value, delimiters and braces removed."""
    value = re.sub(r"^[{\"]|[}\"]$", "", raw.strip())
    out = []
    for part in re.split(r"\s+and\s+", value):
        part = " ".join(part.replace("{", "").replace("}", "").split())
        if not part or part == "others":
            continue
        surname = part.split(",")[0] if "," in part else part.split()[-1]
        out.append((surname, part))
    return out


def card_authors(root):
    """[(card key, [(author name, full name or None)])] for every card, sorted by key. The full name is the
    bib author at the same position when its surname agrees with the card's, else None."""
    bib_file = Path(root) / BIB_NAME
    bib = parse_bib(bib_file.read_text(encoding="utf-8")) if bib_file.is_file() else {}
    out = []
    for fm, _ in load_cards(root):
        names = fm.get("authors") or []
        if not isinstance(names, list):
            continue
        fields = dict(bib.get(fm["key"], (None, []))[1])
        from_bib = bib_authors(fields["author"]) if "author" in fields else []
        row = []
        for i, name in enumerate(names):
            name = normalise_author(name)
            full = None
            if i < len(from_bib) and _fold(from_bib[i][0]) == _fold(card_surname(name)):
                full = from_bib[i][1]
            row.append((name, full))
        out.append((str(fm["key"]), row))
    return sorted(out)


def records_db(root):
    """(records.sql text, records.sqlite bytes, [error]) of a fresh build of the records database."""
    sys.path.insert(0, str(Path(__file__).resolve().parent))
    import authors
    import records
    docs, errors = records_docs(root)
    try:
        details = authors.load(root)
    except ValueError as e:
        errors.append(str(e))
    if errors:
        return None, None, errors
    conn = records.build_db(docs, card_authors(root), details)
    try:
        return records.dump_sql(conn), records.db_bytes(conn), []
    finally:
        conn.close()


def db_main(root):
    sys.path.insert(0, str(Path(__file__).resolve().parent))
    import records
    sql, data, errors = records_db(root)
    if errors:
        for e in errors:
            print(f"ERROR {e}")
        print("not written: fix records.yaml first")
        return 1
    write(root / records.DB_SQL_NAME, sql)
    (root / records.DB_NAME).write_bytes(data)
    print(f"wrote {records.DB_NAME} and {records.DB_SQL_NAME}")
    return 0


def migrate_main(root, registry=None, target=None):
    """Upgrade every records.yaml below target (default: the current schema); registry and target
    default to records.MIGRATIONS and records.SCHEMA_VERSION (tests pass their own)."""
    sys.path.insert(0, str(Path(__file__).resolve().parent))
    import records
    target = records.SCHEMA_VERSION if target is None else target
    plan, errors = [], []
    for card in sorted((Path(root) / PAPERS_DIR).glob("*/card.md")):
        path = card.parent / records.RECORDS_NAME
        doc, errs = records.load_records(card.parent)
        if doc is None:
            continue
        if errs:
            errors.extend(errs)
            continue
        version = doc["schema_version"]
        if version is None:
            errors.append(f"{path}: missing schema_version")
            continue
        if version == target:
            continue
        try:
            new, passed = records.migrate_doc(doc, target, registry)
        except ValueError as e:
            errors.append(f"{path}: {e}")
            continue
        text = records.dump_records(new)
        if target == records.SCHEMA_VERSION:
            parsed, errs = records.parse_records(text)
            key = (parse_frontmatter(card.read_text(encoding="utf-8")) or {}).get("key")
            errs = errs or records.validate_records(parsed, key)
            errors.extend(f"{path}: migrated text: {e}" for e in errs)
        plan.append((path, text, version))
    if errors:
        for e in errors:
            print(f"ERROR {e}")
        print("nothing migrated")
        return 1
    for path, text, version in plan:
        write(path, text)
        print(f"migrated {path} (schema {version} -> {target})")
    if not plan:
        print("nothing to migrate")
    return 0


# ---- BibTeX reading -------------------------------------------------------

def _skip_ws(s, i):
    while i < len(s) and s[i].isspace():
        i += 1
    return i


def _braced(s, i):
    """s[i] == '{'; return (index after the matching '}', raw text with braces)."""
    depth, j = 0, i
    while j < len(s):
        if s[j] == "{" and (j == 0 or s[j - 1] != "\\"):
            depth += 1
        elif s[j] == "}" and (j == 0 or s[j - 1] != "\\"):
            depth -= 1
            if depth == 0:
                return j + 1, s[i:j + 1]
        j += 1
    return len(s), s[i:]


def parse_bib(text):
    """{key: (entry type, [(field, raw value), ...])}; raw keeps its delimiters."""
    entries = {}
    pos = 0
    while True:
        at = text.find("@", pos)
        if at == -1:
            break
        m = re.compile(r"@(\w+)\s*\{\s*([^,\s]+)\s*,").match(text, at)
        if not m:
            pos = at + 1
            continue
        etype, key = m.group(1).lower(), m.group(2)
        i = m.end()
        fields = []
        while True:
            i = _skip_ws(text, i)
            while i < len(text) and text[i] == ",":
                i = _skip_ws(text, i + 1)
            if i >= len(text) or text[i] == "}":
                i += 1
                break
            fm = re.compile(r"([\w\-]+)\s*=\s*").match(text, i)
            if not fm:
                i += 1
                continue
            name, i = fm.group(1).lower(), fm.end()
            if text[i:i + 1] == "{":
                i, raw = _braced(text, i)
            elif text[i:i + 1] == '"':
                j = i + 1
                while j < len(text) and not (text[j] == '"' and text[j - 1] != "\\"):
                    j += 1
                raw, i = text[i:j + 1], j + 1
            else:
                j = i
                while j < len(text) and text[j] not in ",}":
                    j += 1
                raw, i = text[i:j].strip(), j
            fields.append((name, re.sub(r"\s+", " ", raw)))
        entries[key] = (etype, fields)
        pos = i
    return entries


def _norm(value):
    """Comparable form of a bib value or card value."""
    v = re.sub(r"^[{\"]|[}\"]$", "", value.strip())
    v = v.replace("{", "").replace("}", "").replace("\\&", "&").replace("&amp;", "&")
    v = re.sub(r"[‐-―−]", "-", v)
    return re.sub(r"\s+", " ", v).strip().casefold()


def _braces(value):
    return "{" + str(value).replace("&", "\\&").replace("%", "\\%") + "}"


def entry_text(fm, existing, wins=()):
    """BibTeX text of one card; `existing` is (type, fields) from the current file or None.
    `wins` names bib fields whose card value replaces the entry's (an empty one removes it)."""
    key = fm["key"]
    authors = fm.get("authors", [])
    authors = " and ".join(authors) if isinstance(authors, list) else str(authors)
    card = {"title": fm.get("title", ""), "year": fm.get("year", ""), "doi": fm.get("doi", "")}
    # fields the card can give when the entry has none of its own
    fallback = {"author": authors, "journal": fm.get("journal", "")}
    fallback.update((n, fm.get(n, "")) for n in OPTIONAL_BIB)
    if existing:
        etype, fields = existing[0], list(existing[1])
    else:
        etype = ENTRY_TYPES.get(str(fm.get("type", "")), "article")
        fields = []
    have = {n: i for i, (n, _) in enumerate(fields)}
    for name, value in card.items():
        value = str(value)
        if not value or value.startswith("#"):  # empty value followed by a comment
            continue
        if name in have:
            if _norm(fields[have[name]][1]) != _norm(value):
                fields[have[name]] = (name, _braces(value))
        else:
            fields.append((name, _braces(value)))
    for name in wins:
        value = str(fallback.get(name, card.get(name, "")))
        have = {n: i for i, (n, _) in enumerate(fields)}
        if not value or value.startswith("#"):
            if name in have:
                del fields[have[name]]
        elif name in have:
            if _norm(fields[have[name]][1]) != _norm(value):
                fields[have[name]] = (name, _braces(value))
        else:
            fields.append((name, _braces(value)))
    have = {n: i for i, (n, _) in enumerate(fields)}
    if not existing:
        for name, value in fallback.items():
            value = str(value)
            if value and not value.startswith("#") and name not in have:
                fields.append((name, _braces(value)))
    order = ["title", "author", "journal", "year", "volume", "number", "pages", "doi"]
    if not existing:
        fields.sort(key=lambda f: order.index(f[0]) if f[0] in order else len(order))
    body = "".join(f"  {n} = {v},\n" for n, v in fields)
    return f"@{etype}{{{key},\n{body}}}\n"


def bib_text(root, card_wins=None):
    """library.bib text; `card_wins` is None or (key, [bib field, ...]), see the docstring."""
    path = Path(root) / BIB_NAME
    current = parse_bib(path.read_text(encoding="utf-8")) if path.is_file() else {}
    cards = load_cards(root)
    if card_wins:
        key, names = card_wins
        if key not in {fm["key"] for fm, _ in cards}:
            raise ValueError(f"--card-wins: no card with key '{key}'")
        bad = [n for n in names if n not in CARD_WINS_FIELDS]
        if bad or not names:
            raise ValueError(f"--card-wins: unknown field(s) {', '.join(bad) or '(none given)'}"
                             f" (want {', '.join(CARD_WINS_FIELDS)})")
    entries = [entry_text(fm, current.get(fm["key"]),
                          card_wins[1] if card_wins and fm["key"] == card_wins[0] else ())
               for fm, _ in cards]
    return BIB_HEADER + "".join("\n" + e for e in entries)


def write(path, text):
    Path(path).write_bytes(text.encode("utf-8"))


# ---- .lite.md rebuild -----------------------------------------------------

class _Quiet:
    """Stand-in for the converter's terminal UI: keeps its warnings."""

    def __init__(self):
        self.warnings = []

    def warn(self, text):
        self.warnings.append(text)

    def ok(self, text):
        pass

    plan = status = error = ok


@functools.lru_cache(maxsize=None)
def _load_converter():
    """(mistral-ocr module, mdtrim module); the script's name has a hyphen."""
    if str(OCR_DIR) not in sys.path:
        sys.path.insert(0, str(OCR_DIR))
    import mdtrim
    spec = importlib.util.spec_from_file_location("mistral_ocr", OCR_DIR / "mistral-ocr.py")
    module = importlib.util.module_from_spec(spec)
    spec.loader.exec_module(module)
    return module, mdtrim


def lite_text(doc, si=False):
    """The .lite.md text of an OCR response (with page markers) and the converter's warnings.

    With si, the response is a supplement's: its figures get the converter's si- prefix, as in
    `mistral-ocr --si`, so they never share a name with the main text's."""
    converter, mdtrim = _load_converter()
    ui = _Quiet()
    conv = converter.convert(converter.prefix_si_images(doc) if si else doc, ui)
    return mdtrim.trim(conv.markdown)[0], ui.warnings


def lite_name(folder, si=False):
    """File name of a paper's text: <folder>.lite.md, or <folder>.si.lite.md for its supplement."""
    return f"{folder}.si.lite.md" if si else f"{folder}.lite.md"


def ocr_name(si=False):
    """File name of a paper's raw OCR response: ocr.json, or ocr.si.json for its supplement."""
    return "ocr.si.json" if si else "ocr.json"


def ocr_json_path(root, folder, local_only=False, si=False):
    """The folder's assets/ocr.json (assets/ocr.si.json for the SI), else its copy in the PDF store;
    None when neither exists."""
    local = Path(root) / PAPERS_DIR / folder / "assets" / ocr_name(si)
    if local.is_file():
        return local
    store = None if local_only else settings.pdf_store_or_none(root)
    if store:
        copy = Path(store) / PAPERS_DIR / folder / "assets" / ocr_name(si)
        if copy.is_file():
            return copy
    return None


CORRECTIONS_NAME = "corrections.yaml"
SOURCES = ("main", "si")
_PAGE_MARKER = re.compile(r"^<!-- page (\d+) -->$", re.M)
_DOUBLE = re.compile(r'"((?:[^"\\]|\\.)*)"\s*(?:#.*)?$')
_SINGLE = re.compile(r"'((?:[^']|'')*)'\s*(?:#.*)?$")


def _scalar(key, value):
    """(parsed value, error) of one `key: value` of corrections.yaml."""
    if value[:1] == '"':
        m = _DOUBLE.match(value)
        if not m:
            return None, f"{key}: unterminated or trailing text after the double-quoted string"
        if "\t" in m.group(1):
            return None, f"{key}: literal tab character in the text (write \\t inside double quotes)"
        try:
            return json.loads('"' + m.group(1) + '"'), None
        except ValueError:
            return None, f"{key}: bad escape in the double-quoted string (use \\\\, \\\", \\n, \\t, \\uXXXX)"
    if value[:1] == "'":
        m = _SINGLE.match(value)
        if not m:
            return None, f"{key}: unterminated or trailing text after the single-quoted string"
        if "\t" in m.group(1):
            return None, f"{key}: literal tab character in the text (write \\t inside double quotes)"
        return m.group(1).replace("''", "'"), None
    value = re.sub(r"\s+#.*$", "", value).strip()
    if not value:
        return None, f'{key}: empty value (write "" for an empty text)'
    if value[0] in "|>[{&*!%@`#":
        return None, f"{key}: unsupported YAML syntax; quote the text"
    return value, None


def parse_corrections(text):
    """([{wrong, right, page, source, line}], [error]) of a corrections.yaml text (a small YAML subset);
    source is "main" unless the entry says `source: si`."""
    entries, errors, current = [], [], None
    for number, raw in enumerate(text.splitlines(), 1):
        line = raw.rstrip()
        if not line.strip() or line.lstrip().startswith("#") or line.strip() == "[]":
            continue
        m = re.match(r"^\s*(-\s+)?([A-Za-z_]\w*)\s*:\s*(.*)$", line)
        if not m:
            errors.append(f"line {number}: expected '- wrong: ...' or '<key>: <value>', got '{line.strip()[:40]}'")
            continue
        dash, key, value = m.groups()
        if dash:
            current = {"line": number}
            entries.append(current)
        elif current is None:
            errors.append(f"line {number}: '{key}' outside a '- ' entry")
            continue
        if key not in ("wrong", "right", "page", "source"):
            errors.append(f"line {number}: unknown key '{key}' (want wrong, right, page, source)")
            continue
        if key in current:
            errors.append(f"line {number}: '{key}' given twice in the entry of line {current['line']}")
            continue
        parsed, error = _scalar(key, value)
        if error:
            errors.append(f"line {number}: {error}")
        elif key == "page":
            if not re.fullmatch(r"\d+", parsed) or int(parsed) < 1:
                errors.append(f"line {number}: page must be a PDF page index, an integer >= 1")
            else:
                current[key] = int(parsed)
        elif key == "source":
            if parsed not in SOURCES:
                errors.append(f"line {number}: source must be one of {', '.join(SOURCES)}")
            else:
                current[key] = parsed
        else:
            current[key] = parsed
    for entry in entries:
        entry.setdefault("source", "main")
        missing = [k for k in ("wrong", "right", "page") if k not in entry]
        if missing:
            errors.append(f"entry of line {entry['line']}: missing {', '.join(missing)}")
        elif not entry["wrong"]:
            errors.append(f"entry of line {entry['line']}: wrong is empty")
        elif entry["wrong"] == entry["right"]:
            errors.append(f"entry of line {entry['line']}: wrong and right are the same")
        elif _PAGE_MARKER.search(entry["right"]):
            errors.append(f"entry of line {entry['line']}: right holds a '<!-- page N -->' line (page markers are generated)")
    return entries, errors


def load_corrections(folder_dir):
    """([entries], [error]) of folder_dir/corrections.yaml; ([], []) when there is none."""
    path = Path(folder_dir) / CORRECTIONS_NAME
    if not path.is_file():
        return [], []
    entries, errors = parse_corrections(path.read_bytes().decode("utf-8"))
    return entries, [f"{path}: {e}" for e in errors]


def of_source(corrections, si=False):
    """The corrections that apply to the main text (si False) or to the SI text (si True)."""
    return [c for c in corrections if (c.get("source", "main") == "si") == si]


def page_span(text, page):
    """(start, end) of the text of PDF page `page` (marker line excluded), or None."""
    marks = list(_PAGE_MARKER.finditer(text))
    for i, m in enumerate(marks):
        if int(m.group(1)) == page:
            return m.end(), marks[i + 1].start() if i + 1 < len(marks) else len(text)
    return None


def apply_corrections(text, corrections):
    """Apply corrections in order to a text with page markers.

    Returns (states, problems): states[0] is the text, states[k] the text after
    k corrections applied, and states[-1] the result. A correction whose wrong
    text is absent from its page, or present more than once, is not applied and
    gives a problem; the others still apply.
    """
    states, problems = [text], []
    for c in corrections:
        label = f"corrections.yaml line {c['line']} ({'SI ' if c.get('source') == 'si' else ''}page {c['page']})"
        shown = repr(c["wrong"] if len(c["wrong"]) <= 60 else c["wrong"][:57] + "...")
        span = page_span(text, c["page"])
        if span is None:
            problems.append(f"{label}: page {c['page']} has no text in the .lite.md; wrong text {shown} not applied")
            continue
        start, end = span
        body = text[start:end]
        count = len(re.findall("(?=" + re.escape(c["wrong"]) + ")", body))
        if count == 0:
            problems.append(f"{label}: wrong text {shown} not found on the page")
        elif count > 1:
            problems.append(f"{label}: wrong text {shown} found {count} times on the page (ambiguous); "
                            "lengthen it with context so it matches once")
        else:
            text = text[:start] + body.replace(c["wrong"], c["right"]) + text[end:]
            states.append(text)
    return states, problems


def corrected_lite(root, folder, local_only=False, si=False):
    """Rebuild a folder's lite text (its SI text when si) and apply its corrections (those of that text).

    Returns (states, problems, warnings): the states and problems of
    apply_corrections (or the corrections.yaml parse errors), and the converter's
    warnings. None when no ocr.json is available.
    """
    source = ocr_json_path(root, folder, local_only, si)
    if source is None:
        return None
    raw, warnings = lite_text(json.loads(source.read_text(encoding="utf-8")), si)
    corrections, errors = load_corrections(Path(root) / PAPERS_DIR / folder)
    if errors:
        return [raw], errors, warnings
    states, problems = apply_corrections(raw, of_source(corrections, si))
    return states, problems, warnings


def diff_summary(old, new, limit=8):
    """A few unified-diff lines of old -> new, plus the counts of changed lines."""
    diff = list(difflib.unified_diff(old.splitlines(), new.splitlines(), "current", "rebuilt", lineterm="", n=0))
    changed = [d for d in diff if d[:1] in "+-" and d[:3] not in ("+++", "---")]
    head = [d[:140] for d in changed[:limit]]
    return f"{len(changed)} changed line(s)", head


def applied_in(old, corrections):
    """The corrections that look already applied to `old` (a .lite.md text).

    One decision per entry, from its own page of `old`: pending when its wrong
    text is still there and its right text is not, applied otherwise. It is a
    guess: rebuild_lite verifies it by rebuilding, so a wrong guess only makes
    the paper report `differs`, never a hand edit accepted.
    """
    done = []
    for c in corrections:
        span = page_span(old, c["page"])
        body = old[span[0]:span[1]] if span else old  # a text without markers: look at all of it
        if not (c["wrong"] in body and not (c["right"] and c["right"] in body)):
            done.append(c)
    return done


def rebuild_lite(root, folder, force=False, si=False):
    """Rebuild one paper's .lite.md (its .si.lite.md when si).

    Returns (status, details): written, unchanged, differs, corrections (a
    correction is unparsable, unmatched or ambiguous), skipped. With force, a
    text that differs is overwritten and the status is `forced` (details: the
    marker-insensitive diff).
    """
    _, mdtrim = _load_converter()
    lite = Path(root) / PAPERS_DIR / folder / lite_name(folder, si)
    rebuilt = corrected_lite(root, folder, si=si)
    if rebuilt is None:
        return "skipped", [f"no assets/{ocr_name(si)}, locally or in the PDF store (pdf_store in env/<MACHINE>/settings.toml)"]
    states, problems, warnings = rebuilt
    if problems:
        return "corrections", problems + warnings
    new = states[-1]
    if si and not lite.is_file():  # a supplement OCR response with no text yet: the first build
        write(lite, new)
        return "written", warnings
    old = lite.read_bytes().decode("utf-8") if lite.is_file() else ""
    # The current text may predate some corrections (entries added to the list,
    # anywhere in it): accept it when it is the raw text with the entries that
    # look applied, applied, and nothing else.
    corrections, _ = load_corrections(Path(root) / PAPERS_DIR / folder)
    corrections = of_source(corrections, si)
    partial = apply_corrections(states[0], applied_in(old, corrections))[0][-1]
    if mdtrim.strip_markers(old) not in (mdtrim.strip_markers(new), mdtrim.strip_markers(partial)):
        count, head = diff_summary(mdtrim.strip_markers(old), mdtrim.strip_markers(new), 40 if force else 8)
        details = [f"text differs apart from page markers and corrections: {count}"] + head + warnings
        if not force:
            return "differs", details + ["use --force to overwrite it with the rebuild"]
        write(lite, new)
        return "forced", details
    if new == old:
        return "unchanged", warnings
    write(lite, new)
    return "written", warnings


def has_si(root, folder):
    """True when the paper has a supplement: an SI text, or an SI OCR response (local or in the store)."""
    return ((Path(root) / PAPERS_DIR / folder / lite_name(folder, True)).is_file()
            or ocr_json_path(root, folder, si=True) is not None)


def lite_main(args):
    root = REPO_ROOT
    force = "--force" in args
    rest = [a for a in args if a not in ("--all", "--force")]
    everything = "--all" in args
    if len(rest) > (1 if everything else 2):
        print(__doc__)
        return 2
    if everything:
        root = Path(rest[0]) if rest else root
        folders = sorted(d.name for d in (root / PAPERS_DIR).iterdir() if (d / "card.md").is_file())
    elif rest:
        target = Path(rest[0])
        folders = [target.name]
        if len(rest) > 1:
            root = Path(rest[1])
        elif target.parent.name == PAPERS_DIR:
            root = target.parent.parent
    else:
        print(__doc__)
        return 2
    counts = {}
    for folder in folders:
        for si in (False, True):
            if si and not has_si(root, folder):
                continue
            status, details = rebuild_lite(root, folder, force, si)
            counts[status] = counts.get(status, 0) + 1
            print(f"{status:9} {folder}{' (SI)' if si else ''}")
            for line in details:
                print(f"          {line}")
    print(", ".join(f"{n} {s}" for s, n in sorted(counts.items())) + f" ({len(folders)} papers)")
    return 1 if counts.get("differs") or counts.get("skipped") or counts.get("corrections") else 0


def main(argv):
    if len(argv) < 2 or argv[1] not in ("index", "bib", "db", "migrate", "lite"):
        print(__doc__)
        return 2
    if argv[1] == "lite":
        return lite_main(argv[2:])
    card_wins = None
    if argv[1] == "bib" and len(argv) > 2 and argv[2] == "--card-wins":
        if len(argv) < 5:
            print("usage: build.py bib --card-wins KEY FIELD[,FIELD...] [ROOT]", file=sys.stderr)
            return 2
        card_wins = (argv[3], [f.strip() for f in argv[4].split(",") if f.strip()])
        argv = argv[:2] + argv[5:]
    root = Path(argv[2]) if len(argv) > 2 else REPO_ROOT
    if argv[1] == "db":
        return db_main(root)
    if argv[1] == "migrate":
        return migrate_main(root)
    if argv[1] == "index":
        write(root / INDEX_NAME, index_text(root))
    else:
        try:
            text = bib_text(root, card_wins)
        except ValueError as e:
            print(e, file=sys.stderr)
            return 2
        write(root / BIB_NAME, text)
    print(f"wrote {INDEX_NAME if argv[1] == 'index' else BIB_NAME}")
    return 0


if __name__ == "__main__":
    sys.exit(main(sys.argv))
