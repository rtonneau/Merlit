import importlib.util
import shutil
from pathlib import Path

import pytest

TESTS = Path(__file__).resolve().parent
FIXTURE = TESTS / "fixture"
spec = importlib.util.spec_from_file_location("check", TESTS.parent / "tools" / "base" / "check.py")
check = importlib.util.module_from_spec(spec)
spec.loader.exec_module(check)

PAPER = "papers/2099_Testauthor_synthetic_paper"
LITE = "2099_Testauthor_synthetic_paper.lite.md"


@pytest.fixture
def root(tmp_path):
    dst = tmp_path / "base"
    shutil.copytree(FIXTURE, dst)
    return dst


def paper(root):
    return root / PAPER


def edit_card(root, old, new):
    card = paper(root) / "card.md"
    text = card.read_text(encoding="utf-8")
    assert old in text
    card.write_text(text.replace(old, new), encoding="utf-8")
    return card


def test_fixture_passes():
    errors, n = check.check(FIXTURE)
    assert errors == [] and n == 1


def test_bad_tag(root):
    edit_card(root, "[flash, radiolysis, review]", "[flash, notatag]")
    errors, _ = check.check(root)
    assert any("card.md" in e and "notatag" in e for e in errors)


def test_tags_file_missing(root):
    (root / "tags.toml").unlink()
    errors, _ = check.check(root)
    assert any("tags.toml" in e and "no tag list" in e for e in errors)


@pytest.mark.parametrize("body", ["[tags\nflash = ''", "[tags]\nBad_Name = ''", "[tags]\nflash = 3", "x = 1"])
def test_tags_file_malformed(root, body):
    (root / "tags.toml").write_text(body, encoding="utf-8")
    errors, _ = check.check(root)
    assert any("tags.toml" in e for e in errors)


def test_tag_table_keeps_file_order_and_descriptions(root):
    (root / "tags.toml").write_text('[tags]\nzeta = "last letter"\nalpha = ""\n', encoding="utf-8")
    assert list(check.load_tag_table(root).items()) == [("zeta", "last letter"), ("alpha", "")]


def test_missing_field(root):
    edit_card(root, "doi: 10.0000/fixture.2099.001\n", "")
    errors, _ = check.check(root)
    assert any("card.md" in e and "missing field 'doi'" in e for e in errors)


def test_missing_added(root):
    edit_card(root, "added: 2026-11-23\n", "")
    errors, _ = check.check(root)
    assert any("card.md" in e and "missing field 'added'" in e for e in errors)


@pytest.mark.parametrize("bad", ["2026-13-01", "2026-02-30", "26-11-23", "yesterday"])
def test_bad_added(root, bad):
    edit_card(root, "added: 2026-11-23", f"added: {bad}")
    errors, _ = check.check(root)
    assert any("card.md" in e and f"bad added date '{bad}'" in e for e in errors)


def test_duplicate_key(root):
    other = root / "papers" / "2099_Testauthor_copy"
    shutil.copytree(paper(root), other)
    (other / LITE).rename(other / "2099_Testauthor_copy.lite.md")
    errors, _ = check.check(root)
    assert any("duplicate key" in e and "card.md" in e for e in errors)


def test_bad_key_shape(root):
    edit_card(root, "key: Testauthor_2099", "key: testauthor2099")
    errors, _ = check.check(root)
    assert any("card.md" in e and "key shape" in e for e in errors)


def test_misnamed_lite(root):
    (paper(root) / LITE).rename(paper(root) / "wrong_name.lite.md")
    errors, _ = check.check(root)
    assert any(LITE in e for e in errors)


def test_missing_assets(root):
    shutil.rmtree(paper(root) / "assets")
    errors, _ = check.check(root)
    assert any("assets" in e for e in errors)


def test_obsolete_topic_field(root):
    edit_card(root, "tags: [", "topic: UHDR\ntags: [")
    errors, _ = check.check(root)
    assert any("card.md" in e and "obsolete field 'topic'" in e and "Primary tag" in e for e in errors)


def test_empty_tags(root):
    edit_card(root, "tags: [flash, radiolysis, review]", "tags: []")
    errors, _ = check.check(root)
    assert any("card.md" in e and "missing field 'tags'" in e for e in errors)


def test_legacy_topic_folder(root):
    (root / "UHDR").mkdir()
    errors, _ = check.check(root)
    assert any("legacy topic folder" in e and "UHDR" in e for e in errors)


def test_paper_folder_outside_papers(root):
    shutil.copytree(paper(root), root / "stray" / "2099_Testauthor_synthetic_paper")
    errors, _ = check.check(root)
    assert any("stray" in e and "outside papers/" in e for e in errors)


def test_topic_level_inside_papers(root):
    nested = root / "papers" / "UHDR"
    nested.mkdir()
    shutil.move(str(paper(root)), str(nested / "2099_Testauthor_synthetic_paper"))
    errors, _ = check.check(root)
    assert any("UHDR" in e and "card.md" in e and "flat" in e for e in errors)


def test_missing_papers_dir(root):
    shutil.rmtree(root / "papers")
    errors, n = check.check(root)
    assert n == 0 and any("missing papers/ directory" in e for e in errors)


def test_main_exit_codes(root, capsys):
    assert check.main(["check.py", str(root)]) == 0
    edit_card(root, "[flash, radiolysis, review]", "[bogus]")
    assert check.main(["check.py", str(root)]) == 1
    assert "card.md" in capsys.readouterr().out


TASK = "tasks/example_task.md"


def edit_task(root, old, new):
    f = root / TASK
    text = f.read_text(encoding="utf-8")
    assert old in text
    f.write_text(text.replace(old, new), encoding="utf-8")
    return f


def test_fixture_task_exists():
    assert (FIXTURE / TASK).is_file()


def test_no_tasks_dir_is_valid(root):
    shutil.rmtree(root / "tasks")
    errors, _ = check.check(root)
    assert errors == []


def test_tasks_readme_ignored(root):
    (root / "tasks" / "README.md").write_text("# Tasks\n", encoding="utf-8")
    errors, _ = check.check(root)
    assert errors == []


def test_task_no_frontmatter(root):
    (root / TASK).write_text("just text\n", encoding="utf-8")
    errors, _ = check.check(root)
    assert any("example_task.md" in e and "no frontmatter" in e for e in errors)


ALLOWED = "allowed: [papers/2099_Testauthor_synthetic_paper/card.md, notes/*.md]"


@pytest.mark.parametrize("old,new,msg", [
    ("status: queued\n", "", "missing field 'status'"),
    ("status: queued", "status: waiting", "bad status 'waiting'"),
    ("paper: 2099_Testauthor_synthetic_paper\n", "", "missing field 'paper'"),
    (ALLOWED + "\n", "", "missing field 'allowed'"),
    (ALLOWED, "allowed: []", "missing field 'allowed'"),
    (ALLOWED, "allowed: notes/*.md", "'allowed' must be a list"),
    ("done: [python tools/base/check.py]\n", "", "missing field 'done'"),
    ("done: [python tools/base/check.py]", "done: pytest", "'done' must be a list"),
    ("ocr_pages: 0\n", "", "missing field 'ocr_pages'"),
    ("ocr_pages: 0", "ocr_pages: -1", "bad ocr_pages '-1'"),
    ("ocr_pages: 0", "ocr_pages: many", "bad ocr_pages 'many'"),
    ("web: [doi.org]", "web: doi.org", "'web' must be a list"),
    ("Read the card and write a short note about the paper.\n", "", "empty body"),
])
def test_invalid_task_field(root, old, new, msg):
    edit_task(root, old, new)
    errors, _ = check.check(root)
    assert any("example_task.md" in e and msg in e for e in errors), errors


def test_task_web_optional(root):
    edit_task(root, "web: [doi.org]\n", "")
    errors, _ = check.check(root)
    assert errors == []


ISSUE = "issues/example_issue.md"


def edit_issue(root, old, new):
    f = root / ISSUE
    text = f.read_text(encoding="utf-8")
    assert old in text
    f.write_text(text.replace(old, new), encoding="utf-8")
    return f


def test_fixture_issue_exists():
    assert (FIXTURE / ISSUE).is_file()


def test_no_issues_dir_is_valid(root):
    shutil.rmtree(root / "issues")
    errors, _ = check.check(root)
    assert errors == []


def test_issues_readme_ignored(root):
    (root / "issues" / "README.md").write_text("# Issues\n", encoding="utf-8")
    errors, _ = check.check(root)
    assert errors == []


def test_issue_no_frontmatter(root):
    (root / ISSUE).write_text("just text\n", encoding="utf-8")
    errors, _ = check.check(root)
    assert any("example_issue.md" in e and "no frontmatter" in e for e in errors)


@pytest.mark.parametrize("old,new,msg", [
    ("status: open\n", "", "missing field 'status'"),
    ("status: open", "status: waiting", "bad status 'waiting'"),
    ("paper: 2099_Testauthor_synthetic_paper\n", "", "missing field 'paper'"),
    ("task: example_task", "task: [a, b]", "'task' must be a single value"),
    ("task: example_task", "task:", "'task' must be a single value"),
    ("task: example_task", "task: example_task\nseverity: info", "bad severity 'info'"),
    ("# Example issue\n\nA value in the synthetic paper looks wrong.\n", "", "empty body"),
])
def test_invalid_issue_field(root, old, new, msg):
    edit_issue(root, old, new)
    errors, _ = check.check(root)
    assert any("example_issue.md" in e and msg in e for e in errors), errors


@pytest.mark.parametrize("status", ["open", "decided", "done"])
def test_issue_statuses(root, status):
    edit_issue(root, "status: open", f"status: {status}")
    errors, _ = check.check(root)
    assert errors == []


@pytest.mark.parametrize("severity", ["error", "warning"])
def test_issue_severities(root, severity):
    edit_issue(root, "task: example_task", f"task: example_task\nseverity: {severity}")
    errors, _ = check.check(root)
    assert errors == []


def test_issue_task_optional(root):
    edit_issue(root, "task: example_task\n", "")
    errors, _ = check.check(root)
    assert errors == []


DECISION = "\n## Decision\n\n**Ruling (user, 2026-11-24):** Checked against the PDF.\n"


def decide_issue(root, extra=DECISION, status="decided"):
    f = root / ISSUE
    text = f.read_text(encoding="utf-8").replace("status: open", f"status: {status}")
    f.write_text(text.rstrip("\n") + "\n" + extra, encoding="utf-8")


@pytest.mark.parametrize("status", ["decided", "done"])
def test_issue_decision_section_is_valid(root, status):
    decide_issue(root, status=status)
    errors, _ = check.check(root)
    assert errors == []


def test_issue_decision_is_what_the_dashboard_writes(root):
    # status flipped in place, section appended, everything else untouched
    decide_issue(root)
    text = (root / ISSUE).read_text(encoding="utf-8")
    assert text.startswith("---\nstatus: decided\npaper:")
    assert text.endswith("\n\n## Decision\n\n**Ruling (user, 2026-11-24):** Checked against the PDF.\n")
    assert check.check(root)[0] == []


def test_issue_decision_on_open_issue(root):
    decide_issue(root, status="open")
    errors, _ = check.check(root)
    assert any("example_issue.md" in e and "on an open issue" in e for e in errors), errors


@pytest.mark.parametrize("extra,msg", [
    ("\n## Decision\n", "empty '## Decision' section"),
    ("\n## Decision\n\n   \n", "empty '## Decision' section"),
    (DECISION + DECISION, "more than one '## Decision' section"),
])
def test_issue_decision_malformed(root, extra, msg):
    decide_issue(root, extra)
    errors, _ = check.check(root)
    assert any("example_issue.md" in e and msg in e for e in errors), errors


def test_issue_decision_in_code_fence_is_not_a_section(root):
    decide_issue(root, "\n```\n## Decision\n```\n")
    errors, _ = check.check(root)
    assert errors == []


def test_issue_decided_without_decision_section_is_valid(root):
    edit_issue(root, "status: open", "status: decided")
    errors, _ = check.check(root)
    assert errors == []


def test_list_items_keep_inner_quotes():
    fm = check.parse_frontmatter('---\ndone: [python -c "raise SystemExit(3)", "quoted", \'single\']\n---\n')
    assert fm["done"] == ['python -c "raise SystemExit(3)"', "quoted", "single"]


def test_paper_option_accepts_card_key(root, capsys):
    assert check.main(["check.py", str(root), "--paper", "Testauthor_2099"]) == 0
    assert check.main(["check.py", str(root), "--paper", "Nobody_1900"]) == 2
    assert "no paper folder or key" in capsys.readouterr().out


V2_RECORD = ("schema_version: 2\nrecords:\n  - id: Testauthor_2099#finding-1\n    type: finding\n    page: 2\n"
             "    statement: \"A claim.\"\n")


def put_records(root, text):
    (paper(root) / "records.yaml").write_bytes(text.encode("utf-8"))


def record_errors(root):
    return [str(e) for e in check.records_errors(paper(root), "Testauthor_2099")]


def test_v1_records_are_refused_with_the_migrate_hint(root):
    put_records(root, V2_RECORD.replace("schema_version: 2", "schema_version: 1"))
    errors = record_errors(root)
    assert len(errors) == 1 and "unsupported schema_version 1" in errors[0] and "literarthur build migrate" in errors[0]


def test_v2_source_and_figure_fields_are_validated(root):
    put_records(root, V2_RECORD)
    assert record_errors(root) == []
    put_records(root, V2_RECORD + "    source: main\n    figure: {name: \"Fig. 1\", file: \"fig-1.json\"}\n")
    # the shape is fine; reading the file is `literarthur digitise-check`'s (crates/core/src/digitise.rs)
    assert [e for e in record_errors(root) if "missing file digitised/fig-1.json" not in e] == []
    put_records(root, V2_RECORD + "    source: appendix\n")
    assert any("unknown source 'appendix'" in e for e in record_errors(root))
    put_records(root, V2_RECORD + "    figure: {name: \"Fig. 1\", file: \"a/fig-1.json\"}\n")
    assert any("figure file must be" in e for e in record_errors(root))


SI_RECORD = V2_RECORD + "    source: si\n"


def test_si_records_are_checked_against_the_si_markers(root):
    put_records(root, SI_RECORD)  # the fixture SI has markers 1 and 2: page 2 is fine
    assert record_errors(root) == []
    put_records(root, SI_RECORD.replace("page: 2", "page: 9"))
    errors = record_errors(root)
    assert len(errors) == 1 and "page 9 has no '<!-- page 9 -->' marker in the SI text" in errors[0]
    # a main record is judged against the main text, not the SI
    put_records(root, V2_RECORD.replace("page: 2", "page: 9"))
    assert "marker in the .lite.md" in record_errors(root)[0]


def test_si_record_verified_page_is_checked_against_the_si_markers(root):
    put_records(root, SI_RECORD + "    verified: {date: 2026-11-24, page: 9}\n")
    errors = record_errors(root)
    assert len(errors) == 1 and "SI text" in errors[0] and "verified" in errors[0]


def test_si_record_in_a_paper_without_si_text(root):
    (paper(root) / "2099_Testauthor_synthetic_paper.si.lite.md").unlink()
    put_records(root, SI_RECORD)
    assert any("SI text" in e for e in record_errors(root))
    put_records(root, V2_RECORD)  # main records are unaffected
    assert record_errors(root) == []


def test_digitised_records_are_checked_against_their_file_by_the_cli(root):
    # test_digitise.py's check tests are cargo tests (crates/core/src/digitise.rs); this one covers the call
    (paper(root) / "digitised").mkdir()
    shutil.copy(Path(__file__).parent / "fixture" / "wpd" / "fig-1.json", paper(root) / "digitised" / "fig-1.json")
    text = ("schema_version: 2\nrecords:\n  - id: Testauthor_2099#gvalue-1\n    type: gvalue\n    page: 2\n"
            "    figure: {name: \"Fig. 1\", file: \"fig-1.json\"}\n    species: OH\n    g: {value: %s, unit: u}\n"
            "    dose: {value: 4.2341567, unit: Gy}\n")
    put_records(root, text % "2.7183")
    assert record_errors(root) == []
    put_records(root, text % "2.8")
    errors = record_errors(root)
    assert len(errors) == 1 and "no point of digitised/fig-1.json matches g 2.8" in errors[0]
    assert errors[0].startswith(str(paper(root) / "records.yaml") + ": line ")
