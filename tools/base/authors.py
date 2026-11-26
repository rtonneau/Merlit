#!/usr/bin/env python3
"""Read, validate and write authors.toml, the author details of the LiterArthur base (ADR 0004).

Usage: python tools/base/authors.py [ROOT]   (validate ROOT/authors.toml; prints problems, exit 1 on errors)
       python tools/base/authors.py fetch [--author NAME] [--json] [--no-cache] [--root ROOT]
                                          (propose ORCIDs, affiliations and full names from OpenAlex and Crossref)

`authors.toml` sits at the repository root, next to tags.toml. One table per author, keyed by the
name exactly as the cards write it ("Surname I.", whitespace collapsed to single spaces):

    ["Cui J."]
    full_name = "Cui, Junkui"
    orcid = "0000-0002-1825-0097"
    orcid_source = "crossref"          # crossref | openalex | manual
    affiliation = "University of Example"
    affiliation_source = "openalex"    # crossref | openalex | manual
    email = "j.cui@example.org"

Every field is optional, a string, and an empty string counts as absent. `build.py db` copies
full_name (overriding the one derived from library.bib), orcid, affiliation and email into the
`authors` table of records.sql / records.sqlite; the two `*_source` fields stay in this file.
The Dashboard Authors view and agents write the file through `dump`, which fixes the order
(entries by name, fields in FIELDS order) so the same details always give the same bytes.

`load(root)` reads the file (a missing file is an empty dict) and raises ValueError, with the
reason, on malformed TOML, an unknown field or a value of the wrong type. `validate(details,
used_names)` returns (errors, warnings), both lists of messages: errors for a key that is not
normalised, an ORCID that is not dddd-dddd-dddd-dddX or whose last character is not the
ISO 7064 mod 11-2 checksum of the other fifteen digits, a source other than crossref, openalex
or manual, and an e-mail not shaped local@domain.tld; a warning for an entry that no card uses.

`fetch` reads the cards and authors.toml, asks OpenAlex and Crossref about each card DOI (sending only the
DOI, a User-Agent, the OpenAlex API key and the Crossref access below) and prints what it would change; it
never writes a file. See `fetch_details`. The OpenAlex API key is optional and comes from `apikeys.py`
(ADR 0005: OS keyring, or the OPENALEX_API_KEY environment variable; set it with
`python tools/base/apikeys.py set openalex` or in the Dashboard Settings view) and is sent as the `api_key`
query parameter; without it fetch prints a warning on stderr and OpenAlex is asked unauthenticated.
Crossref is asked through `crossref.py`, the shared client: its pool is Metadata Plus with the Crossref API
key, else the free Polite pool with a Contact e-mail (`crossref_mailto` in the machine settings, or
CROSSREF_MAILTO), else Public, in which case fetch prints one note suggesting a Contact e-mail. Crossref
answers are cached 30 days (`--no-cache` asks again). No key value appears in the output: error messages
are redacted.
"""
import json
import re
import sys
import tomllib
import unicodedata
import urllib.parse
import urllib.request
from pathlib import Path

AUTHORS_FILE = "authors.toml"
FIELDS = ("full_name", "orcid", "orcid_source", "affiliation", "affiliation_source", "email")
SOURCE_FIELDS = ("orcid_source", "affiliation_source")
SOURCES = ("crossref", "openalex", "manual")
HEADER = (
    '# Author details: one ["Surname I."] table per author, the name as the cards write it.\n'
    "# Fields (all optional): full_name, orcid, orcid_source, affiliation, affiliation_source, email.\n"
    "# *_source is crossref, openalex or manual. Edit here or in the Dashboard Authors view;\n"
    "# `python tools/base/build.py db` copies full_name, orcid, affiliation and email into records.sql.\n"
)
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


def _quote(text):
    """A TOML basic string."""
    return json.dumps(text, ensure_ascii=False).replace("\x7f", "\\u007f")


def dump(details):
    """The text of authors.toml for details = {name: {field: text}}: the header, then the entries sorted by
    name, fields in FIELDS order, empty or missing fields left out. The same details give the same bytes."""
    out = [HEADER]
    for name in sorted(details):
        entry = details[name]
        lines = [f"{field} = {_quote(entry[field])}" for field in FIELDS if entry.get(field)]
        if lines:
            out.append(f"\n[{_quote(name)}]\n" + "\n".join(lines) + "\n")
    return "".join(out)


# ---- fetch: proposals from OpenAlex and Crossref -------------------------------

OPENALEX_URL = "https://api.openalex.org/works/doi:"
USER_AGENT = "literarthur/0.1"  # OpenAlex only: Crossref requests go through crossref.py
TIMEOUT = 20
# same rule as build.card_surname / dashboard authors.rs card_surname
_INITIALS = re.compile(r"^(?:[^\W\d_]\.?(?:-[^\W\d_]\.?)?|(?:[^\W\d_]\.){2,})$")


def http_get_json(url):
    """The JSON document at url (urllib, timeout, generic User-Agent): OpenAlex. Raises on any error."""
    request = urllib.request.Request(url, headers={"User-Agent": USER_AGENT, "Accept": "application/json"})
    with urllib.request.urlopen(request, timeout=TIMEOUT) as response:
        return json.load(response)


def _fold(text):
    """Surname for comparing: diacritics, case, spaces and punctuation ignored (same fold as build.py)."""
    text = unicodedata.normalize("NFKD", text or "")
    return "".join(c for c in text.casefold() if c.isalnum())


def _card_surname(name):
    """'da Silva G.' -> 'da Silva': the card name without its trailing initials."""
    parts = name.split()
    while len(parts) > 1 and _INITIALS.match(parts[-1]):
        parts.pop()
    return " ".join(parts)


def _surname_matches(card_name, api_text):
    """True when the API author text (a family name, or a whole display name) ends with the card's surname."""
    wanted = _fold(_card_surname(card_name))
    return bool(wanted) and _fold(api_text).endswith(wanted)


def match_authors(card_names, api_texts):
    """{card index: api index}: by position when the folded surname agrees, else the one API author whose
    surname matches; a card author with neither is left out."""
    matched = {}
    for i, name in enumerate(card_names):
        if i < len(api_texts) and _surname_matches(name, api_texts[i]):
            matched[i] = i
            continue
        found = [j for j, text in enumerate(api_texts) if _surname_matches(name, text)]
        if len(found) == 1:
            matched[i] = found[0]
    return matched


def bare_orcid(value):
    """'https://orcid.org/0000-0002-1825-0097' -> '0000-0002-1825-0097'; None when absent or not a valid ORCID."""
    if not isinstance(value, str):
        return None
    tail = value.strip().rstrip("/").rsplit("/", 1)[-1].upper()
    return tail if orcid_valid(tail) else None


def _openalex_authors(doc):
    """[{text, orcid, affiliation}] of an OpenAlex work (text = display name; affiliation = 'Institution, CC'
    items joined with '; ', else the raw affiliation strings)."""
    out = []
    for a in (doc or {}).get("authorships") or []:
        author = a.get("author") or {}
        items = []
        for inst in a.get("institutions") or []:
            label = " ".join(str(inst.get("display_name") or "").split())
            if label:
                cc = str(inst.get("country_code") or "").strip()
                item = f"{label}, {cc}" if cc else label
                if item not in items:
                    items.append(item)
        if not items:
            for raw in a.get("raw_affiliation_strings") or []:
                raw = " ".join(str(raw).split())
                if raw and raw not in items:
                    items.append(raw)
        out.append({"text": author.get("display_name") or "", "orcid": bare_orcid(author.get("orcid")),
                    "affiliation": "; ".join(items)})
    return out


def _crossref_authors(doc):
    """[{text, family, given, orcid, affiliation}] of a Crossref work (text = family name)."""
    out = []
    for a in ((doc or {}).get("message") or {}).get("author") or []:
        names = []
        for aff in a.get("affiliation") or []:
            name = " ".join(str(aff.get("name", "")).split())
            if name and name not in names:
                names.append(name)
        out.append({"text": a.get("family") or "", "family": a.get("family") or "", "given": a.get("given") or "",
                    "orcid": bare_orcid(a.get("ORCID")), "affiliation": "; ".join(names)})
    return out


def _full_name(card_name, cr, oa):
    """(text, source) of 'Family, Given' for a matched author: Crossref's family and given, else the OpenAlex
    display name split at the card's surname; None when neither gives a given name (or Crossref's text is garbled)."""
    if cr and cr["family"] and cr["given"] and "�" not in cr["family"] + cr["given"]:
        return f"{cr['family']}, {cr['given']}", "crossref"
    if oa and oa["text"]:
        text = " ".join(oa["text"].split())
        sur = _card_surname(card_name)
        if len(text) > len(sur) and text.casefold().endswith(sur.casefold()):
            given = text[: len(text) - len(sur)].strip()
            if given:
                return f"{text[len(text) - len(sur):]}, {given}", "openalex"
    return None


def _year(fm):
    digits = "".join(c for c in str(fm.get("year", "")) if c.isdigit())
    return int(digits) if digits else 0


def _clean_doi(value):
    doi = re.sub(r"^(?:https?://(?:dx\.)?doi\.org/|doi:)", "", str(value or "").strip(), flags=re.I)
    return "" if doi.startswith("#") else doi


def _api_key(name):
    """The API key `name` from apikeys.py ("" when not set); tests replace this function."""
    sys.path.insert(0, str(Path(__file__).resolve().parent))
    import apikeys
    return apikeys.get(name)


def _crossref_client(root, cache=True):
    """A crossref.Client for `root` (its machine settings and cache); tests replace this function."""
    sys.path.insert(0, str(Path(__file__).resolve().parent))
    import crossref
    return crossref.Client(root, cache=cache)


def _redact(text, secrets):
    for value in sorted({v for v in secrets if v}, key=len, reverse=True):
        text = text.replace(value, "***")
    return text


def _query(call, label, doi, errors, secrets=(), redact=None):
    try:
        return call()
    except Exception as e:  # any network, HTTP or JSON failure is listed, never fatal
        message = f"{label}: {type(e).__name__}: {e}"
        errors.append({"doi": doi, "message": _redact(redact(message) if redact else message, secrets)})
        return None


def fetch_details(root, author=None, getter=http_get_json, keys=None, crossref=None):
    """Proposals for authors.toml from OpenAlex and Crossref, as {"proposals", "conflicts", "errors"}; writes nothing.

    root: the repository root (cards, library.bib, authors.toml). author: restrict to this card name.
    getter(url) -> parsed JSON of an OpenAlex URL, raising on failure (default `http_get_json`; tests inject
    recorded documents). keys(name) -> the API key or "" (default `_api_key`, i.e. apikeys.get): the OpenAlex
    key is appended to its URLs as `?api_key=`. crossref: the client of the Crossref lookups, with a
    `work(doi)` method (default `_crossref_client(root)`, a crossref.Client: Contact e-mail, Metadata Plus
    key, backoff, pacing, cache); error messages never hold a key.
    A card with no DOI is skipped. Card authors are matched to API authors by position (checked by folded
    surname), else by a unique surname match; unmatched ones are skipped.
    proposals: [{name, field, current, proposed, source, paper}] for orcid (Crossref's wins over OpenAlex's),
    affiliation ("Institution, CC", several joined with "; ", from the most recent paper that gives one) and
    full_name (only when authors.toml has none); a value equal to the current one is not proposed; no e-mail.
    conflicts: [{name, orcids: [{orcid, source, papers}]}] when one name has different ORCIDs on different
    papers (such a name gets no ORCID proposal). errors: [{doi, message}] per failed request."""
    sys.path.insert(0, str(Path(__file__).resolve().parent))
    import build
    details = load(root)
    bib_full = {}
    for _key, row in build.card_authors(root):
        for name, full in row:
            if full:
                bib_full.setdefault(name, full)
    wanted = normalise_name(author) if author else None
    keys = keys or _api_key
    oa_key = keys("openalex")
    oa_suffix = "?api_key=" + urllib.parse.quote(oa_key, safe="") if oa_key else ""
    secrets = (oa_key, urllib.parse.quote(oa_key, safe=""))
    cr_client = crossref if crossref is not None else _crossref_client(root)
    cr_redact = getattr(cr_client, "redact", None)
    errors = []
    seen = {}  # name -> [observation, one per paper]
    for fm, _folder in build.load_cards(root):
        names = fm.get("authors") or []
        doi = _clean_doi(fm.get("doi"))
        if not doi or not isinstance(names, list):
            continue
        names = [normalise_name(n) for n in names]
        if wanted is not None and wanted not in names:
            continue
        quoted = urllib.parse.quote(doi, safe="/()")
        oa_doc = _query(lambda: getter(OPENALEX_URL + quoted + oa_suffix), "OpenAlex", doi, errors, secrets)
        cr_doc = _query(lambda: {"message": cr_client.work(doi)}, "Crossref", doi, errors, secrets, cr_redact)
        oa = _openalex_authors(oa_doc)
        cr = _crossref_authors(cr_doc)
        oa_map = match_authors(names, [a["text"] for a in oa])
        cr_map = match_authors(names, [a["text"] for a in cr])
        for i, name in enumerate(names):
            if wanted is not None and name != wanted:
                continue
            o = oa[oa_map[i]] if i in oa_map else None
            c = cr[cr_map[i]] if i in cr_map else None
            if o or c:
                seen.setdefault(name, []).append({"key": str(fm["key"]), "year": _year(fm), "oa": o, "cr": c,
                                                  "full": _full_name(name, c, o)})
    proposals, conflicts = [], []
    for name in sorted(seen):
        obs = sorted(seen[name], key=lambda x: (x["year"], x["key"]), reverse=True)  # most recent first
        entry = details.get(name, {})
        # ORCID: on each paper Crossref's wins; different ORCIDs on different papers are a conflict.
        by_orcid = {}
        for o in obs:
            if o["cr"] and o["cr"]["orcid"]:
                orcid, source = o["cr"]["orcid"], "crossref"
            elif o["oa"] and o["oa"]["orcid"]:
                orcid, source = o["oa"]["orcid"], "openalex"
            else:
                continue
            slot = by_orcid.setdefault(orcid, {"orcid": orcid, "source": source, "papers": []})
            slot["papers"].append(o["key"])
            if source == "crossref":
                slot["source"] = "crossref"
        if len(by_orcid) > 1:
            conflicts.append({"name": name, "orcids": sorted(by_orcid.values(), key=lambda s: s["orcid"])})
        elif by_orcid:
            slot = next(iter(by_orcid.values()))
            if slot["orcid"] != entry.get("orcid"):
                proposals.append({"name": name, "field": "orcid", "current": entry.get("orcid"),
                                  "proposed": slot["orcid"], "source": slot["source"], "paper": slot["papers"][0]})
        # Affiliation: the most recent paper that gives one.
        for o in obs:
            if o["oa"] and o["oa"]["affiliation"]:
                text, source = o["oa"]["affiliation"], "openalex"
            elif o["cr"] and o["cr"]["affiliation"]:
                text, source = o["cr"]["affiliation"], "crossref"
            else:
                continue
            if text != entry.get("affiliation"):
                proposals.append({"name": name, "field": "affiliation", "current": entry.get("affiliation"),
                                  "proposed": text, "source": source, "paper": o["key"]})
            break
        # Full name: only when authors.toml has none (and the bib does not already give this one).
        if not entry.get("full_name"):
            for o in obs:
                if o["full"]:
                    text, source = o["full"]
                    if text != bib_full.get(name):
                        proposals.append({"name": name, "field": "full_name", "current": bib_full.get(name),
                                          "proposed": text, "source": source, "paper": o["key"]})
                    break
    return {"proposals": proposals, "conflicts": conflicts, "errors": errors}


def fetch_text(result):
    """The human-readable form of a fetch_details result."""
    lines = []
    for p in result["proposals"]:
        lines.append(f"{p['name']}: {p['field']} {p['current']!r} -> {p['proposed']!r} ({p['source']}, {p['paper']})")
    for c in result["conflicts"]:
        parts = "; ".join(f"{o['orcid']} ({o['source']}: {', '.join(o['papers'])})" for o in c["orcids"])
        lines.append(f"{c['name']}: CONFLICT {parts}")
    for e in result["errors"]:
        lines.append(f"ERROR {e['doi']}: {e['message']}")
    lines.append(f"{len(result['proposals'])} proposal(s), {len(result['conflicts'])} conflict(s), "
                 f"{len(result['errors'])} error(s)")
    return "\n".join(lines)


OPENALEX_WARNING = ("WARNING no OpenAlex API key: requests go unauthenticated (set one with "
                    "`python tools/base/apikeys.py set openalex` or in the Dashboard Settings view)")
CROSSREF_PUBLIC_NOTE = ("NOTE Crossref is asked through its Public pool: set a Contact e-mail for the free Polite "
                        "pool, no account needed (Dashboard Settings, External services; or `crossref_mailto` in "
                        "the machine settings, or the CROSSREF_MAILTO environment variable)")
FETCH_USAGE = "usage: authors.py fetch [--author NAME] [--json] [--no-cache] [--root ROOT]"


def fetch_main(args, getter=http_get_json, keys=None, crossref_factory=None):
    """`authors.py fetch [--author NAME] [--json] [--no-cache] [--root ROOT]`: print proposals; never writes a
    file. crossref_factory(root, cache=...) builds the Crossref client (default `_crossref_client`)."""
    root, author, as_json, cache = Path(__file__).resolve().parents[2], None, False, True
    it = iter(args)
    for a in it:
        if a == "--json":
            as_json = True
        elif a == "--no-cache":
            cache = False
        elif a in ("--author", "--root"):
            value = next(it, None)
            if value is None:
                print(f"ERROR {a} needs a value")
                return 2
            if a == "--author":
                author = value
            else:
                root = Path(value)
        else:
            print(f"ERROR unknown argument {a}\n{FETCH_USAGE}")
            return 2
    keys = keys or _api_key
    found = {"openalex": keys("openalex")}
    if not found["openalex"]:
        print(OPENALEX_WARNING, file=sys.stderr)
    cr_client = (crossref_factory or _crossref_client)(root, cache=cache)
    if cr_client.mode == "public":  # Polite or Metadata Plus: nothing to say (Plus is never required)
        print(CROSSREF_PUBLIC_NOTE, file=sys.stderr)
    try:
        result = fetch_details(root, author=author, getter=getter, keys=found.get, crossref=cr_client)
    except ValueError as e:
        print(f"ERROR {e}")
        return 1
    if hasattr(sys.stdout, "reconfigure"):
        sys.stdout.reconfigure(encoding="utf-8")
    print(json.dumps(result, ensure_ascii=False, indent=2) if as_json else fetch_text(result))
    return 0


def main(argv):
    if len(argv) > 1 and argv[1] == "fetch":
        return fetch_main(argv[2:])
    root = Path(argv[1]) if len(argv) > 1 else Path(__file__).resolve().parents[2]
    try:
        details = load(root)
    except ValueError as e:
        print(f"ERROR {e}")
        return 1
    errors, warnings = validate(details, details)
    for e in errors:
        print(f"ERROR {e}")
    print(f"{len(details)} author(s), {len(errors)} error(s)")
    return 1 if errors else 0


if __name__ == "__main__":
    sys.exit(main(sys.argv))
