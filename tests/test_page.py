import importlib.util
import sys
from pathlib import Path

import pytest

pdfium = pytest.importorskip("pypdfium2")

TOOLS = Path(__file__).resolve().parent.parent / "tools"
sys.path.insert(0, str(TOOLS / "base"))


def load(name, path):
    spec = importlib.util.spec_from_file_location(name, path)
    mod = importlib.util.module_from_spec(spec)
    spec.loader.exec_module(mod)
    return mod


page = load("page", TOOLS / "base" / "page.py")
settings = page.settings
FOLDER = "2099_Testauthor_synthetic_paper"
KEY = "Testauthor_2099"


def set_store(root, store):
    """Write the machine settings of a test repo root with its pdf_store (None: no file)."""
    path = settings.settings_path(root)
    if store is None:
        path.unlink(missing_ok=True)
        return
    path.parent.mkdir(parents=True, exist_ok=True)
    path.write_text(f"pdf_store = '{Path(store).as_posix()}'\n", encoding="utf-8")


@pytest.fixture
def env(tmp_path, monkeypatch):
    """(fake repo root, fake store root) with a 3-page PDF for KEY."""
    repo = tmp_path / "repo"
    (repo / "papers" / FOLDER).mkdir(parents=True)
    (repo / "papers" / FOLDER / "card.md").write_text(
        f"---\nkey: {KEY}\nyear: 2099\ntitle: Synthetic\n---\n", encoding="utf-8")
    store = tmp_path / "store"
    pdf_dir = store / "papers" / FOLDER / "not_to_use"
    pdf_dir.mkdir(parents=True)
    doc = pdfium.PdfDocument.new()
    for _ in range(3):
        doc.new_page(200, 300)
    doc.save(str(pdf_dir / "synthetic.pdf"))
    doc.close()
    set_store(repo, store)
    monkeypatch.setattr(tempfile_dir(), "gettempdir", lambda: str(tmp_path / "tmp"), raising=False)
    (tmp_path / "tmp").mkdir()
    return repo, store


def tempfile_dir():
    return page.tempfile


def test_prints_pdf_path_and_page(env, capsys):
    repo, store = env
    assert page.main(["page.py", KEY, "2", str(repo)]) == 0
    out = capsys.readouterr().out
    assert str(store / "papers" / FOLDER / "not_to_use" / "synthetic.pdf") in out
    assert "PDF p. 2 of 3" in out
    assert "PNG" not in out


@pytest.mark.parametrize("n", ["0", "4"])
def test_page_out_of_range_is_refused(env, capsys, n):
    repo, _ = env
    assert page.main(["page.py", KEY, n, str(repo)]) == 1
    assert "out of range" in capsys.readouterr().err


def test_missing_env_is_refused(env, monkeypatch, capsys):
    repo, _ = env
    set_store(repo, None)
    assert page.main(["page.py", KEY, "1", str(repo)]) == 1
    assert "pdf_store" in capsys.readouterr().err


def test_unknown_key_and_missing_pdf_are_refused(env, capsys):
    repo, store = env
    assert page.main(["page.py", "Nobody_1900", "1", str(repo)]) == 1
    assert "no paper with key" in capsys.readouterr().err
    (store / "papers" / FOLDER / "not_to_use" / "synthetic.pdf").unlink()
    assert page.main(["page.py", KEY, "1", str(repo)]) == 1
    assert "no PDF" in capsys.readouterr().err


def test_png_is_rendered_to_temp_dir(env, capsys, tmp_path):
    repo, _ = env
    assert page.main(["page.py", KEY, "3", "--png", str(repo)]) == 0
    line = next(ln for ln in capsys.readouterr().out.splitlines() if ln.startswith("PNG: "))
    png = Path(line[5:])
    assert png.is_file() and png.parent == tmp_path / "tmp"
    assert KEY in png.name and "p3" in png.name
    assert png.read_bytes()[:8] == b"\x89PNG\r\n\x1a\n"


def add_si_pdf(store, pages=2):
    doc = pdfium.PdfDocument.new()
    for _ in range(pages):
        doc.new_page(200, 300)
    doc.save(str(store / "papers" / FOLDER / "not_to_use" / "synthetic.si.pdf"))
    doc.close()


def test_si_flag_resolves_the_supplement_pdf(env, capsys):
    repo, store = env
    add_si_pdf(store)
    assert page.main(["page.py", KEY, "2", "--si", str(repo)]) == 0
    out = capsys.readouterr().out
    assert str(store / "papers" / FOLDER / "not_to_use" / "synthetic.si.pdf") in out
    assert "SI p. 2 of 2" in out
    # without --si the main PDF is still found, although a supplement sits next to it
    assert page.main(["page.py", KEY, "3", str(repo)]) == 0
    out = capsys.readouterr().out
    assert "synthetic.pdf" in out and "synthetic.si.pdf" not in out and "PDF p. 3 of 3" in out


def test_si_page_out_of_range_and_missing_supplement_are_refused(env, capsys):
    repo, store = env
    assert page.main(["page.py", KEY, "1", "--si", str(repo)]) == 1
    assert "no supplement PDF" in capsys.readouterr().err
    add_si_pdf(store)
    assert page.main(["page.py", KEY, "3", "--si", str(repo)]) == 1
    assert "out of range" in capsys.readouterr().err


def test_si_png_name_differs_from_the_main_one(env, capsys, tmp_path):
    repo, store = env
    add_si_pdf(store)
    assert page.main(["page.py", KEY, "2", "--si", "--png", str(repo)]) == 0
    line = next(ln for ln in capsys.readouterr().out.splitlines() if ln.startswith("PNG: "))
    assert "_si_p2" in Path(line[5:]).name and Path(line[5:]).is_file()
