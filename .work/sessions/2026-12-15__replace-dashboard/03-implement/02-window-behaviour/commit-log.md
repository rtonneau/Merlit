# Ticket 02: window-behaviour

**Status:** ✅ Done

## Local Test Result

`cargo test -p merlit-app`: 14 passed, 0 failed (geometry: restore, second monitor, off-screen, bigger than screen, default scaled and limited, maximised, damaged file; links: own address, other port, other site, new window; plus ticket 01's test). `cargo clippy -p merlit-app`: no warning in the crate.

By hand (debug build, port 7891, fixture copy and MERLIT_STATE_DIR in `.scratch/tests/2026-12-15__replace-dashboard/t02`, win32 calls to move/maximise/minimise/close): first start 1296x899 outer (1280x860 inner) centred; moved to 200,150 1000x700 then closed, restart came back at 200,150 1000x700; closed maximised, restart maximised, saved restore rect kept at 200,150; minimised from maximised then closed, restart maximised; a saved place at 5000,4000 and a damaged window.json both gave the default centred window. With the app open, POST /api/link/command `open_paper` and `view` worked on the App window (screen state returned `paper` and `view: Authors`). All windows closed, no merlit process left.

## Review Notes

Base: 5a80a382fe62338295486d6efc801bc12b261038. Pre-existing changes: only gps session files under .work/ (parent-owned). Correction passes used: 0.

- Size and position saved and restored (state folder `window.json`, physical pixels of the virtual desktop, so several monitors and scale factors use one set of numbers); off-screen place falls back to 1280x860 logical (scaled by the primary screen, limited to it) centred; a place on a screen but bigger than it is shrunk and moved inside. Done, tested above.
- External link: navigation handler and new-window handler in `window.rs`; decision in `links.rs` (own `host:port` stays, anything else goes to the default browser via rundll32 / `open`, http and https only; new windows always go out). Unit-tested only.
- MCP screen tools: no code needed, the webview is a normal Dashboard tab; verified by hand as above.
- Drop and picker: wry's drag-drop handler is not set (per ticket notes), so WebView2 keeps its HTML drop and file input.
- Found while testing: on Windows tao sends Moved before Resized sets the maximised flag, so reading the place at Moved saved the maximised rectangle as the normal one. Fixed by reading the place at MainEventsCleared.
- Added `serde` and `serde_json` (already in the workspace) to `crates/app/Cargo.toml`; Cargo.lock updated.
- Gap: the ORCID link click, the dropped PDF and the file picker were NOT checked by hand (see Blockers).

Parent acceptance: diff inspected. Through the webview's debugging port on the real Data root: a page with 493 formulas (0 KaTeX errors), 13 tables and its PDF pages render (screenshot kept out of git). On a fixture copy: a target=_blank link and a plain link to other sites leave the window on the Dashboard, and a PDF in an HTML drop event uploads. Left for the pull request's manual checks: a real drag from Explorer and the file picker. No independent review: tests pass, no security, migration or public API change.

## Blockers / Challenges

The Windows session was locked during the manual run (screenshots showed the lock screen), so no click or drag could be sent: the ORCID link in the Authors tab (scratch authors.toml with an ORCID was prepared), the dropped PDF upload and the file picker are unchecked by hand; the link decision is covered by unit tests only. Geometry position is outer, size is inner, so a clamp can leave up to a title bar of the window past a screen edge (noted in code comments of the design, acceptable).

## Commits

- 04a9409 feat(app): window place, external links and drops (ticket 02)

## Time Spent

12m (ticket-start.js to ticket-complete.js)
