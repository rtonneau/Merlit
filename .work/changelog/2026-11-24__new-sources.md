---
bump: minor
floor: minor
---
- Records schema v2: optional `source: si` for supplement values and `figure` for digitised points; `build.py migrate` upgrades existing files.
- Paper supplements: `mistral-ocr.py --si` ingests an SI PDF into the paper's folder as `<folder>.si.lite.md`, rebuilt and checked like the main text, cited as "SI p. N"; `page.py --si` opens SI pages.
- WebPlotDigitizer import: `tools/base/digitise.py` turns JSON or CSV exports into digitised records, with `--snap-x` for nominal x values; `check.py` checks each digitised record against its file.
- New `amount` record type (species + mass, concentration or fraction).
- Chappuis_2024: SI Table S1 (63 reactions) added as verified rate records.
- Gao_2020: Fig. 35 measured amounts (40 points) added as digitised, verified records.
