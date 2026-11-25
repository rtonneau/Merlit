import importlib.util
from pathlib import Path

import pytest

TESTS = Path(__file__).resolve().parent
spec = importlib.util.spec_from_file_location("issues", TESTS.parent / "tools" / "base" / "issues.py")
issues = importlib.util.module_from_spec(spec)
spec.loader.exec_module(issues)
spec = importlib.util.spec_from_file_location("check", TESTS.parent / "tools" / "base" / "check.py")
check = importlib.util.module_from_spec(spec)
spec.loader.exec_module(check)


def test_file_issue_writes_open_issue(tmp_path):
    p = issues.file_issue(tmp_path, "2099_X_y", "t1", "Wrong value, p. 3!", "G is 2.8, not 28.", today="2026-01-02")
    assert p == tmp_path / "issues" / "2026-01-02_wrong-value-p-3.md"
    text = p.read_bytes().decode("utf-8")
    assert text.startswith("---\nstatus: open\npaper: 2099_X_y\ntask: t1\n---\n# Wrong value, p. 3!\n")
    assert "G is 2.8, not 28." in text and "\r" not in text
    assert check.issue_errors(tmp_path) == []


def test_file_issue_without_task(tmp_path):
    p = issues.file_issue(tmp_path, "2099_X_y", None, "No task", "body")
    assert "task:" not in p.read_text(encoding="utf-8")
    assert p.name.startswith(issues.date.today().isoformat())
    assert check.issue_errors(tmp_path) == []


def test_file_issue_collisions_get_suffix(tmp_path):
    names = [issues.file_issue(tmp_path, "p", "", "Same", "b", today="2026-01-02").name for _ in range(3)]
    assert names == ["2026-01-02_same.md", "2026-01-02_same-2.md", "2026-01-02_same-3.md"]


@pytest.mark.parametrize("paper,title,body", [("", "t", "b"), ("p", "", "b"), ("p", "t", "  "), ("a, b", "t", "b")])
def test_file_issue_rejects_bad_input(tmp_path, paper, title, body):
    with pytest.raises(ValueError):
        issues.file_issue(tmp_path, paper, None, title, body)
    assert not (tmp_path / "issues").exists()


def test_severity_defaults_to_error_and_warning_is_written(tmp_path):
    p = issues.file_issue(tmp_path, "p", None, "Err", "b")
    assert "severity" not in p.read_text(encoding="utf-8")
    p = issues.file_issue(tmp_path, "p", None, "Warn", "b", severity="warning")
    assert "severity: warning\n" in p.read_text(encoding="utf-8")
    with pytest.raises(ValueError):
        issues.file_issue(tmp_path, "p", None, "Bad", "b", severity="info")
