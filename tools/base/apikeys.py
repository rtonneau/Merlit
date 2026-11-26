#!/usr/bin/env python3
"""API keys of outside services: one place that reads, stores and clears them (ADR 0005).

A key is never written to a file of the repository: the machine settings file is tracked
in git (ADR 0002). Each key is looked up in this order:

  1. its environment variable (wins, for CI or a one-off run);
  2. the OS keyring (Windows Credential Manager, macOS Keychain, Secret Service), through
     the `keyring` package (`pip install -r tools/requirements.txt`).

Known keys (name: keyring service / user, environment variable):

    openalex   OpenAlex API key                 openalex / api_key   OPENALEX_API_KEY
    crossref   Crossref Metadata Plus API key   crossref / api_key   CROSSREF_PLUS_TOKEN

`authors.py fetch` sends the OpenAlex key as the `api_key` query parameter. Every Crossref
request goes through `crossref.py`, which sends the Metadata Plus key as the header
`crossref-api-key: Bearer <key>`. Both keys are optional: without the Crossref key, Crossref is
reached through the free Polite pool (a Contact e-mail, `crossref.py`) or the Public pool.

Usage:
    python tools/base/apikeys.py status [--json]   which keys are set, and where from (never the value)
    python tools/base/apikeys.py set <name>        store a key in the keyring; the value is read from
                                                   stdin (a hidden prompt on a terminal), never argv
    python tools/base/apikeys.py clear <name>      remove a key from the keyring

The Dashboard Settings view runs these commands. Exit 1 on an ApiKeyError, 2 on a usage error.
"""

import argparse
import getpass
import json
import os
import sys

USERNAME = "api_key"
KEYS = {
    "openalex": {"label": "OpenAlex API key", "service": "openalex", "env": "OPENALEX_API_KEY"},
    "crossref": {"label": "Crossref Metadata Plus API key", "service": "crossref", "env": "CROSSREF_PLUS_TOKEN"},
}
MASK = "***"


class ApiKeyError(Exception):
    pass


def _keyring():
    """The `keyring` module, or None when it is not installed (tests replace this function)."""
    try:
        import keyring
        return keyring
    except Exception:
        return None


def _spec(name):
    if name not in KEYS:
        raise ApiKeyError(f"unknown API key {name!r}: expected one of {', '.join(KEYS)}")
    return KEYS[name]


def _from_keyring(spec):
    kr = _keyring()
    if kr is None:
        return ""
    try:
        return (kr.get_password(spec["service"], USERNAME) or "").strip()
    except Exception:  # no backend, locked keyring: treated as absent
        return ""


def lookup(name):
    """(value, source) of a key: source is "env", "keyring" or None (value "")."""
    spec = _spec(name)
    value = os.environ.get(spec["env"], "").strip()
    if value:
        return value, "env"
    value = _from_keyring(spec)
    return (value, "keyring") if value else ("", None)


def get(name):
    """The key, or "" when it is not set. Never raises for a known name."""
    return lookup(name)[0]


def status():
    """{name: {"label", "env", "set", "source"}} for every known key; never holds a value."""
    out = {}
    for name, spec in KEYS.items():
        value, source = lookup(name)
        out[name] = {"label": spec["label"], "env": spec["env"], "set": bool(value), "source": source}
    return out


def _require_keyring():
    kr = _keyring()
    if kr is None:
        raise ApiKeyError("the `keyring` package is not installed: pip install -r tools/requirements.txt")
    return kr


def store(name, value):
    """Store a key in the OS keyring."""
    spec = _spec(name)
    value = (value or "").strip()
    if not value:
        raise ApiKeyError(f"empty value for {spec['label']}")
    if any(c.isspace() for c in value):
        raise ApiKeyError(f"{spec['label']} must not contain white space")
    kr = _require_keyring()
    try:
        kr.set_password(spec["service"], USERNAME, value)
    except Exception as e:
        raise ApiKeyError(f"cannot store {spec['label']} in the OS keyring: {type(e).__name__}") from None


def clear(name):
    """Remove a key from the OS keyring (no error when it is not there)."""
    spec = _spec(name)
    kr = _require_keyring()
    try:
        if kr.get_password(spec["service"], USERNAME) is not None:
            kr.delete_password(spec["service"], USERNAME)
    except Exception as e:
        raise ApiKeyError(f"cannot remove {spec['label']} from the OS keyring: {type(e).__name__}") from None


def redact(text, extra=()):
    """text with every currently set key value (and each of `extra`) replaced by ***."""
    text = str(text)
    values = [get(name) for name in KEYS] + [str(v).strip() for v in extra]
    for value in sorted({v for v in values if v}, key=len, reverse=True):
        text = text.replace(value, MASK)
    return text


def _read_value(stream):
    if stream.isatty():
        return getpass.getpass("Key (hidden): ")
    return stream.read()


def main(argv=None, stdin=None):
    parser = argparse.ArgumentParser(description="API keys of outside services (OS keyring).")
    sub = parser.add_subparsers(dest="command", required=True)
    p_status = sub.add_parser("status", help="which keys are set (never the value)")
    p_status.add_argument("--json", action="store_true")
    p_set = sub.add_parser("set", help="store a key; the value is read from stdin")
    p_set.add_argument("name", choices=list(KEYS))
    p_clear = sub.add_parser("clear", help="remove a key from the keyring")
    p_clear.add_argument("name", choices=list(KEYS))
    args = parser.parse_args(argv)
    try:
        if args.command == "set":
            store(args.name, _read_value(stdin or sys.stdin))
        elif args.command == "clear":
            clear(args.name)
        st = status()
        if args.command == "status" and args.json:
            print(json.dumps(st, ensure_ascii=False))
        elif args.command == "status":
            for name, s in st.items():
                where = f"set ({s['source']})" if s["set"] else "not set"
                print(f"{name:<10} {s['label']:<32} {where}")
        else:
            print(json.dumps(st[args.name], ensure_ascii=False))
    except ApiKeyError as e:
        print(f"error: {e}", file=sys.stderr)
        return 1
    return 0


if __name__ == "__main__":
    sys.exit(main())
