#!/usr/bin/env python3
"""Read and validate authors.toml, the author details of the LiterArthur base (ADR 0004); the library
of check.py until it is ported (ticket 22).

The command is `literarthur authors` (crates/cli): `validate` checks the file, `dump` rewrites it in its
canonical layout, `fetch [--author NAME] [--json] [--no-cache]` proposes ORCIDs, affiliations and full
names from OpenAlex and Crossref. The reader, the rules and the writer are the core's
(crates/core/src/authors.rs), shared with the Dashboard Authors view.

`authors.toml` sits at the repository root, next to tags.toml. One table per author, keyed by the
name exactly as the cards write it ("Surname I.", whitespace collapsed to single spaces):

    ["Cui J."]
    full_name = "Cui, Junkui"
    orcid = "0000-0002-1825-0097"
    orcid_source = "crossref"          # crossref | openalex | manual
    affiliation = "University of Example"
    affiliation_source = "openalex"    # crossref | openalex | manual
    email = "j.cui@example.org"

Every field is optional, a string, and an empty string counts as absent. `literarthur build db` copies
full_name (overriding the one derived from library.bib), orcid, affiliation and email into the
`authors` table of records.sql / records.sqlite; the two `*_source` fields stay in this file.
The Dashboard Authors view and `literarthur authors dump` write the file in one layout (entries by name,
fields in FIELDS order), so the same details always give the same bytes.

`load(root)` reads the file (a missing file is an empty dict) and raises ValueError, with the
reason, on malformed TOML, an unknown field or a value of the wrong type. `validate(details,
used_names)` returns (errors, warnings), both lists of messages: errors for a key that is not
normalised, an ORCID that is not dddd-dddd-dddd-dddX or whose last character is not the
ISO 7064 mod 11-2 checksum of the other fifteen digits, a source other than crossref, openalex
or manual, and an e-mail not shaped local@domain.tld; a warning for an entry that no card uses.
"""
import re
import tomllib
from pathlib import Path

AUTHORS_FILE = "authors.toml"
FIELDS = ("full_name", "orcid", "orcid_source", "affiliation", "affiliation_source", "email")
SOURCE_FIELDS = ("orcid_source", "affiliation_source")
SOURCES = ("crossref", "openalex", "manual")
ORCID_RE = re.compile(r"\d{4}-\d{4}-\d{4}-\d{3}[\dX]")
EMAIL_RE = re.compile(r"[^@\s]+@[^@\s]+\.[^@\s]+")


def normalise_name(name):
    """A card author as the database stores it: trimmed, inner whitespace collapsed."""
    return " ".join(str(name).split())


def orcid_checksum(digits15):
    """The ISO 7064 mod 11-2 check character ('0'-'9' or 'X') of the first fifteen digits of an ORCID."""
    total = 0
    for d in digits15:
        total = (total + int(d)) * 2
    result = (12 - total % 11) % 11
    return "X" if result == 10 else str(result)


def orcid_valid(value):
    """True when value is dddd-dddd-dddd-dddX with a correct checksum."""
    if not ORCID_RE.fullmatch(value):
        return False
    digits = value.replace("-", "")
    return orcid_checksum(digits[:15]) == digits[15]


def load(root):
    """{name: {field: text}} of ROOT/authors.toml, without empty fields; {} when the file is missing.
    Raises ValueError (with the reason) on malformed TOML, a value that is not a table, an unknown
    field or a field that is not a string."""
    f = Path(root) / AUTHORS_FILE
    if not f.is_file():
        return {}
    try:
        data = tomllib.loads(f.read_text(encoding="utf-8"))
    except (tomllib.TOMLDecodeError, UnicodeDecodeError) as e:
        raise ValueError(f"{f}: not valid TOML ({e})") from None
    out = {}
    for name, entry in data.items():
        if not isinstance(entry, dict):
            raise ValueError(f"{f}: '{name}' must be a table (write [\"{name}\"])")
        unknown = sorted(set(entry) - set(FIELDS))
        if unknown:
            raise ValueError(f"{f}: '{name}': unknown field(s) {', '.join(unknown)} (allowed: {', '.join(FIELDS)})")
        for field, value in entry.items():
            if not isinstance(value, str):
                raise ValueError(f"{f}: '{name}': {field} must be a string")
        out[name] = {k: v for k, v in entry.items() if v != ""}
    return out


def validate(details, used_names):
    """(errors, warnings) for details = {name: {field: text}}; used_names = the author names of the cards."""
    errors, warnings = [], []
    used = set(used_names)
    for name in sorted(details):
        where = f"{AUTHORS_FILE}: '{name}'"
        entry = details[name]
        if not name or normalise_name(name) != name:
            errors.append(f"{where}: name is not normalised (no leading, trailing or repeated whitespace)")
        orcid = entry.get("orcid")
        if orcid and not ORCID_RE.fullmatch(orcid):
            errors.append(f"{where}: orcid '{orcid}' is not of the form dddd-dddd-dddd-dddX")
        elif orcid and not orcid_valid(orcid):
            errors.append(f"{where}: orcid '{orcid}' has a wrong checksum")
        for field in SOURCE_FIELDS:
            source = entry.get(field)
            if source and source not in SOURCES:
                errors.append(f"{where}: {field} '{source}' is not one of {', '.join(SOURCES)}")
        email = entry.get("email")
        if email and not EMAIL_RE.fullmatch(email):
            errors.append(f"{where}: email '{email}' is not of the form local@domain.tld")
        if name not in used:
            warnings.append(f"{where}: no card lists this author")
    return errors, warnings
