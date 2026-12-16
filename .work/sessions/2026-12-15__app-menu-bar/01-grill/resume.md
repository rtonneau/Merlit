# Session: app-menu-bar

**Date:** 2026-12-15T20:55:21.230Z
**Status:** Grill phase complete
**Size:** Standard

## Problem Statement

`merlit app` shows the Dashboard in its own window, but that window has no menu bar: on Windows none at all, on macOS only Merlit (Quit) and Edit. A standalone app needs its own File, Edit, View, Tools and Help menus.

## Context & Constraints

- **Current behavior:** Navigation is the page header (seven views, Add papers, the Settings gear, the Data root path, the Dashboard link badge), the same in the browser and in the App window. Check, build, embed and data update exist on the command line only. A new Data root is used from the next start.
- **Pain point:** The app looks and works like a browser page without a browser: no usual commands, shortcuts, zoom, full screen, About or way to report a bug, and the base cannot be maintained from it.
- **Dependencies:** Keep the browser version (`merlit dashboard`) with its header. Keep the close check (running work, unsaved input), one App window, and the join of a running Dashboard. Agents get no new power through the Dashboard link. The repository is public: no personal data in a bug report.
- **Tech stack:** Rust, `tao` 0.38, `wry` 0.58 (WebView2, WKWebView), `muda` 0.21 (already used on macOS), `rfd`; axum; Svelte 5 and Vite.

## Success Metrics

- The App window has the File, Edit, View, Tools and Help menus, native on Windows and macOS, and each item does what it names.
- Each shortcut runs its command exactly once, with the keyboard focus in the page or not.
- The App window has the Status bar and no header; a browser tab keeps its header, with a Maintenance tab added.
- The four Maintenance commands run from the Maintenance view, with progress and the last result.
- Open library folder restarts Merlit on the chosen folder, after the questions of a close.
- Report a bug opens a GitHub issue form with only the version and the operating system filled in.

## Architecture & Approach

**Menu bar.** Native, with `muda` on Windows and macOS (macOS also has the Merlit menu with About, Settings and Quit).

- File: Add papers… (Ctrl+O), Open library folder…, Show library in Explorer/Finder, Settings (Ctrl+,), Exit.
- Edit: Undo, Redo, Cut, Copy, Paste, Select all, Find in library (Ctrl+F).
- View: Library, Issues, Tasks, Tags, Authors, Semantic, Maintenance (Ctrl+1 to Ctrl+7); Theme (System, Light, Dark); Reload (F5); Zoom in, out, reset; Full screen (F11).
- Tools: Scan for new PDFs, Make tasks from decided issues, Fetch author details, Check the base, Rebuild generated files, Update semantic vectors…, Update library templates…, Pause/Resume agent link.
- Help: Documentation, Report a bug…, About Merlit.

Cmd replaces Ctrl on macOS. Items that act on the page are sent to it as named commands; the page runs the same code as its buttons. Window items (zoom, full screen, exit, library folder, links, About) are handled by the app crate. On Windows the webview takes the keyboard, so the page also listens for the shortcuts and sends the command on; a command runs once whichever side saw the key.

**Status bar.** In the App window the header is replaced by a thin bar at the bottom: Data root, open Issues (red when one is an error), queued Tasks, Dashboard link. Agent notices and the out-of-date message show at the top only when there is one.

**Maintenance view.** An eighth view, in the browser too, with four Maintenance commands: check the base, rebuild the generated files (index, bib, records database), update the Vector cache, update the template files. Each has Run, progress and its last result; a check error links to its paper. Vectors and templates ask first. The server runs them, one at a time; those that write are refused under a Batch or an Ingest run. The routes are closed to agents.

**Open library folder.** Folder window, then the close check, then the User config is written and Merlit restarts itself. A cancel at any step changes nothing. Refused with the reason when `--data` or `MERLIT_DATA` names the Data root, or when the window joined a running `merlit dashboard`.

**Report a bug.** Opens the browser on a new GitHub issue with a bug form (`.github/ISSUE_TEMPLATE/`), label `bug`, the Merlit version and the operating system prefilled.

## Assumptions & Trade-offs

- A native menu looks like the system, not like the Merlit brand; in return Alt keys and accessibility come from the system.
- Without tabs, changing view takes the menu or a shortcut; Issues and Tasks stay one click away in the Status bar.
- A Maintenance command belongs to the server process and stops with it; the close question says so.
- A view change or a reload from the menu asks first when input is unsaved.
- Zoom is remembered per machine, in the state folder.
- Not included: recent libraries, shortcuts the user can change, a window on Linux.

## Open Questions

None.

## Notes

- Glossary terms added: Menu bar, Status bar, Maintenance command.
- The user asked during the grill for a bug report item that links to GitHub.
- The repository has GitHub issues on and a `bug` label, but no issue template.
- `dashboard/src/link.rs` has a table test that names every route: new routes must be added there as closed.
