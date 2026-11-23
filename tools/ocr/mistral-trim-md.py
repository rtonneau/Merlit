"""Trim Mistral OCR markdown to make it lighter for an LLM.

Removes running headers/footers, and back matter (acknowledgements,
funding, declarations, references). Appendices are kept.

Usage: mistral-trim-md.py file.md [more.md ...]
Writes <name>_lite.md next to each input; originals are untouched.
"""

import pathlib
import sys

sys.path.insert(0, str(pathlib.Path(__file__).resolve().parent))
from mdtrim import trim  # noqa: E402


def main(paths):
    for a in paths:
        p = pathlib.Path(a)
        text = p.read_text(encoding="utf-8")
        out, removed, cut = trim(text)
        p.with_name(p.stem + "_lite.md").write_text(out, encoding="utf-8")
        saved = 100 * (len(text) - len(out)) // len(text)
        print(f"{p.name[:50]}: {len(text)} -> {len(out)} ({saved}% smaller)")
        print(f"    cut sections: {cut}")
        for s, c in removed.most_common(8):
            print(f"    x{c}  {s[:80]}")


if __name__ == "__main__":
    main(sys.argv[1:])
