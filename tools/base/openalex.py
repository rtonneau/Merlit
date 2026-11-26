#!/usr/bin/env python3
"""OpenAlex connection test: is the OpenAlex API key set, and does OpenAlex accept it?

The key is apikeys.py `openalex` (the OPENALEX_API_KEY environment variable, else the OS keyring;
ADR 0005), sent as the `api_key` query parameter, as `authors.py fetch` does. `test` sends one
uncached GET, never retried:

    key set     GET https://api.openalex.org/rate-limit?api_key=<key>: 200 is `accepted`, with the
                key's daily budget, what is left of it and when it resets; 401 is `rejected`.
    no key      GET https://api.openalex.org/works?per-page=1&select=id (the rate-limit endpoint needs
                a key): 200 is `no_key`, with the free daily budget OpenAlex shares among every
                unauthenticated client of this IP address (X-RateLimit-Limit-USD and
                X-RateLimit-Remaining-USD headers).
    otherwise   `failed`: another HTTP status (429: today's budget is spent), a network error or an
                answer that is not JSON.

The report is {ok, state, key_set, key_source, status, budget_usd, remaining_usd, resets_at, message};
ok is true only for `accepted`. No message, warning or output holds the key.

Usage:
    python tools/base/openalex.py test [--json]
Exit 0 when the key is accepted, 1 otherwise; with --json the report is always printed and the exit is 0.
"""

import argparse
import json
import sys
import urllib.error
import urllib.parse
import urllib.request
from pathlib import Path

sys.path.insert(0, str(Path(__file__).resolve().parent))
import apikeys  # noqa: E402

API = "https://api.openalex.org"
USER_AGENT = "literarthur/0.1"  # the same generic User-Agent as authors.py fetch
TIMEOUT = 20


def _redact(text, key):
    text = str(text)
    return text.replace(key, apikeys.MASK) if key else text


def _number(value):
    try:
        return float(value)
    except (TypeError, ValueError):
        return None


def _usd(value):
    """'USD 0.9999' style: at most 4 decimals, trailing zeros dropped."""
    return "USD " + f"{value:.4f}".rstrip("0").rstrip(".")


def _budget(remaining, budget):
    if remaining is None or budget is None:
        return ""
    return f": {_usd(remaining)} of {_usd(budget)} left today"


def test(key=None, source=None, opener=None):
    """One request to OpenAlex; the report described in the module docstring.

    key, source: the API key and where it comes from ("env" or "keyring"); default apikeys.lookup.
    opener(request, timeout) -> a response (context manager with .status, .headers, .read()),
    raising urllib.error.HTTPError / URLError like urllib.request.urlopen (the default)."""
    if key is None:
        key, source = apikeys.lookup("openalex")
    opener = opener or urllib.request.urlopen
    report = {"ok": False, "state": "failed", "key_set": bool(key), "key_source": source if key else None,
              "status": None, "budget_usd": None, "remaining_usd": None, "resets_at": None, "message": ""}
    if key:
        url = f"{API}/rate-limit?" + urllib.parse.urlencode({"api_key": key})
    else:
        url = f"{API}/works?" + urllib.parse.urlencode({"per-page": 1, "select": "id"})
    request = urllib.request.Request(url, headers={"User-Agent": USER_AGENT, "Accept": "application/json"})
    try:
        with opener(request, timeout=TIMEOUT) as response:
            report["status"] = getattr(response, "status", None) or 200
            headers = response.headers
            doc = json.loads(response.read().decode("utf-8"))
    except urllib.error.HTTPError as e:
        report["status"] = e.code
        if e.code == 401 and key:
            report["state"] = "rejected"
            report["message"] = ("OpenAlex rejected the API key (HTTP 401): fetches would fail. "
                                 "Replace or clear the key.")
        elif e.code == 429:
            report["message"] = "OpenAlex refused the request (HTTP 429): today's budget is spent."
        else:
            report["message"] = _redact(f"OpenAlex answered HTTP {e.code} {e.reason}", key)
        return report
    except (urllib.error.URLError, OSError, ValueError) as e:
        reason = getattr(e, "reason", None) or e
        report["message"] = _redact(f"cannot reach OpenAlex: {reason}", key)
        return report

    if key:
        limits = doc.get("rate_limit") if isinstance(doc, dict) else None
        if not isinstance(limits, dict):
            report["message"] = "OpenAlex answered but sent no rate_limit object"
            return report
        report["budget_usd"] = _number(limits.get("daily_budget_usd"))
        report["remaining_usd"] = _number(limits.get("daily_remaining_usd"))
        report["resets_at"] = limits.get("resets_at")
        report["ok"] = True
        report["state"] = "accepted"
        resets = f", resets {report['resets_at']}" if report["resets_at"] else ""
        where = "env var " + apikeys.KEYS["openalex"]["env"] if source == "env" else "OS keyring"
        report["message"] = (f"OpenAlex accepted the API key ({where}){_budget(report['remaining_usd'], report['budget_usd'])}"
                             f"{resets}")
    else:
        report["budget_usd"] = _number(headers.get("X-RateLimit-Limit-USD"))
        report["remaining_usd"] = _number(headers.get("X-RateLimit-Remaining-USD"))
        report["state"] = "no_key"
        report["message"] = ("No OpenAlex API key set: requests go unauthenticated and share a free budget with "
                             f"every client of this IP address{_budget(report['remaining_usd'], report['budget_usd'])}. "
                             "Set a key for its own daily budget.")
    return report


def _text(r):
    return ("OK " if r["ok"] else "FAILED ") + r["message"]


def main(argv=None, opener=None):
    parser = argparse.ArgumentParser(description="OpenAlex connection test (is the API key set and accepted?).")
    sub = parser.add_subparsers(dest="command", required=True)
    p = sub.add_parser("test", help="one uncached request; reports whether OpenAlex accepts the API key")
    p.add_argument("--json", action="store_true")
    args = parser.parse_args(argv)
    if hasattr(sys.stdout, "reconfigure"):
        sys.stdout.reconfigure(encoding="utf-8")
    report = test(opener=opener)
    print(json.dumps(report, ensure_ascii=False) if args.json else _text(report))
    return 0 if report["ok"] or args.json else 1


if __name__ == "__main__":
    sys.exit(main())
