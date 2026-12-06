#!/usr/bin/env python3
"""API keys of outside services, read side, for the Python tools that still need one (ADR 0005).

The command line is `literarthur apikeys status|set|clear` (crates/cli/src/apikeys.rs): it stores,
clears and reports the keys. This module only reads them, for authors.py `fetch` (until tickets
20/22) and crossref.py, the library of authors.py and tools/ocr/mistral-ocr.py (until ticket 23); it
goes with the last of them.

A key is never written to a file of the repository: the machine settings file is tracked in git
(ADR 0002). Each key is looked up in this order:

  1. its environment variable (wins, for CI or a one-off run);
  2. the OS keyring entry `literarthur apikeys set` writes: service `literarthur-<name>`, user `api_key`;
  3. the OS keyring entry this module's former `set` wrote: service `<name>`, user `api_key`.

The keyring is reached through the `keyring` package (`pip install -r tools/requirements.txt`).

Known keys (name: label, environment variable):

    openalex   OpenAlex API key                 OPENALEX_API_KEY
    crossref   Crossref Metadata Plus API key   CROSSREF_PLUS_TOKEN

`authors.py fetch` sends the OpenAlex key as the `api_key` query parameter. Every Crossref
request goes through `crossref.py`, which sends the Metadata Plus key as the header
`crossref-api-key: Bearer <key>`. Both keys are optional.
"""

import os

USERNAME = "api_key"
OWN_PREFIX = "literarthur-"  # the keyring service of `literarthur apikeys set` is OWN_PREFIX + name
KEYS = {
    "openalex": {"label": "OpenAlex API key", "service": "openalex", "env": "OPENALEX_API_KEY"},
    "crossref": {"label": "Crossref Metadata Plus API key", "service": "crossref", "env": "CROSSREF_PLUS_TOKEN"},
}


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
    """The key from the Rust tool's entry, else from the former Python entry; "" when neither holds one."""
    kr = _keyring()
    if kr is None:
        return ""
    for service in (OWN_PREFIX + spec["service"], spec["service"]):
        try:
            value = (kr.get_password(service, USERNAME) or "").strip()
        except Exception:  # no backend, locked keyring: treated as absent
            value = ""
        if value:
            return value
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
