"""authors.py fetch: proposals from OpenAlex and Crossref, with recorded JSON and no network."""
import importlib.util
import io
import json
import urllib.error
from pathlib import Path

import pytest

TESTS = Path(__file__).resolve().parent
API = TESTS / "fixture" / "api"
TOOLS = TESTS.parent / "tools" / "base"


def load_module(name):
    spec = importlib.util.spec_from_file_location(name, TOOLS / f"{name}.py")
    mod = importlib.util.module_from_spec(spec)
    spec.loader.exec_module(mod)
    return mod


authors = load_module("authors")
crossref = load_module("crossref")

OA = authors.OPENALEX_URL
CR = crossref.API_ROOT + "/works/"
ORCID_A = "0000-0002-1825-0097"  # the ORCID documentation's example
ORCID_B = "0000-0001-9926-3094"
ORCID_C = "0000-0002-9243-6842"


def recorded(name):
    return json.loads((API / name).read_text(encoding="utf-8"))


def card(root, folder, key, year, doi, names):
    d = root / "papers" / folder
    d.mkdir(parents=True)
    (d / "card.md").write_text(
        f"---\nkey: {key}\ntitle: T {key}\nauthors: [{', '.join(names)}]\nyear: {year}\n"
        f"doi: {doi}\ntopic: PFAS\n---\n", encoding="utf-8")


def oa_author(name, orcid=None, insts=(), raw=()):
    return {"author": {"display_name": name, "orcid": f"https://orcid.org/{orcid}" if orcid else None},
            "institutions": [{"display_name": n, "country_code": cc} for n, cc in insts],
            "raw_affiliation_strings": list(raw)}


def cr_author(family, given, orcid=None, affiliation=()):
    a = {"family": family, "given": given, "affiliation": [{"name": n} for n in affiliation]}
    if orcid:
        a["ORCID"] = f"http://orcid.org/{orcid}"
    return a


class Getter:
    """Serves documents by DOI; a DOI with no document raises like an HTTP 404; records every URL."""

    def __init__(self, docs):
        self.docs = docs  # {(base url, doi): document}
        self.urls = []

    def __call__(self, url):
        self.urls.append(url)
        for (base, doi), doc in self.docs.items():
            if url == base + doi:
                return doc
        raise OSError("HTTP Error 404: Not Found")


class FakeResponse:
    def __init__(self, doc):
        self.body = json.dumps(doc).encode("utf-8")
        self.headers = {}

    def read(self):
        return self.body

    def __enter__(self):
        return self

    def __exit__(self, *exc):
        return False


def crossref_over(getter, config=None):
    """A real crossref.Client (no cache, no wait, the given Access, default Public) whose opener serves the
    getter's documents: the getter sees the URL without its query string (the mailto), or the full URL and
    the request headers when it is a HeaderGetter; its 404 becomes an HTTP 404, any other OSError a network
    failure. The client's `seen` lists each request's URL and headers."""
    seen = []

    def opener(request, timeout):
        headers = {k.lower(): v for k, v in request.header_items()}
        seen.append({"url": request.full_url, "headers": headers})
        try:
            if isinstance(getter, HeaderGetter):
                doc = getter(request.full_url, headers)
            else:
                doc = getter(request.full_url.split("?")[0])
        except OSError as e:
            if "404" in str(e):
                raise urllib.error.HTTPError(request.full_url, 404, "Not Found", None, io.BytesIO(b"")) from None
            raise urllib.error.URLError(str(e)) from None
        return FakeResponse(doc)

    client = crossref.Client(Path("."), config=config or crossref.Access(), cache=False, opener=opener,
                             sleep=lambda s: None, clock=lambda: 0.0, warn=lambda m: None)
    client.seen = seen
    return client


def fetch(root, author=None, getter=None, keys=None, config=None):
    """fetch_details with the getter serving both OpenAlex and (through a real crossref.Client) Crossref."""
    return authors.fetch_details(root, author=author, getter=getter, keys=keys, crossref=crossref_over(getter, config))


def factory_over(getter, config=None, made=None):
    """A fetch_main crossref_factory: a client over the getter; records the cache flag in `made`."""
    def factory(root, cache=True):
        if made is not None:
            made["cache"] = cache
        return crossref_over(getter, config)
    return factory


@pytest.fixture(autouse=True)
def no_api_keys(monkeypatch):
    """Never read the machine's real API keys or settings, never reach the network: every test starts with no
    key, and a test that does not inject a Crossref client fails."""
    monkeypatch.setattr(authors, "_api_key", lambda name: "")

    def no_client(root, cache=True):
        raise AssertionError("inject a Crossref client (crossref=, crossref_factory=)")

    monkeypatch.setattr(authors, "_crossref_client", no_client)


@pytest.fixture
def root(tmp_path):
    return tmp_path


def by_field(result, name, field):
    found = [p for p in result["proposals"] if p["name"] == name and p["field"] == field]
    assert len(found) <= 1
    return found[0] if found else None


# ---- recorded OpenAlex / Crossref documents --------------------------------

def chappuis_root(root):
    card(root, "2024_Chappuis", "Chappuis_2024", 2024, "10.1038/s41598-024-76769-0",
         ["Chappuis F.", "Tran H. N.", "Jorge P. G.", "Zein S. A."])
    return Getter({(OA, "10.1038/s41598-024-76769-0"): recorded("openalex_chappuis.json"),
                   (CR, "10.1038/s41598-024-76769-0"): recorded("crossref_chappuis.json")})


def test_recorded_documents_give_orcid_and_affiliation(root):
    getter = chappuis_root(root)
    result = fetch(root, author="Chappuis F.", getter=getter)
    assert result["conflicts"] == [] and result["errors"] == []
    orcid = by_field(result, "Chappuis F.", "orcid")
    assert orcid["proposed"] == "0000-0001-9926-3094"
    assert orcid["source"] == "openalex" and orcid["paper"] == "Chappuis_2024" and orcid["current"] is None
    aff = by_field(result, "Chappuis F.", "affiliation")
    assert aff["proposed"].startswith("Centre Hospitalier Universitaire Vaudois, CH; ")
    assert aff["proposed"].count("; ") >= 1 and aff["source"] == "openalex"
    assert by_field(result, "Chappuis F.", "full_name")["proposed"] == "Chappuis, Flore"
    assert not any(p["name"] != "Chappuis F." for p in result["proposals"])


def test_only_dois_urls_are_requested(root):
    getter = chappuis_root(root)
    fetch(root, getter=getter)
    assert getter.urls == [OA + "10.1038/s41598-024-76769-0", CR + "10.1038/s41598-024-76769-0"]
    # every card author with a match gets a proposal when no --author is given
    result = fetch(root, getter=getter)
    assert {p["name"] for p in result["proposals"]} >= {"Chappuis F.", "Tran H. N.", "Zein S. A."}


def test_no_email_is_ever_proposed(root):
    result = fetch(root, getter=chappuis_root(root))
    assert "email" not in {p["field"] for p in result["proposals"]}


# ---- ORCID: Crossref wins, equal values are not proposed, conflicts -----------

def one_paper(root, oa_authors, cr_authors, names=("Cui J.",), doi="10.1/x", key="Cui_2020", year=2020, folder="p"):
    card(root, folder, key, year, doi, list(names))
    return {(OA, doi): {"authorships": oa_authors}, (CR, doi): {"message": {"author": cr_authors}}}


def test_crossref_orcid_wins_over_openalex(root):
    docs = one_paper(root, [oa_author("Junkui Cui", ORCID_B)], [cr_author("Cui", "Junkui", ORCID_A)])
    result = fetch(root, getter=Getter(docs))
    p = by_field(result, "Cui J.", "orcid")
    assert (p["proposed"], p["source"]) == (ORCID_A, "crossref")
    assert result["conflicts"] == []


def test_openalex_orcid_used_when_crossref_has_none(root):
    docs = one_paper(root, [oa_author("Junkui Cui", ORCID_B)], [cr_author("Cui", "Junkui")])
    p = by_field(fetch(root, getter=Getter(docs)), "Cui J.", "orcid")
    assert (p["proposed"], p["source"]) == (ORCID_B, "openalex")


def test_invalid_orcid_is_ignored(root):
    docs = one_paper(root, [oa_author("Junkui Cui", "0000-0002-1825-0098")], [cr_author("Cui", "Junkui")])
    assert by_field(fetch(root, getter=Getter(docs)), "Cui J.", "orcid") is None


def test_a_field_equal_to_the_current_value_is_not_proposed(root):
    docs = one_paper(root, [oa_author("Junkui Cui", ORCID_A, [("Univ X", "FR")])], [cr_author("Cui", "Junkui")])
    (root / "authors.toml").write_text(
        f'["Cui J."]\nfull_name = "Cui, Junkui"\norcid = "{ORCID_A}"\naffiliation = "Univ X, FR"\n', encoding="utf-8")
    assert fetch(root, getter=Getter(docs))["proposals"] == []


def test_a_different_current_value_is_shown_as_current(root):
    docs = one_paper(root, [oa_author("Junkui Cui", ORCID_A, [("Univ X", "FR")])], [cr_author("Cui", "Junkui")])
    (root / "authors.toml").write_text('["Cui J."]\naffiliation = "Old Univ"\n', encoding="utf-8")
    p = by_field(fetch(root, getter=Getter(docs)), "Cui J.", "affiliation")
    assert (p["current"], p["proposed"]) == ("Old Univ", "Univ X, FR")


def test_different_orcids_on_two_papers_are_a_conflict(root):
    docs = one_paper(root, [oa_author("Junkui Cui", ORCID_A)], [cr_author("Cui", "Junkui")], key="Cui_2020", folder="a")
    docs.update(one_paper(root, [oa_author("Junkui Cui", ORCID_B)], [cr_author("Cui", "Junkui", ORCID_C)],
                          doi="10.1/y", key="Cui_2021", year=2021, folder="b"))
    result = fetch(root, getter=Getter(docs))
    assert by_field(result, "Cui J.", "orcid") is None
    assert result["conflicts"] == [{"name": "Cui J.", "orcids": [
        {"orcid": ORCID_A, "source": "openalex", "papers": ["Cui_2020"]},
        {"orcid": ORCID_C, "source": "crossref", "papers": ["Cui_2021"]}]}]


def test_the_same_orcid_on_two_papers_is_no_conflict(root):
    docs = one_paper(root, [oa_author("Junkui Cui", ORCID_A)], [cr_author("Cui", "Junkui")], key="Cui_2020", folder="a")
    docs.update(one_paper(root, [oa_author("Junkui Cui")], [cr_author("Cui", "Junkui", ORCID_A)],
                          doi="10.1/y", key="Cui_2021", year=2021, folder="b"))
    result = fetch(root, getter=Getter(docs))
    assert result["conflicts"] == []
    p = by_field(result, "Cui J.", "orcid")
    assert p["source"] == "crossref"


# ---- affiliation ------------------------------------------------------------

def test_affiliation_comes_from_the_most_recent_paper(root):
    docs = one_paper(root, [oa_author("Junkui Cui", insts=[("Old Univ", "CN")])], [], key="Cui_2019", year=2019, folder="a")
    docs.update(one_paper(root, [oa_author("Junkui Cui", insts=[("New Univ", "FR"), ("Lab Y", "FR")])], [],
                          doi="10.1/y", key="Cui_2022", year=2022, folder="b"))
    p = by_field(fetch(root, getter=Getter(docs)), "Cui J.", "affiliation")
    assert (p["proposed"], p["paper"]) == ("New Univ, FR; Lab Y, FR", "Cui_2022")


def test_same_year_ties_break_by_key(root):
    docs = one_paper(root, [oa_author("Junkui Cui", insts=[("Univ A", "CN")])], [], key="Cui_2020a", folder="a")
    docs.update(one_paper(root, [oa_author("Junkui Cui", insts=[("Univ B", "CN")])], [],
                          doi="10.1/y", key="Cui_2020b", folder="b"))
    p = by_field(fetch(root, getter=Getter(docs)), "Cui J.", "affiliation")
    assert (p["proposed"], p["paper"]) == ("Univ B, CN", "Cui_2020b")


def test_raw_affiliation_string_when_openalex_has_no_institution(root):
    docs = one_paper(root, [oa_author("Junkui Cui", raw=["Dept of Water,   Some  City"])], [])
    p = by_field(fetch(root, getter=Getter(docs)), "Cui J.", "affiliation")
    assert (p["proposed"], p["source"]) == ("Dept of Water, Some City", "openalex")


def test_institution_without_country_and_duplicates(root):
    docs = one_paper(root, [oa_author("Junkui Cui", insts=[("Univ X", None), ("Univ X", None)])], [])
    assert by_field(fetch(root, getter=Getter(docs)), "Cui J.", "affiliation")["proposed"] == "Univ X"


def test_a_paper_without_affiliation_falls_back_to_an_older_one(root):
    docs = one_paper(root, [oa_author("Junkui Cui", insts=[("Old Univ", "CN")])], [], key="Cui_2019", year=2019, folder="a")
    docs.update(one_paper(root, [oa_author("Junkui Cui")], [], doi="10.1/y", key="Cui_2022", year=2022, folder="b"))
    p = by_field(fetch(root, getter=Getter(docs)), "Cui J.", "affiliation")
    assert p["paper"] == "Cui_2019"


# ---- full name --------------------------------------------------------------

def test_full_name_only_when_the_entry_has_none(root):
    docs = one_paper(root, [oa_author("Junkui Cui")], [cr_author("Cui", "Junkui")])
    assert by_field(fetch(root, getter=Getter(docs)), "Cui J.", "full_name")["proposed"] == "Cui, Junkui"
    (root / "authors.toml").write_text('["Cui J."]\nfull_name = "Cui, J."\n', encoding="utf-8")
    assert by_field(fetch(root, getter=Getter(docs)), "Cui J.", "full_name") is None


def test_full_name_falls_back_to_openalex_when_crossref_is_garbled(root):
    docs = one_paper(root, [oa_author("Junkui Cui")], [cr_author("Cui", "Jun�kui")])
    p = by_field(fetch(root, getter=Getter(docs)), "Cui J.", "full_name")
    assert (p["proposed"], p["source"]) == ("Cui, Junkui", "openalex")


# ---- matching ---------------------------------------------------------------

def test_match_by_position_checked_by_folded_surname():
    assert authors.match_authors(["Müller K.", "da Silva G."], ["Klaus Muller", "Gabriel da Silva"]) == {0: 0, 1: 1}


def test_unique_surname_match_when_the_order_differs():
    assert authors.match_authors(["Cui J.", "Gao P."], ["Pin Gao", "Junkui Cui"]) == {0: 1, 1: 0}


def test_ambiguous_or_missing_surnames_are_skipped():
    assert authors.match_authors(["Li A.", "Zed Z."], ["Ann Li", "Bo Li", "Xu Y"]) == {0: 0}
    assert authors.match_authors(["Li C."], ["Xu Y", "Ann Li", "Bo Li"]) == {}


def test_unmatched_authors_get_no_proposal(root):
    docs = one_paper(root, [oa_author("Pin Gao", ORCID_B), oa_author("Junkui Cui", ORCID_A)],
                     [cr_author("Gao", "Pin"), cr_author("Cui", "Junkui")], names=("Cui J.", "Roe R."))
    result = fetch(root, getter=Getter(docs))
    assert {p["name"] for p in result["proposals"]} == {"Cui J."}
    assert by_field(result, "Cui J.", "orcid")["proposed"] == ORCID_A


# ---- errors, skipped cards, the command -------------------------------------

def test_errors_are_listed_and_do_not_stop_the_run(root):
    docs = one_paper(root, [oa_author("Junkui Cui", ORCID_A)], [cr_author("Cui", "Junkui")], folder="a")
    card(root, "b", "Bad_2021", 2021, "10.9/missing", ["Bad B."])
    result = fetch(root, getter=Getter(docs))
    assert by_field(result, "Cui J.", "orcid")["proposed"] == ORCID_A
    assert [e["doi"] for e in result["errors"]] == ["10.9/missing", "10.9/missing"]
    assert result["errors"][0]["message"].startswith("OpenAlex: OSError")
    assert result["errors"][1]["message"].startswith("Crossref: NotFound: not on Crossref (HTTP 404)")


def test_one_failing_api_still_uses_the_other(root):
    docs = one_paper(root, [oa_author("Junkui Cui", ORCID_A)], [cr_author("Cui", "Junkui")])
    del docs[(OA, "10.1/x")]
    result = fetch(root, getter=Getter(docs))
    assert len(result["errors"]) == 1 and result["errors"][0]["message"].startswith("OpenAlex")
    assert by_field(result, "Cui J.", "full_name")["proposed"] == "Cui, Junkui"


def test_a_card_without_doi_is_skipped(root):
    card(root, "a", "Gao_2020", 2020, "                                     # none", ["Gao R."])
    card(root, "b", "Gao_2021", 2021, "", ["Gao R."])
    getter = Getter({})
    assert fetch(root, getter=getter) == {"proposals": [], "conflicts": [], "errors": []}
    assert getter.urls == []


def test_doi_is_url_quoted(root):
    docs = one_paper(root, [oa_author("Junkui Cui", ORCID_A)], [], doi="10.1002/(SICI)1097<x>")
    getter = Getter({})
    fetch(root, getter=getter)
    assert getter.urls[0] == OA + "10.1002/(SICI)1097%3Cx%3E"
    assert docs  # the card was written


def test_author_filter_skips_other_cards(root):
    card(root, "a", "Gao_2020", 2020, "10.1/g", ["Gao R."])
    docs = one_paper(root, [oa_author("Junkui Cui", ORCID_A)], [], folder="b")
    getter = Getter(docs)
    fetch(root, author="  Cui   J. ", getter=getter)
    assert getter.urls == [OA + "10.1/x", CR + "10.1/x"]


def test_fetch_writes_no_file(root, capsys):
    getter = chappuis_root(root)
    before = sorted(p.relative_to(root).as_posix() for p in root.rglob("*") if p.is_file())
    code = authors.fetch_main(["--root", str(root), "--author", "Chappuis F.", "--json"], getter=getter,
                              crossref_factory=factory_over(getter))
    assert code == 0
    assert sorted(p.relative_to(root).as_posix() for p in root.rglob("*") if p.is_file()) == before
    out = json.loads(capsys.readouterr().out)
    assert set(out) == {"proposals", "conflicts", "errors"}
    assert {p["field"] for p in out["proposals"]} >= {"orcid", "affiliation"}


def test_fetch_text_output(root, capsys):
    getter = chappuis_root(root)
    assert authors.fetch_main(["--root", str(root)], getter=getter, crossref_factory=factory_over(getter)) == 0
    out = capsys.readouterr().out
    assert "Chappuis F.: orcid None -> '0000-0001-9926-3094' (openalex, Chappuis_2024)" in out
    assert out.strip().endswith("0 conflict(s), 0 error(s)")


def test_fetch_main_rejects_bad_arguments(root, capsys):
    assert authors.fetch_main(["--nope"]) == 2
    assert authors.fetch_main(["--author"]) == 2


def test_a_malformed_authors_file_is_reported(root, capsys):
    (root / "authors.toml").write_text("not = [valid", encoding="utf-8")
    getter = Getter({})
    assert authors.fetch_main(["--root", str(root)], getter=getter, crossref_factory=factory_over(getter)) == 1
    assert "ERROR" in capsys.readouterr().out


def test_validate_without_arguments_still_works(root, capsys):
    (root / "authors.toml").write_text('["Cui J."]\nfull_name = "Cui, Junkui"\n', encoding="utf-8")
    assert authors.main(["authors.py", str(root)]) == 0
    assert "1 author(s), 0 error(s)" in capsys.readouterr().out


# ---- API keys (apikeys.py; ADR 0005) and the Crossref pool (crossref.py) ----------

class HeaderGetter(Getter):
    """A Getter that also accepts headers and records them, matching URLs without their query string."""

    def __init__(self, docs, fail=False):
        super().__init__(docs)
        self.headers = []
        self.fail = fail

    def __call__(self, url, headers=None):
        self.headers.append(headers)
        if self.fail:
            raise OSError(f"HTTP Error 403: Forbidden for {url} {headers}")
        self.urls.append(url)
        for (base, doi), doc in self.docs.items():
            if url.split("?")[0] == base + doi:
                return doc
        raise OSError("HTTP Error 404: Not Found")


KEYS = {"openalex": "oa/key+1"}
CHAPPUIS_DOI = "10.1038/s41598-024-76769-0"
PLUS = crossref.Access(key="cr-key-2", key_source="keyring", mailto="me+x@example.org", mailto_source="settings")
POLITE = crossref.Access(mailto="me+x@example.org", mailto_source="settings")


def test_the_openalex_key_goes_in_its_url_and_the_crossref_key_in_its_header(root):
    getter = HeaderGetter(chappuis_root(root).docs)
    cr = crossref_over(getter, PLUS)
    result = authors.fetch_details(root, getter=getter, keys=KEYS.get, crossref=cr)
    assert getter.urls == [OA + CHAPPUIS_DOI + "?api_key=oa%2Fkey%2B1",
                           CR + CHAPPUIS_DOI + "?mailto=me%2Bx%40example.org"]
    sent = cr.seen[0]["headers"]
    assert sent["crossref-api-key"] == "Bearer cr-key-2" and "crossref-plus-api-token" not in sent
    assert sent["user-agent"] == "LiterArthur/0.1 (mailto:me+x@example.org)"
    assert result["proposals"]  # the documents were still read


def test_polite_crossref_requests_carry_the_mailto_and_no_key(root):
    getter = HeaderGetter(chappuis_root(root).docs)
    cr = crossref_over(getter, POLITE)
    authors.fetch_details(root, getter=getter, crossref=cr)
    assert cr.seen[0]["url"] == CR + CHAPPUIS_DOI + "?mailto=me%2Bx%40example.org"
    assert "crossref-api-key" not in cr.seen[0]["headers"]


def test_without_keys_requests_are_unchanged(root):
    getter = chappuis_root(root)  # a plain getter(url)
    cr = crossref_over(getter)
    authors.fetch_details(root, getter=getter, keys=lambda name: "", crossref=cr)
    assert getter.urls == [OA + CHAPPUIS_DOI, CR + CHAPPUIS_DOI]
    assert cr.seen[0]["url"] == CR + CHAPPUIS_DOI and cr.seen[0]["headers"]["user-agent"] == "LiterArthur/0.1"


def test_errors_never_hold_a_key_or_the_mailto(root):
    getter = HeaderGetter(chappuis_root(root).docs, fail=True)  # its error text holds the URL and the headers
    result = authors.fetch_details(root, getter=getter, keys=KEYS.get, crossref=crossref_over(getter, PLUS))
    text = json.dumps(result)
    assert len(result["errors"]) == 2
    for secret in ("oa/key+1", "oa%2Fkey%2B1", "cr-key-2", "me+x@example.org", "me%2Bx%40example.org"):
        assert secret not in text
    assert "***" in text


def test_a_rejected_crossref_key_falls_back_and_the_run_goes_on(root):
    getter = chappuis_root(root)
    calls = []

    def opener(request, timeout):
        has_key = any(k.lower() == "crossref-api-key" for k, _ in request.header_items())
        calls.append(has_key)
        if has_key:
            raise urllib.error.HTTPError(request.full_url, 401, "Unauthorized", None, io.BytesIO(b""))
        return FakeResponse(getter(request.full_url.split("?")[0]))

    warnings = []
    cr = crossref.Client(Path("."), config=PLUS, cache=False, opener=opener, sleep=lambda s: None,
                         clock=lambda: 0.0, warn=warnings.append)
    result = authors.fetch_details(root, getter=getter, crossref=cr)
    assert calls == [True, False] and result["errors"] == [] and result["proposals"]
    assert len(warnings) == 1 and "401" in warnings[0] and cr.mode == "polite"


def test_fetch_main_public_pool_notes_a_contact_email(root, capsys):
    getter = chappuis_root(root)
    assert authors.fetch_main(["--root", str(root), "--json"], getter=getter, crossref_factory=factory_over(getter)) == 0
    captured = capsys.readouterr()
    assert "no OpenAlex API key" in captured.err
    assert "Polite" in captured.err and "Contact e-mail" in captured.err
    assert "Plus" not in captured.err and captured.err.count("WARNING") == 1  # the OpenAlex one only
    json.loads(captured.out)  # stdout stays pure JSON


@pytest.mark.parametrize("config", [POLITE, PLUS], ids=["polite", "plus"])
def test_fetch_main_says_nothing_about_crossref_when_polite_or_plus(root, capsys, config):
    getter = HeaderGetter(chappuis_root(root).docs)
    assert authors.fetch_main(["--root", str(root), "--json"], getter=getter, keys=KEYS.get,
                              crossref_factory=factory_over(getter, config)) == 0
    assert capsys.readouterr().err == ""
    assert getter.urls[0].endswith("?api_key=oa%2Fkey%2B1")


def test_fetch_main_no_cache(root, capsys):
    getter = chappuis_root(root)
    made = {}
    assert authors.fetch_main(["--root", str(root), "--no-cache"], getter=getter,
                              crossref_factory=factory_over(getter, made=made)) == 0
    assert made == {"cache": False}
    authors.fetch_main(["--root", str(root)], getter=getter, crossref_factory=factory_over(getter, made=made))
    assert made == {"cache": True}


def test_the_default_crossref_client_is_the_shared_one(root, monkeypatch, tmp_path):
    """Without injection, fetch builds a crossref.Client on the root (machine settings, cache)."""
    monkeypatch.undo()  # the autouse fixture's guard
    monkeypatch.setenv("CROSSREF_PLUS_TOKEN", "env-key")  # read before the keyring: the real one is never asked
    monkeypatch.setenv("CROSSREF_MAILTO", "me@example.org")
    client = authors._crossref_client(tmp_path, cache=False)
    assert type(client).__name__ == "Client" and client.cache_dir is None and client.root == tmp_path
    assert client.mode == "plus" and client.config.mailto == "me@example.org"
