"""Duplicate checks: before the cost is approved (scan.py) and before the full OCR (mistral-ocr.py).

No network and no real PDF store: a fake Mistral client and a temporary base.
"""
import importlib.util
import json
import sys
from pathlib import Path
from types import SimpleNamespace

import pytest

REPO = Path(__file__).resolve().parent.parent
sys.path.insert(0, str(REPO / "tools" / "base"))
import dedup  # noqa: E402


def load(name, path):
    spec = importlib.util.spec_from_file_location(name, path)
    mod = importlib.util.module_from_spec(spec)
    spec.loader.exec_module(mod)
    return mod


converter = load("mistral_ocr_dedup", REPO / "tools" / "ocr" / "mistral-ocr.py")
scan = load("scan_dedup", REPO / ".claude" / "skills" / "ingest-papers" / "scan.py")

FOLDER = "2020_Gao_Kinetic_Model_PFAS_Electron_Beam"
TITLE = "Kinetic Model of Perfluoroalkyl Substances Removal via Electron Beam Irradiation"
OTHER = "Spatial tracking of molecular species in track structure simulations"


def add_card(root, folder=FOLDER, key="Gao_2020", title=TITLE, doi=""):
    d = root / "papers" / folder
    d.mkdir(parents=True)
    (d / "card.md").write_text(f'---\nkey: {key}\ntitle: "{title}"\ndoi: {doi or "      # none"}\n---\n',
                               encoding="utf-8")
    return d


@pytest.fixture
def root(tmp_path):
    (tmp_path / "papers").mkdir()
    add_card(tmp_path)
    add_card(tmp_path, "2023_Velten_Spatial", "Velten_2023", OTHER, "10.1016/j.radphyschem.2023.111194")
    return tmp_path


# ---- matching ------------------------------------------------------------------

def test_cards_read_title_and_empty_doi(root):
    records = {r.key: r for r in dedup.base_records(root / "papers")}
    assert records["Gao_2020"].doi is None and records["Gao_2020"].title == TITLE
    assert records["Velten_2023"].doi == "10.1016/j.radphyschem.2023.111194"


def test_local_match_by_own_doi(root):
    hits = dedup.match_text(["Some page https://doi.org/10.1016/J.RADPHYSCHEM.2023.111194."],
                            dedup.base_records(root / "papers"))
    assert [(r.key, why) for r, why in hits] == [("Velten_2023", "same DOI")]


def test_local_match_by_title_on_page_1_ignores_case_accents_and_breaks(root):
    page = "A Thesis\nKINETIC MODEL OF PERFLUOROALKYL SUB-\nSTANCES REMOVAL VIA ELECTRON BEAM IRRADIATION"
    hits = dedup.match_text([page], dedup.base_records(root / "papers"))
    assert [(r.key, why) for r, why in hits] == [("Gao_2020", "same title on page 1")]


def test_local_ignores_citations_on_later_pages_and_later_dois(root):
    pages = ["Own paper doi:10.1000/own and cites 10.1016/j.radphyschem.2023.111194", f"References: {TITLE}"]
    assert dedup.match_text(pages, dedup.base_records(root / "papers")) == []


def test_identity_match_needs_the_whole_title(root):
    records = dedup.base_records(root / "papers")
    assert dedup.match_identity(None, [TITLE.upper() + "."], records)[0][0].key == "Gao_2020"
    assert dedup.match_identity(None, ["Kinetic Model of Perfluoroalkyl Substances"], records) == []


def body(topic, n=120):
    return " ".join(f"{topic}{i}" for i in range(n))


AD = """# 2023 Radformation Developer Summit

Join us this year"""


def uncarded(root, markdowns):
    d = root / "papers" / "2024_New_paper" / "assets"
    d.mkdir(parents=True)
    (d / "ocr.json").write_text(json.dumps(doc(markdowns)), encoding="utf-8")


def test_same_text_as_a_folder_without_card_is_a_duplicate(root):
    uncarded(root, [body("alpha"), body("beta")])
    other_download = doc(["Downloaded by someone else " + body("alpha"), body("beta")])
    [(record, why)] = converter.same_text_as(root / "papers", None, other_download)
    assert (record.folder, record.key, why) == ("2024_New_paper", None, "same text on its first pages")


def test_a_shared_cover_page_heading_is_not_a_duplicate(root):
    """Two IOP papers share an ad heading on their cover pages: they are different papers."""
    uncarded(root, [AD, body("alpha")])
    assert converter.same_text_as(root / "papers", None, doc([AD, body("gamma")])) == []


def test_the_output_folder_is_not_compared_with_itself(root):
    uncarded(root, [body("alpha")])
    assert converter.same_text_as(root / "papers", root / "papers" / "2024_New_paper", doc([body("alpha")])) == []


def test_identical_to_a_stored_pdf(root, tmp_path):
    store = tmp_path / "store"
    kept = store / "papers" / FOLDER / "not_to_use"
    kept.mkdir(parents=True)
    (kept / "a.pdf").write_bytes(b"%PDF-1.7 same")
    pdf = root / "papers" / "loose.pdf"
    pdf.write_bytes(b"%PDF-1.7 same")
    other = root / "papers" / "other.pdf"
    other.write_bytes(b"%PDF-1.7 diff")  # same size, other content
    assert dedup.stored_copies([pdf, other], store) == {pdf: FOLDER}


# ---- scan.py --------------------------------------------------------------------

def test_scan_flags_duplicates_against_base_and_each_other(root, monkeypatch, capsys):
    for name in ("a.pdf", "b.pdf", "gao.pdf", "new.pdf"):
        (root / "papers" / name).write_bytes(b"%PDF-1.7 " + (b"twin" if name < "c" else name.encode()))
    texts = {"gao.pdf": [TITLE]}
    monkeypatch.setattr(dedup, "pdf_text", lambda p, pages=3: texts.get(p.name, ["nothing known here"]))
    assert scan.main(["--root", str(root), "--json"]) == 0
    rows = {r["name"]: r for r in json.loads(capsys.readouterr().out)["papers"]}
    assert rows["gao.pdf"]["duplicates"] == [f"likely Gao_2020 ({FOLDER}): same title on page 1"]
    assert "DUPLICATE? likely Gao_2020" in rows["gao.pdf"]["note"]
    assert rows["b.pdf"]["duplicates"] == ["identical file to a.pdf"]
    assert rows["a.pdf"]["duplicates"] == [] and rows["new.pdf"]["duplicates"] == []


def test_scan_says_when_a_check_could_not_run(root, monkeypatch, capsys):
    (root / "papers" / "x.pdf").write_bytes(b"%PDF-1.7 x")

    def missing(p, pages=3):
        raise dedup.NoText("pypdfium2 is not installed")

    monkeypatch.setattr(dedup, "pdf_text", missing)
    assert scan.main(["--root", str(root)]) == 0
    out = capsys.readouterr().out
    assert "pypdfium2 is not installed" in out and "PDF store not compared" in out


# ---- joining two OCR responses ----------------------------------------------------

def doc(markdowns, start=0, images=0):
    pages, n = [], 0
    for i, markdown in enumerate(markdowns):
        found = []
        for _ in range(images):
            name = f"img-{n}.jpeg"
            n += 1
            markdown += f"\n\n![{name}]({name})"
            found.append({"id": name, "image_base64": "aGVsbG8="})
        pages.append({"index": start + i, "markdown": markdown, "images": found})
    return {"pages": pages, "model": "m", "usage_info": {"pages_processed": len(pages), "doc_size_bytes": 9}}


def test_merge_renumbers_the_second_responses_figures():
    first, rest = doc(["one"], images=2), doc(["two", "three"], start=1, images=2)
    merged = converter.merge_responses(first, rest)
    ids = [i["id"] for p in merged["pages"] for i in p["images"]]
    assert ids == [f"img-{n}.jpeg" for n in range(6)]
    assert "![img-2.jpeg](img-2.jpeg)" in merged["pages"][1]["markdown"]
    assert "![img-3.jpeg](img-3.jpeg)" in merged["pages"][1]["markdown"]
    assert merged["usage_info"] == {"pages_processed": 3, "doc_size_bytes": 9}
    assert [p["index"] for p in merged["pages"]] == [0, 1, 2]
    assert rest["pages"][0]["images"][0]["id"] == "img-0.jpeg"  # inputs untouched


# ---- the guard in mistral-ocr.py ------------------------------------------------------

class FakeMistral:
    def __init__(self, markdowns):
        self.markdowns, self.requests, self.uploads, self.deleted = markdowns, [], 0, 0
        self.files = SimpleNamespace(upload=self._upload, delete=self._delete)
        self.ocr = SimpleNamespace(process=self._process)

    def _upload(self, **_):
        self.uploads += 1
        return SimpleNamespace(id="file-1")

    def _delete(self, **_):
        self.deleted += 1

    def _process(self, **request):
        self.requests.append(request.get("pages"))
        wanted = request.get("pages") or range(len(self.markdowns))
        full = doc([self.markdowns[i] for i in wanted])
        for page, index in zip(full["pages"], wanted):
            page["index"] = index
        return SimpleNamespace(model_dump_json=lambda by_alias: json.dumps(full))


def run(root, monkeypatch, markdowns, *flags, total=None):
    pdf = root / "papers" / "loose.pdf"
    pdf.write_bytes(b"%PDF-1.7 fake")
    client = FakeMistral(markdowns)
    monkeypatch.setattr(converter, "connect", lambda ui: client)
    monkeypatch.setattr(dedup, "pdf_page_count", lambda p: len(markdowns) if total is None else total)
    code = converter.main([str(pdf), "--no-resolve", "--no-color", *flags])
    return code, client, pdf


PAPER = [f"# {TITLE}\n\nRuilian Gao\n\nDecember 2020", "two", "three", "four", "five"]
NEW = ["# A brand new paper about radiolysis yields\n\nAnn Bee\n\n2024", "two", "three", "four", "five"]


def test_guard_stops_after_three_pages(root, monkeypatch, capsys):
    before = sorted(p.name for p in (root / "papers").iterdir())
    code, client, pdf = run(root, monkeypatch, PAPER)
    assert code == converter.EXIT_DUPLICATE == 3
    assert client.requests == [[0, 1, 2]] and client.deleted == 1
    assert pdf.is_file()
    assert sorted(p.name for p in (root / "papers").iterdir()) == sorted(before + ["loose.pdf"])
    out = capsys.readouterr()
    assert "Gao_2020" in out.out + out.err and "3 page(s) billed" in out.out + out.err


def test_probe_reads_a_heading_wrapped_inside_bold():
    """As the OCR wrote the Gao thesis's title page."""
    page = ("# **KINETIC MODEL OF PERFLUOROALKYL SUBSTANCES REMOVAL FROM  \n"
            "ENVIRONMENTAL MATRICES VIA ELECTRON BEAM IRRADIATION**\n\nA Thesis\n\nDecember 2020")
    _, titles = converter.probe_identity(doc([page]))
    assert ("KINETIC MODEL OF PERFLUOROALKYL SUBSTANCES REMOVAL FROM "
            "ENVIRONMENTAL MATRICES VIA ELECTRON BEAM IRRADIATION") in titles


def test_guard_converts_the_rest_without_paying_a_page_twice(root, monkeypatch):
    code, client, _ = run(root, monkeypatch, NEW)
    assert code == 0 and client.requests == [[0, 1, 2], [3, 4]] and client.uploads == 1
    [folder] = (root / "papers").glob("2024_*")
    raw = json.loads((folder / "assets" / "ocr.json").read_text(encoding="utf-8"))
    assert [p["index"] for p in raw["pages"]] == [0, 1, 2, 3, 4]
    assert raw["usage_info"]["pages_processed"] == 5


def test_guard_short_paper_needs_one_request(root, monkeypatch):
    code, client, _ = run(root, monkeypatch, NEW[:2])
    assert code == 0 and client.requests == [[0, 1]]


def test_allow_duplicate_converts_in_one_request(root, monkeypatch):
    code, client, _ = run(root, monkeypatch, PAPER, "--allow-duplicate")
    assert code == 0 and client.requests == [None]


def test_guard_off_when_the_user_picks_pages(root, monkeypatch):
    code, client, _ = run(root, monkeypatch, PAPER, "--pages", "0-1")
    assert client.requests == ["0-1"]


def test_guard_unknown_page_count_warns_and_converts(root, monkeypatch, capsys):
    pdf = root / "papers" / "loose.pdf"
    pdf.write_bytes(b"%PDF-1.7 fake")
    client = FakeMistral(NEW)
    monkeypatch.setattr(converter, "connect", lambda ui: client)

    def unknown(p):
        raise dedup.NoText("pypdfium2 is not installed")

    monkeypatch.setattr(dedup, "pdf_page_count", unknown)
    assert converter.main([str(pdf), "--no-resolve", "--no-color"]) == 0
    assert client.requests == [None]
    assert "Duplicate check before the full OCR skipped" in capsys.readouterr().out
