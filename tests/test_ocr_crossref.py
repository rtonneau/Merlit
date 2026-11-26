"""mistral-ocr.py reaches Crossref only through tools/base/crossref.py: a fake client, no network."""
import importlib.util
import urllib.request
from pathlib import Path

import pytest

TOOLS = Path(__file__).resolve().parent.parent / "tools"


def load(name, path):
    spec = importlib.util.spec_from_file_location(name, path)
    mod = importlib.util.module_from_spec(spec)
    spec.loader.exec_module(mod)
    return mod


converter = load("mistral_ocr_crossref", TOOLS / "ocr" / "mistral-ocr.py")
crossref = converter.crossref  # the module the converter uses (its exceptions are the ones it catches)

REF_DOI = "Smith J. Water radiolysis at high dose rate. J. Rad. 12, 3 (2020). doi:10.1000/abc"
REF_TITLE = "Jones A. A study of pulsed electron beams in water. Rad. Phys. 7, 45 (2019)."


class FakeClient:
    """Serves BibTeX by DOI, search items by title, works by DOI; `fail` raises on the given call number."""

    def __init__(self, bibtex=None, items=None, works=None, fail=None):
        self.bibtex_by_doi = bibtex or {}
        self.items = items or []
        self.works = works or {}
        self.fail = fail or {}
        self.calls = []

    def _call(self, name, arg):
        self.calls.append((name, arg))
        error = self.fail.get(len(self.calls))
        if error:
            raise error

    def bibtex(self, doi):
        self._call("bibtex", doi)
        if doi not in self.bibtex_by_doi:
            raise crossref.NotFound(404, "not on Crossref")
        return self.bibtex_by_doi[doi]

    def search(self, text, rows=3, select=None):
        self._call("search", text)
        return self.items

    def work(self, doi):
        self._call("work", doi)
        if doi not in self.works:
            raise crossref.NotFound(404, "not on Crossref")
        return self.works[doi]


@pytest.fixture(autouse=True)
def no_network(monkeypatch):
    def refuse(*args, **kwargs):
        raise AssertionError("a test reached urllib.request.urlopen")

    monkeypatch.setattr(urllib.request, "urlopen", refuse)
    monkeypatch.setitem(converter._CROSSREF, "client", None)


def use(monkeypatch, client):
    monkeypatch.setitem(converter._CROSSREF, "client", client)
    return client


def conversion(*refs):
    conv = converter.Conversion()
    conv.references = list(enumerate(refs, 1))
    return conv


def test_a_reference_with_a_doi_resolves_through_the_client(monkeypatch):
    client = use(monkeypatch, FakeClient(bibtex={"10.1000/abc": "@article{Smith_2020, title={Water}}"}))
    conv = conversion(REF_DOI)
    bib = converter.resolve_bibliography(conv, converter.UI(color=False), enabled=True, pause=0)
    assert "@article{Smith_2020, title={Water}}" in bib
    assert conv.resolved == (1, 1) and conv.dois == {1: "10.1000/abc"}
    assert client.calls == [("bibtex", "10.1000/abc")]


def test_a_reference_without_doi_is_searched_then_fetched(monkeypatch):
    item = {"DOI": "10.2/j", "title": ["A study of pulsed electron beams in water"],
            "issued": {"date-parts": [[2019]]}, "volume": "7", "page": "45", "author": [{"family": "Jones"}]}
    client = use(monkeypatch, FakeClient(bibtex={"10.2/j": "@article{Jones_2019,}"}, items=[item]))
    conv = conversion(REF_TITLE)
    converter.resolve_bibliography(conv, converter.UI(color=False), enabled=True, pause=0)
    assert [c[0] for c in client.calls] == ["search", "bibtex"] and conv.dois == {1: "10.2/j"}


def test_an_unknown_doi_gives_none():
    converter._CROSSREF["client"] = FakeClient()
    assert converter.bibtex_for("10.9/nope") is None


@pytest.mark.parametrize("error,warning", [
    (crossref.RateLimited(429, "rate limited"), "HTTP 429"),
    (crossref.CrossrefError(503, "busy"), "HTTP 503"),
    (crossref.CrossrefError(None, "unreachable"), "unreachable"),
])
def test_a_refusal_stops_the_rest(monkeypatch, error, warning):
    client = use(monkeypatch, FakeClient(bibtex={"10.1000/abc": "@article{a,}"}, fail={1: error}))
    ui = converter.UI(color=False)
    conv = conversion(REF_DOI, REF_DOI, REF_DOI)
    bib = converter.resolve_bibliography(conv, ui, enabled=True, pause=0)
    assert len(client.calls) == 1  # the other two were never asked
    assert conv.resolved == (0, 3) and bib.count("UNRESOLVED") == 3
    assert any(warning in w for w in ui.warnings)


def test_a_4xx_on_one_reference_does_not_stop_the_rest(monkeypatch):
    error = crossref.CrossrefError(400, "bad query")
    client = use(monkeypatch, FakeClient(bibtex={"10.1000/abc": "@article{a,}"}, fail={1: error}))
    conv = conversion(REF_DOI, REF_DOI)
    converter.resolve_bibliography(conv, converter.UI(color=False), enabled=True, pause=0)
    assert len(client.calls) == 2 and conv.resolved == (1, 2)


def test_no_resolve_asks_nothing(monkeypatch):
    client = use(monkeypatch, FakeClient())
    assert converter.resolve_bibliography(conversion(REF_DOI), converter.UI(color=False), enabled=False) is None
    assert client.calls == []


def test_paper_identity_uses_the_client_and_falls_back_to_the_text(monkeypatch):
    page = {"index": 0, "markdown": "# Water radiolysis at high dose rate\n\nJohn Smith, Ann Lee\n\n"
                                    "doi:10.1000/abc 2020"}
    doc = {"pages": [page]}
    work = {"title": ["Water radiolysis at high dose rate"], "issued": {"date-parts": [[2020]]},
            "author": [{"family": "Smith", "sequence": "first"}]}
    client = use(monkeypatch, FakeClient(works={"10.1000/abc": work}))
    assert converter.paper_identity(doc) == ("Water radiolysis at high dose rate", 2020, "Smith")
    assert client.calls == [("work", "10.1000/abc")]
    use(monkeypatch, FakeClient(fail={1: crossref.CrossrefError(None, "down")}))
    title, year, _ = converter.paper_identity(doc)  # the OCR text, as before
    assert (title, year) == ("Water radiolysis at high dose rate", 2020)


def test_the_default_client_is_the_shared_one_with_the_cache_flag(monkeypatch):
    monkeypatch.setenv("CROSSREF_PLUS_TOKEN", "env-key")  # read before the keyring: the real one is never asked
    monkeypatch.setenv("CROSSREF_MAILTO", "me@example.org")
    monkeypatch.setitem(converter._CROSSREF, "cache", False)
    client = converter.crossref_client()
    assert isinstance(client, crossref.Client) and client.cache_dir is None and client.mode == "plus"
    assert converter.crossref_client() is client


def test_the_command_line_takes_no_cache():
    assert converter.parse_args(["x.pdf", "--no-cache"]).no_cache is True
    assert converter.parse_args(["x.pdf"]).no_cache is False
