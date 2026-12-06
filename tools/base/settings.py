#!/usr/bin/env python3
"""Machine settings: one tracked file per desktop, `env/<MACHINE>/settings.toml`.

MACHINE is the computer name, upper-cased (`COMPUTERNAME` on Windows, else the
host name). The file holds the paths that differ between desktops (ADR 0002):

    pdf_store = 'D:/Store/LiterArthur'   # the PDF store root
    pdfcraft_exe = 'C:/Program Files/ArtCraft/PdfCraft/pdfcraft.exe'
    default_ocr_cap = 0                       # Dashboard Tasks view pre-fill
    theme = 'dark'                            # Dashboard colour theme: system | light | dark (optional; absent = system)
    crossref_mailto = 'me@example.org'        # Contact e-mail for Crossref's free Polite pool (optional; ADR 0006)

`crossref_mailto` is not a secret: Crossref receives it with every request. `literarthur
crossref` and crossref.py read it, and lets the CROSSREF_MAILTO environment variable override it.

Edit it in the Dashboard's Settings view (gear icon) or by hand. Every tool reads
it through this module; apart from CROSSREF_MAILTO there is no environment-variable
fallback.

Usage: `literarthur settings` prints the file path and its values (the Rust command, `crates/cli`);
`python tools/base/settings.py` still does while Python tools import this module.
"""

import os
import socket
import sys
import tomllib
from pathlib import Path

REPO_ROOT = Path(__file__).resolve().parents[2]
ENV_DIR = "env"
FILE_NAME = "settings.toml"
STORE_LABEL = "<pdf_store>"  # how store paths are shown in output


class SettingsError(Exception):
    pass


def machine_name():
    return (os.environ.get("COMPUTERNAME") or socket.gethostname() or "unknown").strip().upper()


def settings_path(root=REPO_ROOT, machine=None):
    return Path(root) / ENV_DIR / (machine or machine_name()) / FILE_NAME


def load(root=REPO_ROOT, machine=None):
    """The settings dict; {} when the file does not exist."""
    path = settings_path(root, machine)
    if not path.is_file():
        return {}
    try:
        return tomllib.loads(path.read_text(encoding="utf-8"))
    except (tomllib.TOMLDecodeError, OSError) as e:
        raise SettingsError(f"cannot read {path}: {e}") from None


def get(name, root=REPO_ROOT, machine=None):
    """One setting, or a SettingsError naming the file to fix."""
    value = load(root, machine).get(name)
    if value is None or (isinstance(value, str) and not value.strip()):
        path = settings_path(root, machine)
        raise SettingsError(
            f"`{name}` is not set in {path}: set it in the Dashboard's Settings view (gear icon) or in that file")
    return value


def pdf_store(root=REPO_ROOT, machine=None):
    """The PDF store root as a Path (it must be set; it need not exist)."""
    return Path(str(get("pdf_store", root, machine)).strip())


def pdf_store_or_none(root=REPO_ROOT, machine=None):
    try:
        return pdf_store(root, machine)
    except SettingsError:
        return None


def main():
    path = settings_path()
    print(path)
    try:
        for k, v in load().items():
            print(f"  {k} = {v!r}")
    except SettingsError as e:
        print(e, file=sys.stderr)
        return 1
    return 0


if __name__ == "__main__":
    sys.exit(main())
