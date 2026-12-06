# OCR conversion scripts

This repository's own copy of the PDF to Markdown converter. Change it here,
through a gps session; the library's text is the output of these files.

| File | Role |
|---|---|
| `mistral-ocr.py` | PDF to paper folder (`.lite.md`, `assets/`, `not_to_use/`); `--from-json` rebuilds from `assets/ocr.json` with no new OCR |
| `mdtrim.py` | Makes the lite text from the full Markdown (used by both scripts; `crates/core/src/mdtrim.rs` is its Rust port, which `literarthur build lite` uses) |
| `mistral-trim-md.py` | Standalone helper: trims an existing `.md` into `<name>_lite.md`, with no page markers; not part of the ingest |
| `mistralkey.py` | Reads the Mistral API key (`MISTRAL_API_KEY`, else the OS keyring); holds no secret |

In this base a paper's `.lite.md` is rebuilt with `literarthur build lite
<folder>` (from `assets/ocr.json`, with page markers and `corrections.yaml`; the converter's
pipeline ported to `crates/core/src/lite.rs`), not with `mistral-trim-md.py`. New PDFs are dropped loose in `papers/`;
`mistral-ocr.py` writes `papers/<stem>/` next to each one (see the
`ingest-papers` skill).

`mistral-ocr.py --si <pdf>` converts a paper's supplement (SI) PDF that sits inside its
paper folder: it writes `<folder>.si.lite.md` and `assets/ocr.si.json` there (no
rename, main text untouched) and moves the PDF to `not_to_use/<folder>.si.pdf`;
`--from-json` rebuilds from `assets/ocr.si.json`. The text equals what `literarthur build lite`
rebuilds.

Before the full OCR of a paper, `mistral-ocr.py` OCRs pages 1-3 and stops if the paper is already
in the base (duplicate guard: exit code 3, only those pages billed; `--allow-duplicate` skips it;
rules in `crates/core/src/dedup.rs`, run by `literarthur dedup` through `tools/base/dedup.py`, shared with the free check of the ingest skill's `scan.py`).
Otherwise it OCRs only the other pages and joins the two responses.

`mistral-ocr.py` reaches Crossref (the paper's identity, each reference's search and BibTeX) only
through `tools/base/crossref.py`, the base's shared Crossref client. It therefore uses this machine's
Crossref pool: the Metadata Plus API key when one is set, else the free Polite pool with the Contact
e-mail (`crossref_mailto` in the machine settings, or `CROSSREF_MAILTO`), else Public. It gets the
client's 429 backoff and rate-limit pacing, and its 30-day answer cache in `.scratch/cache/crossref/`
(`--no-cache` asks Crossref again). This makes the script depend on `tools/base/`, so it no longer runs
outside this repository.

Needs: `python -m pip install --upgrade mistralai rich`.

## Origin

Copied on 2026-11-23 from the user's dotfiles, `scripts/shared/`, at dotfiles
commit `b6c414f`, unchanged. The dotfiles version stays the general-purpose
`mistral-ocr` command and is free to diverge; nothing here depends on it.
