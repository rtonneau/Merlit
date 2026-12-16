# Implementation Plan

**Session:** app-menu-bar
**Date:** 2026-12-15T21:02:20.875Z

## Strategy

Build the part that has no window first: the server runs the Maintenance commands (ticket 1), then their view in the page (ticket 2), which the browser version gets at once. Then the native menu bar with its command channel to the page (ticket 3). Its shortcuts, zoom and full screen follow (ticket 4). Only once the menus reach every view does the Status bar replace the header (ticket 5). The items that leave the page come last: Help with the bug report (ticket 6), and Open library folder with the restart (ticket 7).

## Tickets Overview

- **Ticket 1:** The Dashboard server runs the four Maintenance commands, one at a time, with progress and last result.
- **Ticket 2:** The Maintenance view, in the browser and the App window.
- **Ticket 3:** The native menu bar with File, Edit, View and Tools, and its command channel to the page.
- **Ticket 4:** The shortcuts, zoom and full screen.
- **Ticket 5:** The Status bar replaces the header in the App window.
- **Ticket 6:** The Help menu: documentation, Report a bug on GitHub, About.
- **Ticket 7:** Open library folder restarts Merlit on the chosen folder, and a close tells about running maintenance.

## Sequencing Rationale

Ticket 2 needs the routes of ticket 1, and the Tools menu of ticket 3 needs the view of ticket 2. Ticket 4 needs the command table of ticket 3. Ticket 5 removes the tabs, so the menu and its shortcuts must exist before it. Tickets 6 and 7 add items to the menu of ticket 3; ticket 7 also reads the maintenance status of ticket 1 when the window closes.

## Risks & Mitigation

- **Risk:** On Windows the webview takes the keyboard, so a shortcut reaches the page, the menu, or both → **Mitigation:** one table of commands with one dispatcher in the app crate; the page forwards shortcuts on Windows only, the menu's own handling serves the window without page focus; unit tests on the table and a manual check of both cases in ticket 4.
- **Risk:** A Maintenance command writes while a Batch, an Ingest run or a Dashboard edit writes → **Mitigation:** the checks the other writes use (`check_unlocked`, `is_live`) and the write lock, with a test for each refusal; a Batch or Ingest run start is refused too while a writing command runs.
- **Risk:** The restart finds its own port or instance lock still held → **Mitigation:** the new process starts only after the server has stopped and the instance is dropped.
- **Risk:** A bug report leaks a path or a name to a public site → **Mitigation:** the URL is built from the version and the operating system only, with a test on its whole text.

## Assumptions

- `muda` 0.21 attaches to the `tao` window on Windows (`init_for_hwnd`) and draws the theme of the window.
- The MSVC build machine can open the window for the manual checks; the macOS parts are compiled by the CI only.
- The Documentation item opens the README of the GitHub repository, the only user documentation with `docs/INSTALL.md`.
