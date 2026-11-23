# OCR conversion scripts

This repository's own copy of the PDF to Markdown converter. Change it here,
through a gps session; the library's text is the output of these files.

| File | Role |
|---|---|
| `mistral-ocr.py` | PDF to paper folder (`.lite.md`, `assets/`, `not_to_use/`); `--from-json` rebuilds from `assets/ocr.json` with no new OCR |
| `mdtrim.py` | Makes the lite text from the full Markdown (used by both scripts) |
| `mistral-trim-md.py` | Standalone helper: trims an existing `.md` into `<name>_lite.md`, with no page markers; not part of the ingest |
| `mistralkey.py` | Reads the Mistral API key (`MISTRAL_API_KEY`, else the OS keyring); holds no secret |

In this base a paper's `.lite.md` is rebuilt with `python tools/base/build.py lite
<folder>` (from `assets/ocr.json`, with page markers and `corrections.yaml`), not
with `mistral-trim-md.py`. New PDFs are dropped loose in `papers/`;
`mistral-ocr.py` writes `papers/<stem>/` next to each one (see the
`ingest-papers` skill).

Needs: `python -m pip install --upgrade mistralai rich`.

## Origin

Copied on 2026-11-23 from the user's dotfiles, `scripts/shared/`, at dotfiles
commit `b6c414f`, unchanged. The dotfiles version stays the general-purpose
`mistral-ocr` command and is free to diverge; nothing here depends on it.
