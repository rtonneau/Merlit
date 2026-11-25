#!/usr/bin/env python3
"""Parse and validate the records.yaml files of the LiterArthur base (schema v2).

Usage: python tools/base/records.py FILE...   (parse and validate; check.py does the same for the base)

A paper may carry `papers/<folder>/records.yaml` next to its card.md: the numbers the paper
reports, as structured records, each anchored to a PDF page. This module is stdlib-only (no
PyYAML): records.yaml is a strict YAML subset, read by `parse_records`, checked by
`validate_records`. check.py runs both on every papers/*/records.yaml.

Layout of a file (comments with `#`, blank lines are free):

    schema_version: 2
    records:
      - id: Chappuis_2024#rate-1
        type: rate
        page: 5                                  # PDF page index, as in <!-- page N -->
        source: main                             # optional: main (default) | si
        reaction: "e-aq + O2 -> O2.-"
        k: {value: 1.9e10, unit: "M-1 s-1"}
        o2: {value: 21, unit: "%"}               # optional condition
        verified: {date: 2026-11-24, page: 5}    # optional
        note: "measured at 25 C"                 # optional

`records: []` is a valid empty list. Every record is one `- ` item whose `key: value` lines
follow at any deeper indent; nothing nests deeper than one flow map, `{value: 2, unit: Gy}`.
A value is a number, a plain, 'single-quoted' or "double-quoted" string, or a one-level flow
map of those. In double quotes a backslash starts an escape ("\\n", "\\u00b5"), so write
backslashes and LaTeX in single quotes, where a quote is doubled (''). Quote any text that
starts with one of `|>[{&*!%@` or a backtick, holds `: ` or ` #`, or would read as a number (a
unit "1"). Anything else (block maps, anchors, multi-line strings, tabs) is an error with its
line number.

Schema v2 (v1 files are refused: run `python tools/base/build.py migrate`)
---------
Top level: `schema_version: 2` (required, an integer) and `records:` (required, a list).

Common fields of a record:
    id        required. `<Key>#<type>-<N>`: Key is the card key of the paper, type one of the
              five types, N a positive integer without leading zeros ("Chappuis_2024#rate-3").
              N counts per paper and per type. An ID is never reused: a retired record keeps
              its number and a new record takes the next one, because syntheses and other
              papers cite IDs. (check.py sees only the current file, so it cannot enforce
              this; it only rejects a duplicate ID inside one file.)
    type      required. rate | gvalue | beam | amount | finding. Must match the type inside the id.
    page      required. PDF page index (integer >= 1, as in the page markers) that holds the
              value; check.py requires a `<!-- page N -->` marker with that N in the .lite.md
              (in the SI text when `source` is si).
    source    optional. `main` (default: the paper's main PDF) or `si` (the paper's supplement,
              whose page markers `page` and `verified.page` then refer to).
    figure    optional. `{name: "Fig. 35", file: "fig-35.json"}`: the record is one point read
              off a curve of that figure (digitised). `name` is non-empty text, `file` the name
              of a .json or .csv file (no directory part) in the paper's `digitised/` folder. This module validates
              only the shape; check.py also reads the file (see digitise.py). Put the x value of the point
              in a condition (`dose`, `time`, `dpp`, ...) and the read-off uncertainty in `note`.
    verified  optional. `{date: YYYY-MM-DD, page: N}`: checked against the PDF on that date,
              on PDF page N (also a marker page). Absent = unverified OCR extraction.
    note      optional. Free text (a string), e.g. what a qualifier or range in the paper was.

A quantity is `{value: <number>, unit: <string>}`, in the paper's own units: no conversion, no
qualifier in `value` (put "<" or a range in `note`). A dimensionless unit is written "" for a
ratio and pH for pH. Value and unit are both required.

Fields per type (X = required, o = optional; all quantities are `{value, unit}`):
    rate     X reaction  string `A + B -> C`: species separated by " + ", one " -> ", at
                         least one species on each side (a coefficient stays in the species
                         text: `2 OH -> H2O2`)
             X k         quantity: the rate constant, e.g. {value: 1.9e10, unit: "M-1 s-1"}
    gvalue   X species   string: the species the yield is of
             X g         quantity: the G-value, e.g. {value: 2.7, unit: "molecules/100 eV"}
    beam     X particle  string, e.g. electron, proton
             o energy    quantity
    amount   X species   string: the compound or species measured
             X amount    quantity: how much of it, a mass, concentration or fraction in the
                         paper's unit ("ng", "mg/L", "M", "%"), e.g. a point of a decay curve
    finding  X statement string: the paper's claim, one sentence
Conditions, optional on every type, each a quantity (no other key is accepted):
    dose  dose_rate  dpp  pulse_length  frequency  o2  ph  temperature  time
`dpp` is the dose per pulse, `frequency` the repetition frequency, `time` the time after the
pulse or after the start of irradiation at which the value holds.

Database
--------
`build.py db` turns every records.yaml into `records.sqlite` and `records.sql` at the repository
root (see `build_db` below): one SQL schema, rows sorted by (paper, type, number), no
timestamps, VACUUMed, so two runs give the same bytes. records.sql is the text dump written
by `dump_sql`, a custom ordered writer (sqlite3's iterdump is not guaranteed stable); check.py
compares it, and the content of records.sqlite, with a fresh build.
"""
import datetime
import json
import re
import sqlite3
import sys
from pathlib import Path

SCHEMA_VERSION = 2
RECORDS_NAME = "records.yaml"
TYPES = ("rate", "gvalue", "beam", "amount", "finding")
CONDITIONS = ("dose", "dose_rate", "dpp", "pulse_length", "frequency", "o2", "ph", "temperature", "time")
SOURCES = ("main", "si")
FIGURE_KEYS = ("name", "file")
COMMON_KEYS = ("id", "type", "page", "source", "figure", "verified", "note")
# type -> (required keys, optional keys besides the conditions and the common keys)
FIELDS = {
    "rate": (("reaction", "k"), ()),
    "gvalue": (("species", "g"), ()),
    "beam": (("particle",), ("energy",)),
    "amount": (("species", "amount"), ()),
    "finding": (("statement",), ()),
}
STRING_KEYS = ("reaction", "species", "particle", "statement", "note")
QUANTITY_KEYS = ("k", "g", "energy", "amount") + CONDITIONS
ID_RE = re.compile(r"^([^#\s]+)#([a-z]+)-([1-9]\d*)$")
DATE_RE = re.compile(r"^\d{4}-\d{2}-\d{2}$")

_DOUBLE = re.compile(r'"((?:[^"\\]|\\.)*)"')
_SINGLE = re.compile(r"'((?:[^']|'')*)'")
_INT = re.compile(r"^[-+]?\d+$")
_FLOAT = re.compile(r"^[-+]?(\d+\.\d*|\.\d+|\d+)([eE][-+]?\d+)?$")
_KEY = re.compile(r"[A-Za-z_]\w*")
_REACTION_SIDE = re.compile(r"^\S(.*\S)?$")


def _quoted(text, pos):
    """(string, end) of the quoted string starting at text[pos], or (None, error)."""
    quote = text[pos]
    m = (_DOUBLE if quote == '"' else _SINGLE).match(text, pos)
    if not m:
        return None, f"unterminated {'double' if quote == chr(34) else 'single'}-quoted string"
    body = m.group(1)
    if "\t" in body:
        return None, "literal tab character in the text"
    if quote == "'":
        return body.replace("''", "'"), m.end()
    try:
        return json.loads('"' + body + '"'), m.end()
    except ValueError:
        return None, 'bad escape in the double-quoted string (use \\\\, \\", \\n, \\t, \\uXXXX)'


def _plain(text):
    """(value, error) of a plain scalar: an int, a float or a string."""
    text = text.strip()
    if not text:
        return None, "empty value (write \"\" for an empty text)"
    if text[0] in "|>[{&*!%@`#'\"" or text[0] == "-" and text[1:2] == " ":
        return None, "unsupported YAML syntax; quote the text"
    if ": " in text or text.endswith(":"):
        return None, "': ' inside a plain value; quote the text"
    if "\t" in text:
        return None, "literal tab character in the text"
    if _INT.match(text):
        return int(text), None
    if _FLOAT.match(text):
        return float(text), None
    return text, None


def _scalar(value):
    """(parsed value, error) of a whole `key: value` right-hand side (comment allowed)."""
    value = value.strip()
    if value[:1] in ('"', "'"):
        parsed, end = _quoted(value, 0)
        if parsed is None:
            return None, end
        rest = value[end:].strip()
        if rest and not rest.startswith("#"):
            return None, "trailing text after the quoted string"
        return parsed, None
    if value[:1] == "{":
        return _flow_map(value)
    return _plain(re.sub(r"\s+#.*$", "", value))


def _flow_map(text):
    """(dict, error) of a one-level flow map `{key: scalar, ...}` (a trailing comment is allowed)."""
    i, result = 1, {}
    while True:
        while i < len(text) and text[i] == " ":
            i += 1
        if text[i:i + 1] == "}" and not result:
            i += 1
            break
        m = _KEY.match(text, i)
        if not m:
            return None, f"expected a key in the flow map, got '{text[i:i + 20]}'"
        key = m.group(0)
        i = m.end()
        while text[i:i + 1] == " ":
            i += 1
        if text[i:i + 1] != ":":
            return None, f"expected ':' after '{key}' in the flow map"
        i += 1
        while text[i:i + 1] == " ":
            i += 1
        if key in result:
            return None, f"'{key}' given twice in the flow map"
        if text[i:i + 1] in ('"', "'"):
            parsed, end = _quoted(text, i)
            if parsed is None:
                return None, end
            i = end
        else:
            j = i
            while j < len(text) and text[j] not in ",}":
                j += 1
            if j >= len(text):
                return None, "flow map not closed with '}'"
            parsed, error = _plain(text[i:j])
            if error:
                return None, error
            if isinstance(parsed, dict):
                return None, "flow maps do not nest"
            i = j
        result[key] = parsed
        while text[i:i + 1] == " ":
            i += 1
        if text[i:i + 1] == ",":
            i += 1
            continue
        if text[i:i + 1] == "}":
            i += 1
            break
        return None, "flow map not closed with '}'" if i >= len(text) else f"expected ',' or '}}' in the flow map, got '{text[i:i + 20]}'"
    rest = text[i:].strip()
    if rest and not rest.startswith("#"):
        return None, "trailing text after the flow map"
    return result, None


def parse_records(text):
    """(doc, [error]) of a records.yaml text. doc = {"schema_version": int|None, "records": list|None,
    "lines": {top-level key: line}}; each record is a dict of its keys plus "_line" (its `- ` line)
    and "_keys" ({key: line}). Errors are "line N: ..." strings; a parse error leaves the key out."""
    doc = {"schema_version": None, "records": None, "lines": {}}
    errors, current = [], None
    for number, raw in enumerate(text.splitlines(), 1):
        if "\t" in raw[:len(raw) - len(raw.lstrip())]:
            errors.append(f"line {number}: tab in the indentation")
            continue
        line = raw.rstrip()
        if not line.strip() or line.lstrip().startswith("#"):
            continue
        indent = len(line) - len(line.lstrip())
        body = line.lstrip()
        dash = body.startswith("- ") or body == "-"
        if dash:
            if doc["records"] is None:
                errors.append(f"line {number}: record outside 'records:'")
                current = None
                continue
            current = {"_line": number, "_keys": {}}
            doc["records"].append(current)
            body = body[1:].lstrip()
            if not body:
                continue
        elif indent == 0:
            current = None
        m = re.match(r"^([A-Za-z_]\w*)\s*:(?:\s+(.*)|\s*)$", body)
        if not m:
            errors.append(f"line {number}: expected '<key>: <value>' or '- <key>: <value>', got '{body[:40]}'")
            continue
        key, value = m.group(1), m.group(2) or ""
        if not dash and indent == 0:
            if key in doc["lines"]:
                errors.append(f"line {number}: '{key}' given twice")
                continue
            doc["lines"][key] = number
            if key == "records":
                value = "" if value.startswith("#") else re.sub(r"\s+#.*$", "", value).strip()
                if value == "[]":
                    doc["records"] = []
                elif value:
                    errors.append(f"line {number}: 'records' must be a list of '- ' items (or [])")
                else:
                    doc["records"] = []
            elif key == "schema_version":
                parsed, error = _scalar(value) if value else (None, "missing value")
                if error:
                    errors.append(f"line {number}: schema_version: {error}")
                elif not isinstance(parsed, int):
                    errors.append(f"line {number}: schema_version must be an integer")
                else:
                    doc["schema_version"] = parsed
            else:
                errors.append(f"line {number}: unknown top-level key '{key}' (want schema_version, records)")
            continue
        if current is None:
            errors.append(f"line {number}: '{key}' outside a '- ' record")
            continue
        if key in current["_keys"]:
            errors.append(f"line {number}: '{key}' given twice in the record of line {current['_line']}")
            continue
        current["_keys"][key] = number
        parsed, error = _scalar(value) if value else (None, "missing value (block maps are not supported; use a flow map {a: 1, b: 2})")
        if error:
            errors.append(f"line {number}: {key}: {error}")
            del current["_keys"][key]
        else:
            current[key] = parsed
    return doc, errors


def load_records(folder_dir):
    """(doc, [error]) of folder_dir/records.yaml; (None, []) when there is none."""
    path = Path(folder_dir) / RECORDS_NAME
    if not path.is_file():
        return None, []
    doc, errors = parse_records(path.read_bytes().decode("utf-8"))
    return doc, [f"{path}: {e}" for e in errors]


def _is_number(v):
    return isinstance(v, (int, float)) and not isinstance(v, bool)


def _quantity_error(v):
    if not isinstance(v, dict):
        return "must be a quantity {value: <number>, unit: <text>}"
    extra = sorted(set(v) - {"value", "unit"})
    if extra:
        return f"unknown quantity key '{extra[0]}' (want value, unit)"
    if "value" not in v or "unit" not in v:
        return "a quantity needs both value and unit"
    if not _is_number(v["value"]):
        return "value must be a number (put a qualifier or a range in note)"
    if v["value"] != v["value"] or v["value"] in (float("inf"), float("-inf")):
        return "value must be finite"
    if not isinstance(v["unit"], str):
        return 'unit must be text (quote it, e.g. unit: "1"; write "" for a ratio)'
    return None


def _reaction_error(s):
    if s.count(" -> ") != 1:
        return "reaction must be 'A + B -> C' (exactly one ' -> ')"
    for side in s.split(" -> "):
        for species in side.split(" + "):
            if not _REACTION_SIDE.match(species) or "+" in species.split():
                return "reaction must be 'A + B -> C' (species joined by ' + ', at least one on each side)"
    return None


def validate_records(doc, key=None, pages=None, si_pages=None):
    """[error] for a parsed records.yaml (see parse_records). `key` is the paper's card key (record
    IDs must start with it; None skips that check); `pages` the set of page-marker numbers of its
    .lite.md and `si_pages` those of its SI text, used for `source: si` records (None skips the
    page check). Every error starts with "line N: "."""
    errors = []
    lines = doc["lines"]
    version = doc["schema_version"]
    if "schema_version" not in lines:
        errors.append(f"line 1: missing 'schema_version' (want schema_version: {SCHEMA_VERSION})")
    elif version is not None and version != SCHEMA_VERSION:
        hint = "run `python tools/base/build.py migrate`" if version < SCHEMA_VERSION else "update the tools"
        errors.append(f"line {lines['schema_version']}: unsupported schema_version {version} "
                      f"(this tool reads only {SCHEMA_VERSION}; {hint})")
    if doc["records"] is None:
        errors.append("line 1: missing 'records:' list (write 'records: []' for none)")
        return errors
    seen = {}
    for rec in doc["records"]:
        errors.extend(_record_errors(rec, key, pages, si_pages, seen))
    return errors


def _page_error(value, what, pages, text=None):
    if isinstance(value, bool) or not isinstance(value, int) or value < 1:
        return f"{what} must be a PDF page index, an integer >= 1"
    if pages is not None and value not in pages:
        return f"{what} {value} has no '<!-- page {value} -->' marker in the {text or '.lite.md'}"
    return None


def _figure_error(v):
    if not isinstance(v, dict) or set(v) != set(FIGURE_KEYS):
        return 'figure must be {name: "Fig. 35", file: "fig-35.json"}'
    if not isinstance(v["name"], str) or not v["name"].strip():
        return "figure name must be non-empty text"
    f = v["file"]
    if (not isinstance(f, str) or not f.endswith((".json", ".csv")) or f.startswith(".")
            or "/" in f or "\\" in f):
        return "figure file must be the name of a .json or .csv file in digitised/ (no directory part)"
    return None


def _record_errors(rec, key, pages, si_pages, seen):
    keys = rec["_keys"]
    at = rec["_line"]
    out = []

    def err(k, message):
        out.append(f"line {keys.get(k, at)}: {message}")

    kind = rec.get("type")
    if "type" not in keys:
        err("type", "missing 'type' (want " + ", ".join(TYPES) + ")")
    elif kind not in TYPES:
        err("type", f"unknown type '{kind}' (want {', '.join(TYPES)})")
        kind = None
    ident = rec.get("id")
    if "id" not in keys:
        err("id", "missing 'id' (want <Key>#<type>-<N>)")
    elif not isinstance(ident, str) or not ID_RE.match(ident):
        err("id", f"bad id '{ident}' (want <Key>#<type>-<N>, N a positive integer without leading zeros)")
    else:
        id_key, id_type, _ = ID_RE.match(ident).groups()
        if key is not None and id_key != key:
            err("id", f"id '{ident}' does not start with the card key '{key}'")
        if kind is not None and id_type != kind:
            err("id", f"id '{ident}' says type '{id_type}', the record says '{kind}'")
        if ident in seen:
            err("id", f"duplicate id '{ident}' (first on line {seen[ident]})")
        else:
            seen[ident] = keys["id"]
    source = rec.get("source", "main")
    if "source" in keys and source not in SOURCES:
        err("source", f"unknown source '{source}' (want {', '.join(SOURCES)})")
        source = "main"
    if "figure" in keys:
        message = _figure_error(rec["figure"])
        if message:
            err("figure", message)
    marker_pages = si_pages if source == "si" else pages
    marker_text = "SI text" if source == "si" else None
    if "page" not in keys:
        err("page", "missing 'page' (the PDF page index of the value)")
    else:
        message = _page_error(rec["page"], "page", marker_pages, marker_text)
        if message:
            err("page", message)
    if "verified" in keys:
        v = rec["verified"]
        if not isinstance(v, dict) or set(v) != {"date", "page"}:
            err("verified", "verified must be {date: YYYY-MM-DD, page: N}")
        else:
            date_ok = isinstance(v["date"], str) and DATE_RE.match(v["date"])
            if date_ok:
                try:
                    datetime.date.fromisoformat(v["date"])
                except ValueError:
                    date_ok = False
            if not date_ok:
                err("verified", "verified date must be a real date written YYYY-MM-DD")
            message = _page_error(v["page"], "verified page", marker_pages, marker_text)
            if message:
                err("verified", message)
    required, optional = FIELDS[kind] if kind else ((), ())
    allowed = set(COMMON_KEYS) | set(required) | set(optional) | set(CONDITIONS)
    for k in keys:
        if k not in allowed:
            if kind:
                err(k, f"unknown key '{k}' for a {kind} record (want {', '.join(sorted(allowed - set(COMMON_KEYS)))})")
            else:
                err(k, f"unknown key '{k}'")
    for k in required:
        if k not in keys:
            err(k, f"missing '{k}' (required for a {kind} record)")
    for k in keys:
        if k not in allowed:
            continue
        v = rec[k]
        if k in STRING_KEYS:
            if not isinstance(v, str) or not v.strip():
                err(k, f"{k} must be non-empty text")
            elif k == "reaction" and _reaction_error(v):
                err(k, _reaction_error(v))
        elif k in QUANTITY_KEYS:
            message = _quantity_error(v)
            if message:
                err(k, f"{k}: {message}")
    return out


# ---- canonical writer and migration -----------------------------------------

def _number_text(v):
    return repr(v) if isinstance(v, float) else str(v)


def _value_text(v, key=None):
    """The canonical text of a parsed value: numbers as written by Python, strings in double quotes
    (a verified date bare), a flow map `{a: 1, b: "x"}` with its keys in the stored order."""
    if isinstance(v, dict):
        return "{" + ", ".join(f"{k}: {_value_text(x, k)}" for k, x in v.items()) + "}"
    if isinstance(v, bool):
        raise ValueError("a boolean has no records.yaml form")
    if isinstance(v, (int, float)):
        return _number_text(v)
    if key == "date" and isinstance(v, str) and DATE_RE.match(v):
        return v
    text = json.dumps(v, ensure_ascii=False)
    # str.splitlines() breaks on these, so the parser would split the string: escape them.
    for ch in ("\u0085", "\u2028", "\u2029"):
        text = text.replace(ch, "\\u%04x" % ord(ch))
    return text


def _record_key_order(rec):
    known = ["id", "type", "page", "source", "figure"]
    kind = rec.get("type")
    if kind in FIELDS:
        required, optional = FIELDS[kind]
        known += [k for k in required + optional]
    known += list(CONDITIONS) + ["verified", "note"]
    first = [k for k in known if k in rec]
    return first + sorted(k for k in rec if k not in known and not k.startswith("_"))


def plain_doc(doc):
    """A copy of a parsed doc without the parser's bookkeeping (`lines`, `_line`, `_keys`)."""
    return {"schema_version": doc["schema_version"],
            "records": [{k: v for k, v in rec.items() if not k.startswith("_")} for rec in doc["records"]]}


def dump_records(doc):
    """The canonical text of a records.yaml: `schema_version`, `records:`, each record's keys in
    the fixed order (id, type, page, source, figure, the type's fields, conditions, verified, note;
    any other key last, sorted), strings double-quoted, no comments and no blank lines. Records keep their order.
    parse_records(dump_records(d)) holds the same data, and dumping that again gives the same text.
    A migration rewrites files through this function, so the comments of a file are lost."""
    out = [f"schema_version: {doc['schema_version']}\n"]
    if not doc["records"]:
        out.append("records: []\n")
        return "".join(out)
    out.append("records:\n")
    for rec in doc["records"]:
        if not _record_key_order(rec):
            raise ValueError("an empty record has no records.yaml form")
        for i, k in enumerate(_record_key_order(rec)):
            value = rec[k]
            if k == "figure" and isinstance(value, dict):
                value = {x: value[x] for x in FIGURE_KEYS if x in value} | {x: y for x, y in value.items() if x not in FIGURE_KEYS}
            out.append(f"{'  - ' if i == 0 else '    '}{k}: {_value_text(value)}\n")
    return "".join(out)


def _migrate_1_to_2(doc):
    """v1 -> v2: v2 only adds the optional `source` and `figure` fields, so the records are unchanged
    (a record without `source` is a main-PDF record); the file is rewritten canonically."""
    return doc


# version -> step turning a plain doc of that version into one of the next (it returns the doc; the
# runner sets schema_version). Tests pass their own registry.
MIGRATIONS = {1: _migrate_1_to_2}


def migrate_doc(doc, target=SCHEMA_VERSION, registry=None):
    """(plain doc at version `target`, [versions passed through]); ValueError when the doc is newer
    than target or a step is missing. `doc` is a parsed doc with a schema_version."""
    registry = MIGRATIONS if registry is None else registry
    doc = plain_doc(doc)
    version = doc["schema_version"]
    if version is None or version > target:
        raise ValueError(f"schema_version {version} cannot be migrated to {target}")
    passed = []
    while doc["schema_version"] < target:
        step = registry.get(doc["schema_version"])
        if step is None:
            raise ValueError(f"no migration from schema_version {doc['schema_version']}")
        passed.append(doc["schema_version"])
        doc = step(doc)
        doc["schema_version"] = passed[-1] + 1
    return doc, passed


# ---- SQLite database --------------------------------------------------------

DB_SQL_NAME = "records.sql"
DB_NAME = "records.sqlite"
DB_HEADER = (
    "-- Generated by `python tools/base/build.py db` from the papers' records.yaml; do not edit by hand.\n"
    "-- Rows are sorted by paper, type, number (authors by name; paper_authors by paper, position); no timestamps. Values are in the paper's own units.\n"
)
_TYPE_LIST = ", ".join(repr(t) for t in TYPES)
_SOURCE_LIST = ", ".join(repr(t) for t in SOURCES)
DB_SCHEMA = f"""\
PRAGMA user_version = {SCHEMA_VERSION};
CREATE TABLE records (
  id TEXT PRIMARY KEY,
  paper TEXT NOT NULL,
  type TEXT NOT NULL CHECK (type IN ({_TYPE_LIST})),
  num INTEGER NOT NULL,
  page INTEGER NOT NULL,
  source TEXT NOT NULL CHECK (source IN ({_SOURCE_LIST})),
  figure_name TEXT,
  figure_file TEXT,
  reaction TEXT,
  species TEXT,
  particle TEXT,
  statement TEXT,
  verified_date TEXT,
  verified_page INTEGER,
  note TEXT
);
CREATE TABLE quantities (
  record_id TEXT NOT NULL REFERENCES records(id),
  name TEXT NOT NULL,
  value REAL NOT NULL,
  unit TEXT NOT NULL,
  PRIMARY KEY (record_id, name)
);
CREATE TABLE conditions (
  record_id TEXT NOT NULL REFERENCES records(id),
  name TEXT NOT NULL,
  value REAL NOT NULL,
  unit TEXT NOT NULL,
  PRIMARY KEY (record_id, name)
);
CREATE TABLE authors (
  name TEXT PRIMARY KEY,
  full_name TEXT,
  orcid TEXT,
  affiliation TEXT,
  email TEXT
);
CREATE TABLE paper_authors (
  paper TEXT NOT NULL,
  author TEXT NOT NULL REFERENCES authors(name),
  position INTEGER NOT NULL,
  PRIMARY KEY (paper, position)
);
"""
RECORD_COLUMNS = ("id", "paper", "type", "num", "page", "source", "figure_name", "figure_file", "reaction", "species", "particle", "statement",
                  "verified_date", "verified_page", "note")
CHILD_COLUMNS = ("record_id", "name", "value", "unit")
CHILD_TABLES = (("quantities", ("k", "g", "energy", "amount")), ("conditions", CONDITIONS))
_ORDER = "r.paper, r.type, r.num"


def _record_rows(docs):
    """[(record row, {table: [child row]})] of the validated records of docs = [(paper key, doc)],
    sorted by (paper, type, number)."""
    out = []
    for paper, doc in docs:
        for rec in doc["records"]:
            _, kind, num = ID_RE.match(rec["id"]).groups()
            verified = rec.get("verified") or {}
            figure = rec.get("figure") or {}
            row = (rec["id"], paper, kind, int(num), rec["page"], rec.get("source", "main"), figure.get("name"),
                   figure.get("file"), rec.get("reaction"), rec.get("species"),
                   rec.get("particle"), rec.get("statement"), verified.get("date"), verified.get("page"),
                   rec.get("note"))
            children = {table: [(rec["id"], k, float(rec[k]["value"]), rec[k]["unit"]) for k in sorted(names) if k in rec]
                        for table, names in CHILD_TABLES}
            out.append((row, children))
    out.sort(key=lambda item: (item[0][1], item[0][2], item[0][3]))
    return out


AUTHOR_COLUMNS = ("name", "full_name", "orcid", "affiliation", "email")


def build_db(docs, authors=(), details=None):
    """An in-memory, VACUUMed sqlite3 connection holding the records of docs = [(paper key, doc)]
    (each doc parsed and valid) and the authors of authors = [(paper key, [(name, full name or None)])],
    names in card order. Rows go in sorted order, so the file is the same for the same input.
    An author whose full name differs between papers keeps the longest, then the alphabetically first.
    details = {name: {field: text}} (authors.toml, see authors.py) adds orcid, affiliation and email to the
    authors table, and its full_name overrides the derived one; a name no card lists gets no row."""
    conn = sqlite3.connect(":memory:")
    conn.execute("PRAGMA page_size = 4096")
    conn.executescript(DB_SCHEMA)
    for row, children in _record_rows(docs):
        conn.execute(f"INSERT INTO records VALUES ({', '.join('?' * len(row))})", row)
        for table, rows in children.items():
            conn.executemany(f"INSERT INTO {table} VALUES (?, ?, ?, ?)", rows)
    full = {}
    for _, names in authors:
        for name, full_name in names:
            if full_name and (name not in full or (-len(full_name), full_name) < (-len(full[name]), full[name])):
                full[name] = full_name
    for _, names in authors:
        for name, _ in names:
            full.setdefault(name, None)
    details = details or {}
    conn.executemany("INSERT INTO authors VALUES (?, ?, ?, ?, ?)",
                     [(name, details.get(name, {}).get("full_name") or derived, details.get(name, {}).get("orcid"),
                       details.get(name, {}).get("affiliation"), details.get(name, {}).get("email"))
                      for name, derived in sorted(full.items())])
    conn.executemany("INSERT INTO paper_authors VALUES (?, ?, ?)",
                     sorted((paper, name, i) for paper, names in authors for i, (name, _) in enumerate(names, 1)))
    conn.commit()
    conn.execute("VACUUM")
    return conn


def db_bytes(conn):
    """The database file of an in-memory connection, as bytes (the content of records.sqlite)."""
    return conn.serialize()


def _literal(value):
    if value is None:
        return "NULL"
    if isinstance(value, float):
        return repr(value)
    if isinstance(value, int):
        return str(value)
    return "'" + value.replace("'", "''") + "'"


def dump_sql(conn):
    """The text of records.sql: header, schema, then every row as an INSERT, read in a fixed order
    (paper, type, number, then name; then authors, paper_authors) whatever the order in the file."""
    out = [DB_HEADER, "\n", DB_SCHEMA, "\nBEGIN;\n"]
    queries = [("records", RECORD_COLUMNS, f"SELECT {', '.join('r.' + c for c in RECORD_COLUMNS)} FROM records r ORDER BY {_ORDER}")]
    for table, _ in CHILD_TABLES:
        queries.append((table, CHILD_COLUMNS, f"SELECT {', '.join('c.' + c for c in CHILD_COLUMNS)} FROM {table} c "
                                              f"JOIN records r ON r.id = c.record_id ORDER BY {_ORDER}, c.name"))
    queries += [("authors", AUTHOR_COLUMNS, f"SELECT {', '.join(AUTHOR_COLUMNS)} FROM authors ORDER BY name"),
                ("paper_authors", ("paper", "author", "position"),
                 "SELECT paper, author, position FROM paper_authors ORDER BY paper, position")]
    for table, columns, query in queries:
        for row in conn.execute(query):
            out.append(f"INSERT INTO {table} ({', '.join(columns)}) VALUES ({', '.join(_literal(v) for v in row)});\n")
    out.append("COMMIT;\n")
    return "".join(out)


def sqlite_dump(data):
    """(records.sql text, None) of the bytes of a records.sqlite, or (None, error) when it is not a
    database this schema reads."""
    conn = sqlite3.connect(":memory:")
    try:
        conn.deserialize(data)
        return dump_sql(conn), None
    except sqlite3.Error as e:
        return None, f"not a readable records database ({e})"
    finally:
        conn.close()


def main(argv):
    status = 0
    for name in argv[1:]:
        doc, errors = parse_records(Path(name).read_bytes().decode("utf-8"))
        if not errors:
            errors = validate_records(doc)
        for e in errors:
            print(f"ERROR {name}: {e}")
        status = status or int(bool(errors))
    return status


if __name__ == "__main__":
    sys.exit(main(sys.argv))
