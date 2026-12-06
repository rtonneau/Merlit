#!/usr/bin/env python3
"""Crossref REST API access: the one client every Crossref request of the base goes through.

Crossref serves the same metadata from three pools, which differ only in their rate limits
(https://www.crossref.org/documentation/retrieve-metadata/rest-api/access-and-authentication/):

    plus     Metadata Plus: the Crossref API key (apikeys.py `crossref`: the CROSSREF_PLUS_TOKEN
             environment variable, else the OS keyring; ADR 0005), sent as the header
             `crossref-api-key: Bearer <key>`. Paid and optional.
    polite   a Contact e-mail sent as the `mailto` query parameter. Free, no account.
    public   neither. The supported fallback.

The pool follows from what is set: the key gives plus, else a Contact e-mail gives polite, else
public. The Contact e-mail is the CROSSREF_MAILTO environment variable, else `crossref_mailto` in
the machine settings file (settings.py, ADR 0006). An address not shaped local@domain.tld is
ignored with a warning and the next source is tried. When an address is set, every request
carries `mailto=<address>` (in plus mode too) and the User-Agent `LiterArthur/0.1 (mailto:<address>)`.

`Client.get` sends one GET:
- a 401 while the key is in use prints one warning, drops the key for the rest of the client's
  life and sends the request again without it (polite or public): Metadata Plus is never required;
- a 429 or 503 is retried at most 4 times, after Retry-After seconds (at most 60), else 1, 2, 4,
  8 s; then RateLimited (429) or CrossrefError (503);
- a 404 raises NotFound; any other HTTP, network or decoding failure raises CrossrefError;
- pacing: requests run one at a time (within every pool's concurrency limit), and each waits
  interval / limit after the previous one, from the x-rate-limit-interval and x-rate-limit-limit
  headers of the last response of the same kind (DOI lookup or query); before the first, the
  public limits (5/s for a DOI lookup, 1/s for a query);
- cache: 200 responses are kept 30 days in `.scratch/cache/crossref/` (gitignored), keyed by the
  URL without `mailto` and by the Accept header; `cache=False` bypasses it.
No message, warning or output holds the key, and URLs are shown without `mailto`.

The command line is `literarthur crossref status|test|work|search|bibtex` (crates/cli/src/crossref.rs,
the same pools, pacing, 401 fallback and cache: same key, same file layout). This module stays as the
library of the Python tools that still ask Crossref: authors.py `fetch` (until tickets 20/22) and
tools/ocr/mistral-ocr.py (until ticket 23); it goes with the last of them.
"""

import hashlib
import json
import os
import re
import sys
import time
import urllib.error
import urllib.parse
import urllib.request
from pathlib import Path

sys.path.insert(0, str(Path(__file__).resolve().parent))
import apikeys  # noqa: E402
import settings as settings_mod  # noqa: E402

REPO_ROOT = Path(__file__).resolve().parents[2]
API_ROOT = "https://api.crossref.org"
USER_AGENT = "LiterArthur/0.1"
TIMEOUT = 20
KEY_NAME = "crossref"                 # apikeys.py name of the Metadata Plus API key
KEY_HEADER = "crossref-api-key"       # sent as "Bearer <key>"
MAILTO_ENV = "CROSSREF_MAILTO"
MAILTO_SETTING = "crossref_mailto"
EMAIL_RE = re.compile(r"[^@\s]+@[^@\s]+\.[^@\s]+")  # the same shape as authors.py
MODES = {"plus": "Metadata Plus", "polite": "Polite", "public": "Public"}
CACHE_DIR = Path(".scratch") / "cache" / "crossref"
CACHE_TTL = 30 * 24 * 3600            # seconds
RETRIES = 4                           # after the first try, for a 429 or 503
MAX_WAIT = 60.0                       # seconds, the cap on Retry-After
PUBLIC_RATE = {"single": 5.0, "list": 1.0}  # requests per second before any rate-limit header
MASK = "***"


class CrossrefError(Exception):
    """A failed Crossref request; `status` is the HTTP status, or None for a network failure."""

    def __init__(self, status, message):
        super().__init__(message)
        self.status = status


class NotFound(CrossrefError):
    """HTTP 404: the DOI (or path) is not on Crossref."""


class RateLimited(CrossrefError):
    """HTTP 429 after every retry."""


def _stderr(message):
    print(message, file=sys.stderr)


# ---- access: which pool, from what is set ------------------------------------

class Access:
    """What a client sends: the Metadata Plus key (private) and the Contact e-mail, with their sources."""

    def __init__(self, key="", key_source=None, mailto="", mailto_source=None, warnings=()):
        self._key = key or ""
        self.key_source = key_source if self._key else None
        self.mailto = mailto or ""
        self.mailto_source = mailto_source if self.mailto else None
        self.warnings = list(warnings)

    @property
    def mode(self):
        return "plus" if self._key else "polite" if self.mailto else "public"

    def without_key(self):
        return Access(mailto=self.mailto, mailto_source=self.mailto_source, warnings=self.warnings)

    def __repr__(self):
        return f"Access(mode={self.mode!r}, mailto_source={self.mailto_source!r}, key_source={self.key_source!r})"


def contact_email(root=REPO_ROOT, warn=None, machine=None):
    """(address, source) of the Contact e-mail: CROSSREF_MAILTO ("env"), else `crossref_mailto` of the
    machine settings ("settings"); ("", None) when neither holds a usable address. A malformed value is
    reported to `warn` (without repeating it) and the next source is tried."""
    warn = warn or _stderr
    value = os.environ.get(MAILTO_ENV, "").strip()
    if value:
        if EMAIL_RE.fullmatch(value):
            return value, "env"
        warn(f"WARNING the {MAILTO_ENV} environment variable is not an e-mail address of the form "
             "local@domain.tld: ignored")
    try:
        value = str(settings_mod.load(root, machine).get(MAILTO_SETTING) or "").strip()
    except settings_mod.SettingsError as e:
        warn(f"WARNING {e}: no Contact e-mail from the machine settings")
        value = ""
    if value:
        if EMAIL_RE.fullmatch(value):
            return value, "settings"
        warn(f"WARNING `{MAILTO_SETTING}` in {settings_mod.settings_path(root, machine)} is not an e-mail address "
             "of the form local@domain.tld: ignored")
    return "", None


def access(root=REPO_ROOT, warn=None, machine=None):
    """The Access this machine is set up for: key from apikeys.lookup (environment, then keyring), Contact
    e-mail from contact_email. Warnings go to `warn` (default stderr) and are kept in `.warnings`."""
    notes = []

    def collect(message):
        notes.append(message)
        (warn or _stderr)(message)

    key, key_source = apikeys.lookup(KEY_NAME)
    mailto, mailto_source = contact_email(root, collect, machine)
    return Access(key, key_source, mailto, mailto_source, notes)


# ---- helpers -------------------------------------------------------------------

def clean_doi(value):
    """'https://doi.org/10.1/x' or 'doi:10.1/x' -> '10.1/x' (white space trimmed)."""
    return re.sub(r"^(?:https?://(?:dx\.)?doi\.org/|doi:)", "", str(value or "").strip(), flags=re.I)


def quote_doi(doi):
    return urllib.parse.quote(clean_doi(doi), safe="/()")


def _interval_seconds(text):
    """'1s' -> 1.0, '500ms' -> 0.5, '1m' -> 60.0; None when unreadable."""
    m = re.fullmatch(r"\s*(\d+(?:\.\d+)?)\s*(ms|s|m)?\s*", str(text or ""))
    if not m:
        return None
    return float(m.group(1)) * {"ms": 0.001, "s": 1.0, "m": 60.0, None: 1.0}[m.group(2)]


def _header(headers, name):
    if headers is None:
        return None
    try:
        value = headers.get(name)
    except AttributeError:
        return None
    return str(value).strip() if value is not None else None


def _urlopen(request, timeout):
    return urllib.request.urlopen(request, timeout=timeout)  # looked up at call time (tests replace it)


# ---- the client ----------------------------------------------------------------

class Client:
    """Crossref GETs with the access of this machine (see the module docstring).

    root: the repository (machine settings, cache). config: an Access (default `access(root)`).
    cache: False bypasses the disk cache. opener(request, timeout) -> a response usable in `with`
    (.headers, .read()), raising urllib.error.HTTPError; sleep(seconds), clock() (monotonic) and now()
    (epoch, for the cache) are injectable for tests. warn(message) receives the warnings (default stderr).
    """

    def __init__(self, root=REPO_ROOT, config=None, cache=True, opener=None, sleep=time.sleep,
                 clock=time.monotonic, now=time.time, warn=None):
        self.root = Path(root)
        self.warn = warn or _stderr
        self.config = config if config is not None else access(self.root, self.warn)
        self.cache_dir = self.root / CACHE_DIR if cache else None
        self.opener = opener or _urlopen
        self.sleep, self.clock, self.now = sleep, clock, now
        self.key_rejected = False
        self.last = {}                                  # pool and limits from the last response
        self._intervals = {"single": None, "list": None}  # seconds between requests, from the headers
        self._last_start = None
        self._secrets = {s for s in (self.config._key,) if s}

    @property
    def mode(self):
        return self.config.mode

    # -- request pieces
    def url(self, path, params=None, mailto=True):
        """The full URL of `path` (a path under api.crossref.org, or a full URL) with `params` and,
        when `mailto` and a Contact e-mail is set, `mailto=<address>` (URL-encoded)."""
        url = path if path.startswith(("http://", "https://")) else API_ROOT + path
        query = list((params or {}).items())
        if mailto and self.config.mailto:
            query.append(("mailto", self.config.mailto))
        if query:
            url += ("&" if "?" in url else "?") + urllib.parse.urlencode(query)
        return url

    def headers(self, accept="application/json"):
        mailto = self.config.mailto
        h = {"User-Agent": f"{USER_AGENT} (mailto:{mailto})" if mailto else USER_AGENT, "Accept": accept}
        if self.config._key:
            h[KEY_HEADER] = f"Bearer {self.config._key}"
        return h

    def redact(self, text):
        """text with the key and the Contact e-mail (plain or URL-encoded) replaced by ***."""
        text = str(text)
        values = set(self._secrets)
        if self.config.mailto:
            values |= {self.config.mailto, urllib.parse.quote(self.config.mailto, safe=""),
                       urllib.parse.quote_plus(self.config.mailto)}
        for value in sorted((v for v in values if v), key=len, reverse=True):
            text = text.replace(value, MASK)
        return text

    # -- pacing and retries
    def _pace(self, kind):
        if self._last_start is not None:
            interval = self._intervals.get(kind)
            if interval is None:
                interval = 1.0 / PUBLIC_RATE.get(kind, PUBLIC_RATE["list"])
            wait = self._last_start + interval - self.clock()
            if wait > 0:
                self.sleep(wait)
        self._last_start = self.clock()

    def _note(self, headers, kind):
        """Remember the pool and the limits a response reports; set the pace of `kind` from them."""
        info = {"pool": _header(headers, "x-api-pool"), "rate_limit": _header(headers, "x-rate-limit-limit"),
                "interval": _header(headers, "x-rate-limit-interval"),
                "concurrency": _header(headers, "x-concurrency-limit")}
        if any(info.values()):
            self.last = info
        try:
            limit = float(info["rate_limit"]) if info["rate_limit"] else 0.0
        except ValueError:
            limit = 0.0
        seconds = _interval_seconds(info["interval"])
        if limit > 0 and seconds:
            self._intervals[kind] = seconds / limit

    @staticmethod
    def _backoff(headers, attempt):
        try:
            after = float(_header(headers, "Retry-After") or 0)
        except ValueError:
            after = 0.0
        return min(MAX_WAIT, after) if after > 0 else float(2 ** attempt)  # 1, 2, 4, 8 s

    def _drop_key(self):
        self.config = self.config.without_key()
        self.key_rejected = True
        self.warn(f"WARNING Crossref rejected the Metadata Plus API key (HTTP 401): the rest of this run uses "
                  f"the {MODES[self.mode]} pool. Replace or clear the key in the Dashboard (Settings, External "
                  "services) or with `literarthur apikeys clear crossref`.")

    def fetch(self, path, params=None, accept="application/json", kind="single", retries=RETRIES, fallback=True):
        """The body (text) of one uncached GET, with pacing, the 401 fallback (unless `fallback` is False:
        then a rejected key raises CrossrefError 401) and up to `retries` retries on 429/503."""
        shown = self.url(path, params, mailto=False)
        attempt = 0
        while True:
            self._pace(kind)
            request = urllib.request.Request(self.url(path, params), headers=self.headers(accept))
            try:
                with self.opener(request, timeout=TIMEOUT) as response:
                    self._note(getattr(response, "headers", None), kind)
                    return response.read().decode("utf-8")
            except urllib.error.HTTPError as e:
                self._note(e.headers, kind)
                code = e.code
                e.close()
                if code == 401 and self.config._key:
                    if not fallback:
                        raise CrossrefError(401, "Crossref rejected the Metadata Plus API key (HTTP 401)") from None
                    self._drop_key()
                    continue
                if code == 404:
                    raise NotFound(404, f"not on Crossref (HTTP 404): {shown}") from None
                if code in (429, 503) and attempt < retries:
                    self.sleep(self._backoff(e.headers, attempt))
                    attempt += 1
                    continue
                if code == 429:
                    raise RateLimited(429, f"Crossref is rate limiting this machine (HTTP 429, after {attempt} "
                                           f"retries): {shown}") from None
                raise CrossrefError(code, f"Crossref answered HTTP {code}: {shown}") from None
            except (urllib.error.URLError, OSError, ValueError) as e:  # network, timeout, bad bytes
                raise CrossrefError(None, self.redact(f"Crossref is unreachable or sent bad data "
                                                      f"({type(e).__name__}: {e}): {shown}")) from None

    # -- the cache
    def _cache_file(self, bare_url, accept):
        digest = hashlib.sha256(f"{accept}\n{bare_url}".encode("utf-8")).hexdigest()
        return self.cache_dir / f"{digest}.json"

    def _cache_read(self, bare_url, accept):
        try:
            entry = json.loads(self._cache_file(bare_url, accept).read_text(encoding="utf-8"))
            if entry.get("url") == bare_url and entry.get("accept") == accept \
                    and self.now() - float(entry["fetched"]) < CACHE_TTL:
                return entry["body"]
        except (OSError, ValueError, KeyError, TypeError):
            pass
        return None

    def _cache_write(self, bare_url, accept, body):
        path = self._cache_file(bare_url, accept)
        try:
            path.parent.mkdir(parents=True, exist_ok=True)
            tmp = path.with_suffix(".tmp")
            tmp.write_text(json.dumps({"url": bare_url, "accept": accept, "fetched": self.now(), "body": body},
                                      ensure_ascii=False), encoding="utf-8")
            os.replace(tmp, path)
        except OSError:
            pass  # the cache is best effort

    def get(self, path, params=None, accept="application/json", kind="single", cache=True):
        """The body (text) of GET path?params: from the cache when a fresh copy is there, else fetched
        (and cached when the answer is 200). Raises NotFound, RateLimited or CrossrefError."""
        bare = self.url(path, params, mailto=False)
        use_cache = cache and self.cache_dir is not None
        if use_cache:
            hit = self._cache_read(bare, accept)
            if hit is not None:
                return hit
        body = self.fetch(path, params, accept, kind)
        if use_cache:
            self._cache_write(bare, accept, body)
        return body

    def get_json(self, path, params=None, kind="single", cache=True):
        body = self.get(path, params, "application/json", kind, cache)
        try:
            return json.loads(body)
        except ValueError:
            raise CrossrefError(200, f"Crossref sent no JSON: {self.url(path, params, mailto=False)}") from None

    # -- the calls the base makes
    def work(self, doi, cache=True):
        """The Crossref record (the `message`) of a DOI; NotFound when Crossref does not know it."""
        doc = self.get_json("/works/" + quote_doi(doi), kind="single", cache=cache)
        if not isinstance(doc, dict) or not isinstance(doc.get("message"), dict):
            raise CrossrefError(200, f"Crossref sent no work record for {clean_doi(doi)}")
        return doc["message"]

    def search(self, title, rows=3, select=None, cache=True):
        """The items of a `query.bibliographic` search (at most 500 characters of `title`)."""
        params = {"query.bibliographic": str(title)[:500], "rows": int(rows)}
        if select:
            params["select"] = select
        doc = self.get_json("/works", params, kind="list", cache=cache)
        try:
            return list(doc["message"]["items"])
        except (KeyError, TypeError):
            raise CrossrefError(200, "Crossref sent no search results") from None

    def bibtex(self, doi, cache=True):
        """The BibTeX of a DOI (Crossref's transform); NotFound when Crossref does not know it."""
        return self.get(f"/works/{quote_doi(doi)}/transform/application/x-bibtex", accept="application/x-bibtex",
                        kind="single", cache=cache).strip()
