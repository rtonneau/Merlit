"""crossref.py: the shared Crossref client, with a fake opener, clock and keyring (never the network or the real keyring).

The connection test (`Client.test`), the status data and the CLI moved to `literarthur crossref`; their
tests are in crates/cli/tests/crossref.rs."""
import email.message
import importlib.util
import io
import json
import urllib.error
import urllib.request
from pathlib import Path

import pytest

TOOLS = Path(__file__).resolve().parent.parent / "tools" / "base"


def load_module(name):
    spec = importlib.util.spec_from_file_location(name, TOOLS / f"{name}.py")
    mod = importlib.util.module_from_spec(spec)
    spec.loader.exec_module(mod)
    return mod


crossref = load_module("crossref")
MACHINE = "TESTPC"
DOI = "10.1000/xyz(1)"
DAY = 24 * 3600


class FakeKeyring:
    def __init__(self):
        self.store = {}

    def get_password(self, service, user):
        return self.store.get((service, user))


def headers_of(values):
    m = email.message.Message()
    for k, v in (values or {}).items():
        m[k] = v
    return m


class Response:
    def __init__(self, body="{}", headers=None):
        self.body = body.encode("utf-8") if isinstance(body, str) else body
        self.headers = headers_of(headers)

    def read(self):
        return self.body

    def __enter__(self):
        return self

    def __exit__(self, *exc):
        return False


def http_error(code, headers=None):
    return urllib.error.HTTPError("https://api.crossref.org/x", code, "error", headers_of(headers), io.BytesIO(b""))


class Opener:
    """Answers the queued responses in order and records every request's URL and headers."""

    def __init__(self, *answers):
        self.answers = list(answers)
        self.requests = []

    def __call__(self, request, timeout):
        self.requests.append({"url": request.full_url, "headers": {k.lower(): v for k, v in request.header_items()}})
        if not self.answers:
            raise AssertionError(f"unexpected request {request.full_url}")
        answer = self.answers.pop(0)
        if isinstance(answer, Exception):
            raise answer
        return answer


class Clock:
    """Monotonic and wall clocks that only move when the client sleeps (or a test moves them)."""

    def __init__(self):
        self.t = 100.0
        self.wall = 1_800_000_000.0
        self.slept = []

    def sleep(self, seconds):
        self.slept.append(round(seconds, 6))
        self.t += seconds


def work_doc(doi=DOI, **extra):
    msg = {"DOI": doi, "title": ["A title"], "author": [{"family": "Cui", "given": "J.", "sequence": "first",
                                                         "ORCID": "http://orcid.org/0000-0002-1825-0097"}],
           "issued": {"date-parts": [[2020, 5]]}, "container-title": ["J. Test"], "volume": "12", "issue": "3",
           "page": "1-9", "publisher": "Pub", "URL": f"https://doi.org/{doi}", "type": "journal-article",
           "reference": [{"key": f"r{i}"} for i in range(50)]}
    msg.update(extra)
    return json.dumps({"status": "ok", "message": msg})


@pytest.fixture(autouse=True)
def isolated(monkeypatch):
    """No real keyring, no CROSSREF_* variables, a fixed machine name, and urlopen that refuses."""
    fake = FakeKeyring()
    monkeypatch.setattr(crossref.apikeys, "_keyring", lambda: fake)
    for name in ("CROSSREF_PLUS_TOKEN", "CROSSREF_MAILTO", "OPENALEX_API_KEY"):
        monkeypatch.delenv(name, raising=False)
    monkeypatch.setenv("COMPUTERNAME", MACHINE)

    def no_network(*args, **kwargs):
        raise AssertionError("a test reached urllib.request.urlopen")

    monkeypatch.setattr(urllib.request, "urlopen", no_network)
    return fake


@pytest.fixture
def root(tmp_path):
    return tmp_path


def set_mailto(root, value):
    d = root / "env" / MACHINE
    d.mkdir(parents=True, exist_ok=True)
    (d / "settings.toml").write_text(f"crossref_mailto = {json.dumps(value)}\n", encoding="utf-8")


def make(root, opener, clock=None, cache=True, warnings=None):
    clock = clock or Clock()
    warnings = warnings if warnings is not None else []
    return crossref.Client(root, cache=cache, opener=opener, sleep=clock.sleep, clock=lambda: clock.t,
                           now=lambda: clock.wall, warn=warnings.append)


# ---- access: which pool -------------------------------------------------------

def test_public_when_nothing_is_set(root):
    a = crossref.access(root, warn=pytest.fail)
    assert (a.mode, a.mailto, a.mailto_source, a.key_source, a.warnings) == ("public", "", None, None, [])


def test_polite_from_the_machine_settings(root):
    set_mailto(root, "me@example.org")
    a = crossref.access(root)
    assert (a.mode, a.mailto, a.mailto_source) == ("polite", "me@example.org", "settings")


def test_env_mailto_beats_the_settings(root, monkeypatch):
    set_mailto(root, "file@example.org")
    monkeypatch.setenv("CROSSREF_MAILTO", " env@example.org ")
    a = crossref.access(root)
    assert (a.mailto, a.mailto_source) == ("env@example.org", "env")


def test_key_gives_plus_and_keeps_the_mailto(root, isolated):
    isolated.store[("crossref", "api_key")] = "kr-key"
    set_mailto(root, "me@example.org")
    a = crossref.access(root)
    assert (a.mode, a.key_source, a.mailto) == ("plus", "keyring", "me@example.org")


def test_key_env_beats_the_keyring(root, isolated, monkeypatch):
    isolated.store[("crossref", "api_key")] = "kr-key"
    monkeypatch.setenv("CROSSREF_PLUS_TOKEN", "env-key")
    opener = Opener(Response(work_doc()))
    c = make(root, opener)
    assert c.config.key_source == "env"
    c.work(DOI)
    assert opener.requests[0]["headers"]["crossref-api-key"] == "Bearer env-key"


@pytest.mark.parametrize("where", ["env", "settings"])
def test_a_malformed_mailto_is_ignored_with_one_warning(root, monkeypatch, where):
    bad = "not-an-address"
    if where == "env":
        monkeypatch.setenv("CROSSREF_MAILTO", bad)
    else:
        set_mailto(root, bad)
    warnings = []
    a = crossref.access(root, warn=warnings.append)
    assert a.mode == "public" and a.mailto == ""
    assert len(warnings) == 1 and bad not in warnings[0]
    assert a.warnings == warnings


def test_a_malformed_env_mailto_falls_back_to_the_settings(root, monkeypatch):
    monkeypatch.setenv("CROSSREF_MAILTO", "nope")
    set_mailto(root, "file@example.org")
    warnings = []
    a = crossref.access(root, warn=warnings.append)
    assert (a.mailto, a.mailto_source) == ("file@example.org", "settings") and len(warnings) == 1


def test_repr_never_holds_the_key(root, isolated):
    isolated.store[("crossref", "api_key")] = "secret-key-123"
    a = crossref.access(root)
    assert "secret-key-123" not in repr(a) and a.mode == "plus"


def test_the_rust_keyring_entry_gives_plus(root, isolated):
    isolated.store[("literarthur-crossref", "api_key")] = "rust-key"
    assert crossref.access(root).key_source == "keyring" and crossref.access(root).mode == "plus"


# ---- requests -----------------------------------------------------------------

def test_public_requests_carry_no_mailto_and_no_key(root):
    opener = Opener(Response(work_doc()))
    make(root, opener).work(DOI)
    req = opener.requests[0]
    assert req["url"] == "https://api.crossref.org/works/10.1000/xyz(1)"
    assert req["headers"]["user-agent"] == "LiterArthur/0.1"
    assert "crossref-api-key" not in req["headers"] and "crossref-plus-api-token" not in req["headers"]


def test_mailto_is_url_encoded_on_every_request(root):
    set_mailto(root, "a+b@x.org")
    opener = Opener(Response(work_doc()), Response(json.dumps({"message": {"items": []}})))
    c = make(root, opener)
    c.work(DOI)
    c.search("Radiolysis of water & PFAS", rows=2)
    first, second = (r["url"] for r in opener.requests)
    assert first == "https://api.crossref.org/works/10.1000/xyz(1)?mailto=a%2Bb%40x.org"
    assert second.startswith("https://api.crossref.org/works?query.bibliographic=Radiolysis+of+water+%26+PFAS&rows=2")
    assert second.endswith("&mailto=a%2Bb%40x.org")
    assert opener.requests[0]["headers"]["user-agent"] == "LiterArthur/0.1 (mailto:a+b@x.org)"


def test_plus_sends_the_documented_header(root, isolated):
    isolated.store[("crossref", "api_key")] = "k1"
    opener = Opener(Response(work_doc()))
    make(root, opener).work(DOI)
    h = opener.requests[0]["headers"]
    assert h["crossref-api-key"] == "Bearer k1" and "crossref-plus-api-token" not in h


def test_a_rejected_key_falls_back_once_with_one_warning(root, isolated):
    isolated.store[("crossref", "api_key")] = "bad-key"
    set_mailto(root, "me@example.org")
    opener = Opener(http_error(401), Response(work_doc()), Response(work_doc("10.1/b")))
    warnings = []
    c = make(root, opener, warnings=warnings)
    assert c.work(DOI)["DOI"] == DOI
    c.work("10.1/b")
    assert [("crossref-api-key" in r["headers"]) for r in opener.requests] == [True, False, False]
    assert all("mailto=" in r["url"] for r in opener.requests)
    assert c.mode == "polite" and c.key_rejected
    assert len(warnings) == 1 and "401" in warnings[0] and "bad-key" not in warnings[0]


def test_a_401_without_a_key_is_an_error(root):
    c = make(root, Opener(http_error(401)))
    with pytest.raises(crossref.CrossrefError) as e:
        c.work(DOI)
    assert e.value.status == 401


def test_429_backs_off_exponentially_and_gives_up(root):
    clock = Clock()
    opener = Opener(*[http_error(429) for _ in range(5)])
    with pytest.raises(crossref.RateLimited):
        make(root, opener, clock).work(DOI)
    assert len(opener.requests) == 5 and clock.slept == [1, 2, 4, 8]


def test_retry_after_is_honoured_and_capped(root):
    clock = Clock()
    opener = Opener(http_error(429, {"Retry-After": "3"}), http_error(429, {"Retry-After": "120"}),
                    Response(work_doc()))
    assert make(root, opener, clock).work(DOI)["DOI"] == DOI
    assert clock.slept == [3, 60]


def test_503_is_retried_then_an_error(root):
    opener = Opener(*[http_error(503) for _ in range(5)])
    with pytest.raises(crossref.CrossrefError) as e:
        make(root, opener).work(DOI)
    assert e.value.status == 503 and not isinstance(e.value, crossref.RateLimited)


def test_other_errors_are_not_retried(root):
    opener = Opener(http_error(500))
    with pytest.raises(crossref.CrossrefError) as e:
        make(root, opener).work(DOI)
    assert e.value.status == 500 and len(opener.requests) == 1


def test_404_is_not_found(root):
    with pytest.raises(crossref.NotFound):
        make(root, Opener(http_error(404))).bibtex(DOI)


def test_pacing_follows_the_rate_limit_headers(root):
    clock = Clock()
    limits = {"x-rate-limit-limit": "10", "x-rate-limit-interval": "1s", "x-api-pool": "polite-single"}
    opener = Opener(Response(work_doc(), limits), Response(work_doc("10.1/b"), limits))
    c = make(root, opener, clock)
    c.work(DOI)
    c.work("10.1/b")
    assert clock.slept == [0.1]
    assert c.last == {"pool": "polite-single", "rate_limit": "10", "interval": "1s", "concurrency": None}


def test_public_limits_apply_before_any_header(root):
    clock = Clock()
    search = json.dumps({"message": {"items": []}})
    opener = Opener(Response(work_doc()), Response(work_doc("10.1/b")), Response(search))
    c = make(root, opener, clock)
    c.work(DOI)
    c.work("10.1/b")
    c.search("title")
    assert clock.slept == [0.2, 1.0]  # 5/s for a DOI lookup, 1/s for a query


# ---- cache --------------------------------------------------------------------

def test_a_cached_answer_skips_the_network(root):
    set_mailto(root, "me@example.org")
    opener = Opener(Response(work_doc()))
    c = make(root, opener)
    assert c.work(DOI) == c.work(DOI)
    assert len(opener.requests) == 1
    files = list((root / ".scratch" / "cache" / "crossref").glob("*.json"))
    assert len(files) == 1 and "me@example.org" not in files[0].read_text(encoding="utf-8")


def test_the_cache_key_ignores_the_mailto(root, monkeypatch):
    make(root, Opener(Response(work_doc()))).work(DOI)  # public
    monkeypatch.setenv("CROSSREF_MAILTO", "me@example.org")
    opener = Opener()
    assert make(root, opener).work(DOI)["DOI"] == DOI
    assert opener.requests == []


def test_the_cache_expires_after_30_days(root):
    clock = Clock()
    opener = Opener(Response(work_doc()), Response(work_doc(title=["New"])))
    c = make(root, opener, clock)
    c.work(DOI)
    clock.wall += 29 * DAY
    assert c.work(DOI)["title"] == ["A title"]
    clock.wall += 2 * DAY
    assert c.work(DOI)["title"] == ["New"] and len(opener.requests) == 2


def test_no_cache_bypasses_it(root):
    opener = Opener(Response(work_doc()), Response(work_doc()))
    c = make(root, opener, cache=False)
    c.work(DOI)
    c.work(DOI)
    assert len(opener.requests) == 2 and not (root / ".scratch").exists()
    opener = Opener(Response(work_doc()), Response(work_doc()))
    c = make(root, opener)
    c.work(DOI, cache=False)
    c.work(DOI, cache=False)
    assert len(opener.requests) == 2


def test_only_200_answers_are_cached(root):
    opener = Opener(http_error(404), http_error(404))
    c = make(root, opener)
    for _ in range(2):
        with pytest.raises(crossref.NotFound):
            c.work(DOI)
    assert len(opener.requests) == 2


def test_accept_is_part_of_the_cache_key(root):
    opener = Opener(Response(work_doc()), Response("@article{x, title={A}}"))
    c = make(root, opener)
    c.work(DOI)
    assert c.bibtex(DOI) == "@article{x, title={A}}"
    assert opener.requests[1]["headers"]["accept"] == "application/x-bibtex"
    assert opener.requests[1]["url"].endswith("/works/10.1000/xyz(1)/transform/application/x-bibtex")


# ---- redaction ----------------------------------------------------------------

def test_errors_never_hold_the_key_or_the_mailto(root, isolated):
    isolated.store[("crossref", "api_key")] = "secret-key"
    set_mailto(root, "a+b@x.org")
    boom = urllib.error.URLError("refused: secret-key a+b@x.org a%2Bb%40x.org")
    c = make(root, Opener(boom))
    with pytest.raises(crossref.CrossrefError) as e:
        c.work(DOI)
    text = str(e.value)
    assert "secret-key" not in text and "a+b@x.org" not in text and "a%2Bb%40x.org" not in text
    c = make(root, Opener(*[http_error(503) for _ in range(5)]))
    with pytest.raises(crossref.CrossrefError) as e:
        c.search("t")
    assert "mailto" not in str(e.value) and "query.bibliographic=t" in str(e.value)


def test_clean_doi():
    assert crossref.clean_doi(" https://dx.doi.org/10.1/X ") == "10.1/X"
    assert crossref.clean_doi("doi:10.1/X") == "10.1/X"
