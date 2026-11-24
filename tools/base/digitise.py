#!/usr/bin/env python3
"""Import WebPlotDigitizer (WPD) curve points into a paper's records.yaml as digitised records.

Usage: python tools/base/digitise.py FOLDER FIGURE.json|FIGURE.csv... --page N --type TYPE --x CONDITION
           --x-unit UNIT --y-unit UNIT [--figure NAME] [--source main|si] [--dataset NAME]...
           [--species TEXT | --reaction TEXT | --particle TEXT] [--note TEXT] [--snap-x X]... [--force]
           [--root ROOT]

FOLDER is a paper folder under ROOT/papers/ (or its card key). Each file is a WPD export: the project
as JSON (File > Export JSON, preferred: it carries the axis calibration) or the datasets as CSV
(the user should then keep the WPD project file next to it as the calibration evidence). It is copied to `papers/<folder>/digitised/<its file name>`
(tracked in git; an existing file with other content is refused without --force), and every point of
its datasets becomes one record appended to the paper's records.yaml (rewritten in canonical form,
so its comments are lost; records already holding the same figure file, dataset and point are
skipped, so an import can be repeated):

  id        the next free number of the record's type (max + 1, never a retired one)
  type      --type: gvalue (y is `g`), rate (y is `k`), beam (y is `energy`) or amount (y is `amount`)
  page      --page: the PDF page index of the figure (a marker page of the .lite.md, or of the SI
            text with --source si)
  figure    {name: --figure (default: the file's stem), file: <file name>}
  the text  `species` (gvalue, amount) / `reaction` / `particle`: the matching option, else the dataset's name
  y         the type's quantity, in --y-unit
  x         the condition named by --x (dose, time, dpp, ...), in --x-unit
  note      --note, when given (e.g. the read-off uncertainty), and for a snapped point
            "<x> read as X, snapped to V"

--snap-x V (repeatable) records at V a point read within 1% of the file's x range of V (SNAP_FRACTION),
for a calibration that put a nominal 0 kGy at -2.6 kGy.

The importer never sets `verified`: only a human who compared the calibration overlay of the WPD
project with the figure in the PDF does, by hand, in records.yaml. check.py (`digitised_errors`
below) fails a digitised record whose file is missing under `digitised/` or holds no point with the
record's value (relative tolerance 1e-6, the import copies the numbers) and x condition (the same,
or within SNAP_FRACTION of the file's x range, room for --snap-x).

The WPD export subset read here (nothing else of the format is interpreted, see `read_wpd`):

    {
      "axesColl":    [ {...} ],                        calibration exists: at least one axes
      "datasetColl": [ { "name": "OH",
                         "data": [ { "value": [x, y] },  the calibrated point: 2 finite numbers
                                   ... ] } ]
    }

A file without a non-empty `axesColl` is refused (its points would be raw pixels, not values), as
is a dataset with a point whose `value` is not two finite numbers. A dataset with no points is
skipped.

A CSV export (`read_wpd_csv`) is WPD's layout for several datasets: a first row of dataset names,
each above its X column with an empty cell above Y, a second row `X,Y,X,Y,...`, then the points;
a dataset with fewer points leaves its cells empty below them. It carries no calibration, so nothing can be checked about it
but its numbers.
"""
import argparse
import csv
import io
import json
import math
import re
import sys
from pathlib import Path

sys.path.insert(0, str(Path(__file__).resolve().parent))
import check  # noqa: E402
import records  # noqa: E402

DIGITISED_DIR = "digitised"
REL_TOL = 1e-6
# record type -> (the quantity holding the y value, the text field, the option naming that text)
TYPE_FIELDS = {
    "gvalue": ("g", "species", "species"),
    "rate": ("k", "reaction", "reaction"),
    "beam": ("energy", "particle", "particle"),
    "amount": ("amount", "species", "species"),
}
# a digitised x may sit this fraction of the file's x range away from its point: room for --snap-x
SNAP_FRACTION = 0.01


class DigitiseError(Exception):
    pass


def _finite_number(v):
    return isinstance(v, (int, float)) and not isinstance(v, bool) and math.isfinite(v)


def read_wpd(text):
    """{dataset name: [(x, y), ...]} of a WPD export (the subset in the module docstring), datasets
    without points left out. Raises DigitiseError for invalid JSON, a file without axis calibration
    or a malformed point."""
    try:
        doc = json.loads(text)
    except ValueError as e:
        raise DigitiseError(f"not valid JSON: {e}")
    if not isinstance(doc, dict):
        raise DigitiseError("not a WebPlotDigitizer export (the top level is not an object)")
    axes = doc.get("axesColl")
    if not isinstance(axes, list) or not axes:
        raise DigitiseError("no axis calibration (empty or missing axesColl): the points would be pixels, not values")
    datasets = doc.get("datasetColl")
    if not isinstance(datasets, list):
        raise DigitiseError("no datasetColl list")
    out = {}
    for i, ds in enumerate(datasets):
        name = ds.get("name") if isinstance(ds, dict) else None
        if not isinstance(name, str) or not name.strip():
            raise DigitiseError(f"datasetColl[{i}] has no name")
        if name in out:
            raise DigitiseError(f"two datasets are named '{name}'")
        data = ds.get("data")
        if not isinstance(data, list):
            raise DigitiseError(f"dataset '{name}' has no data list")
        points = []
        for j, p in enumerate(data):
            value = p.get("value") if isinstance(p, dict) else None
            if not (isinstance(value, list) and len(value) == 2 and all(_finite_number(c) for c in value)):
                raise DigitiseError(f"dataset '{name}', point {j}: value must be two finite numbers [x, y]")
            points.append((value[0], value[1]))
        if points:
            out[name] = points
    return out


def read_wpd_csv(text):
    """{dataset name: [(x, y), ...]} of a WPD CSV export of several datasets (the layout in the module
    docstring), datasets without points left out. Raises DigitiseError for a malformed file."""
    rows = [r for r in csv.reader(io.StringIO(text.lstrip("\ufeff"))) if any(c.strip() for c in r)]
    if len(rows) < 2:
        raise DigitiseError("a WPD CSV needs a row of dataset names, a row of X,Y headers and the points")
    width = max(len(r) for r in rows)
    names, heads = rows[0] + [""] * (width - len(rows[0])), rows[1] + [""] * (width - len(rows[1]))
    if width % 2:
        if any(len(r) == width and r[-1].strip() for r in rows):
            raise DigitiseError("a WPD CSV has two columns (X, Y) per dataset")
        width -= 1
    out, seen = {}, set()
    for c in range(0, width, 2):
        name = names[c].strip()
        if not name or names[c + 1].strip():
            raise DigitiseError(f"column {c + 1}: each dataset name sits above its X column, with an empty cell above Y")
        if (heads[c].strip().upper(), heads[c + 1].strip().upper()) != ("X", "Y"):
            raise DigitiseError(f"dataset '{name}': the second row must read X, Y under it")
        if name in seen:
            raise DigitiseError(f"two datasets are named '{name}'")
        seen.add(name)
        points = []
        for i, r in enumerate(rows[2:], start=3):
            cells = [(r[k].strip() if k < len(r) else "") for k in (c, c + 1)]
            if not any(cells):
                continue
            try:
                x, y = float(cells[0]), float(cells[1])
            except ValueError:
                raise DigitiseError(f"dataset '{name}', row {i}: X and Y must both be numbers")
            if not (math.isfinite(x) and math.isfinite(y)):
                raise DigitiseError(f"dataset '{name}', row {i}: X and Y must be finite")
            points.append((x, y))
        if points:
            out[name] = points
    return out


def read_points(name, text):
    """The points of a digitised file, read by its extension: .csv (read_wpd_csv), else JSON (read_wpd)."""
    return read_wpd_csv(text) if name.lower().endswith(".csv") else read_wpd(text)


def _close(a, b):
    return math.isclose(a, b, rel_tol=REL_TOL, abs_tol=0.0)


def digitised_errors(folder, doc):
    """Messages for the digitised records (those with a `figure`) of a validated records doc whose
    file is missing under `folder/digitised/`, is not a usable WPD export, or holds no point
    matching the record's value and one of its conditions."""
    out = []
    cache = {}
    for rec in doc.get("records") or []:
        figure = rec.get("figure")
        if not isinstance(figure, dict):
            continue
        where = f"line {rec['_keys'].get('figure', rec['_line'])}: {rec.get('id', 'record')}"
        path = Path(folder) / DIGITISED_DIR / figure["file"]
        if figure["file"] not in cache:
            if not path.is_file():
                cache[figure["file"]] = f"missing file {DIGITISED_DIR}/{figure['file']}"
            else:
                try:
                    cache[figure["file"]] = read_points(figure["file"], path.read_bytes().decode("utf-8"))
                except (DigitiseError, UnicodeDecodeError) as e:
                    cache[figure["file"]] = f"{DIGITISED_DIR}/{figure['file']}: {e}"
        data = cache[figure["file"]]
        if isinstance(data, str):
            out.append(f"{where}: {data}")
            continue
        field = TYPE_FIELDS.get(rec.get("type"))
        if field is None:
            out.append(f"{where}: a digitised record needs a value to match (rate, gvalue, beam or amount), not {rec.get('type')}")
            continue
        y = rec[field[0]]["value"]
        xs = [rec[c]["value"] for c in records.CONDITIONS if isinstance(rec.get(c), dict)]
        if not xs:
            out.append(f"{where}: a digitised record needs its x value in a condition (dose, time, dpp, ...)")
        elif not any(_close(py, y) and any(_x_matches(px, x, data) for x in xs) for pts in data.values() for px, py in pts):
            out.append(f"{where}: no point of {DIGITISED_DIR}/{figure['file']} matches {field[0]} {y} with a condition of "
                       f"{', '.join(str(x) for x in xs)}")
    return out


def _x_span(data):
    xs = [px for pts in data.values() for px, _ in pts]
    return max(xs) - min(xs) if xs else 0.0


def _x_matches(px, x, data):
    """x of a record matches the file's px: equal (relative 1e-6), or within SNAP_FRACTION of the
    file's x range, where a --snap-x import may have moved it."""
    return _close(px, x) or abs(px - x) <= SNAP_FRACTION * _x_span(data)


def _snap(x, snap_x, tol):
    """The --snap-x value within tol of x, else x."""
    for v in snap_x or ():
        if abs(x - v) <= tol:
            return v
    return x


def _next_numbers(recs, key):
    """{type: next free N} over the existing records (max + 1)."""
    top = {}
    for rec in recs:
        m = records.ID_RE.match(rec.get("id", "")) if isinstance(rec.get("id"), str) else None
        if m and m.group(1) == key:
            top[m.group(2)] = max(top.get(m.group(2), 0), int(m.group(3)))
    return top


def _same_point(rec, figure, text_field, text, x_name, x, y_name, y):
    return (rec.get("figure") == figure and rec.get(text_field) == text
            and isinstance(rec.get(x_name), dict) and isinstance(rec.get(y_name), dict)
            and _close(rec[x_name]["value"], x) and _close(rec[y_name]["value"], y))


def import_points(folder, files, *, page, kind, x_name, x_unit, y_unit, figure_name=None, source="main",
                  datasets=None, text=None, note=None, force=False, snap_x=None):
    """Import the WPD exports `files` into the paper folder `folder`; returns (added, skipped).
    Nothing is written when anything is wrong."""
    folder = Path(folder)
    if kind not in TYPE_FIELDS:
        raise DigitiseError(f"--type must be one of {', '.join(TYPE_FIELDS)}")
    if x_name not in records.CONDITIONS:
        raise DigitiseError(f"--x must be one of {', '.join(records.CONDITIONS)}")
    if figure_name is not None and len(files) > 1:
        raise DigitiseError("--figure names one figure: import one file per call")
    y_name, text_field, _ = TYPE_FIELDS[kind]
    card = folder / "card.md"
    fm = check.parse_frontmatter(card.read_text(encoding="utf-8")) if card.is_file() else None
    key = fm.get("key") if fm else None
    if not key:
        raise DigitiseError(f"{card}: no card key")
    doc, errors = records.load_records(folder)
    if errors:
        raise DigitiseError("records.yaml does not parse:\n  " + "\n  ".join(errors))
    if doc is None:
        doc = {"schema_version": records.SCHEMA_VERSION, "records": []}
    elif doc["schema_version"] != records.SCHEMA_VERSION:
        raise DigitiseError(f"records.yaml is schema {doc['schema_version']}: run `python tools/base/build.py migrate` first")
    doc = records.plain_doc(doc)
    numbers = _next_numbers(doc["records"], key)

    copies, added, skipped = [], 0, 0
    for src in files:
        src = Path(src)
        try:
            raw = src.read_bytes()
            points = read_points(src.name, raw.decode("utf-8"))
        except (OSError, UnicodeDecodeError, DigitiseError) as e:
            raise DigitiseError(f"{src}: {e}")
        if datasets:
            missing = [d for d in datasets if d not in points]
            if missing:
                raise DigitiseError(f"{src}: no dataset with points named {', '.join(missing)} (found: {', '.join(points) or 'none'})")
            points = {n: p for n, p in points.items() if n in datasets}
        if not points:
            raise DigitiseError(f"{src}: no dataset holds a point")
        name = src.name
        if not re.fullmatch(r"[^/\\\s.][^/\\\s]*\.(json|csv)", name):
            raise DigitiseError(f"{src}: the file name must be a plain name ending in .json or .csv, without spaces")
        target = folder / DIGITISED_DIR / name
        if target.is_file() and target.read_bytes() != raw and not force:
            raise DigitiseError(f"{target} exists with other content (use --force to replace it)")
        if not (target.is_file() and target.read_bytes() == raw):
            copies.append((target, raw))
        figure = {"name": figure_name or src.stem, "file": name}
        tol = SNAP_FRACTION * _x_span(points)
        for dataset, pts in points.items():
            label = text or dataset
            for x_read, y in pts:
                x = _snap(x_read, snap_x, tol)
                if any(_same_point(r, figure, text_field, label, x_name, x, y_name, y) for r in doc["records"]):
                    skipped += 1
                    continue
                numbers[kind] = numbers.get(kind, 0) + 1
                rec = {"id": f"{key}#{kind}-{numbers[kind]}", "type": kind, "page": page}
                if source != "main":
                    rec["source"] = source
                rec["figure"] = figure
                rec[text_field] = label
                rec[y_name] = {"value": y, "unit": y_unit}
                rec[x_name] = {"value": x, "unit": x_unit}
                notes = [note] if note else []
                if not _close(x, x_read):  # float noise (2000.0000000000002) is snapped silently
                    notes.append(f"{x_name} read as {x_read:.4g} {x_unit}, snapped to {x:g}")
                if notes:
                    rec["note"] = "; ".join(notes)
                doc["records"].append(rec)
                added += 1
    # validate what would be written, with the page markers of the paper's texts
    lite = folder / f"{folder.name}.lite.md"
    si = folder / f"{folder.name}.si.lite.md"
    text_out = records.dump_records(doc)
    parsed, errors = records.parse_records(text_out)
    if not errors:
        errors = records.validate_records(parsed, key, check.marker_pages(lite) if lite.is_file() else None,
                                          check.marker_pages(si) if si.is_file() else set())
    if errors:
        raise DigitiseError("the new records are invalid, nothing written:\n  " + "\n  ".join(errors))
    for target, raw in copies:
        target.parent.mkdir(parents=True, exist_ok=True)
        target.write_bytes(raw)
    (folder / records.RECORDS_NAME).write_bytes(text_out.encode("utf-8"))
    return added, skipped


def main(argv):
    ap = argparse.ArgumentParser(prog="digitise.py", description="Import WebPlotDigitizer curve points as digitised records.")
    ap.add_argument("folder", help="paper folder under ROOT/papers/, or its card key")
    ap.add_argument("files", nargs="+", metavar="FIGURE.json|FIGURE.csv", help="WPD export(s): JSON project or CSV")
    ap.add_argument("--page", type=int, required=True, help="PDF page index of the figure")
    ap.add_argument("--type", dest="kind", choices=sorted(TYPE_FIELDS), required=True)
    ap.add_argument("--x", dest="x_name", required=True, choices=records.CONDITIONS, help="condition holding the x value")
    ap.add_argument("--x-unit", required=True)
    ap.add_argument("--y-unit", required=True)
    ap.add_argument("--figure", help="figure name, e.g. 'Fig. 35' (default: the file's stem)")
    ap.add_argument("--source", choices=records.SOURCES, default="main")
    ap.add_argument("--dataset", action="append", help="import only this dataset (repeatable; default all)")
    for option in ("--species", "--reaction", "--particle"):
        ap.add_argument(option, help="text of the record (default: the dataset's name)")
    ap.add_argument("--note")
    ap.add_argument("--snap-x", type=float, action="append",
                    help="nominal x value (repeatable): a point read within 1%% of the file's x range of it is recorded at it")
    ap.add_argument("--force", action="store_true", help="replace a digitised/ file with other content")
    ap.add_argument("--root", default=str(check.REPO_ROOT))
    args = ap.parse_args(argv[1:])
    name = check.paper_by_key(args.root, args.folder)
    if name is None:
        print(f"error: no paper folder or key {args.folder} in {check.PAPERS_DIR}/")
        return 2
    text = getattr(args, TYPE_FIELDS[args.kind][2])
    others = [o for o in ("species", "reaction", "particle") if getattr(args, o) is not None and o != TYPE_FIELDS[args.kind][2]]
    if others:
        print(f"error: --{others[0]} does not go with --type {args.kind}")
        return 2
    try:
        added, skipped = import_points(
            Path(args.root) / check.PAPERS_DIR / name, args.files, page=args.page, kind=args.kind, x_name=args.x_name,
            x_unit=args.x_unit, y_unit=args.y_unit, figure_name=args.figure, source=args.source,
            datasets=args.dataset, text=text, note=args.note, force=args.force, snap_x=args.snap_x)
    except DigitiseError as e:
        print(f"error: {e}")
        return 1
    print(f"added {added} record(s), skipped {skipped} already present; none is verified "
          f"(set `verified` by hand after checking the calibration overlay against the PDF figure)")
    return 0


if __name__ == "__main__":
    sys.exit(main(sys.argv))
