# Session: nav-bar-and-playlist-sidebar

**Date:** 2026-12-16T07:51:36.703Z
**Status:** Grill phase complete
**Size:** Standard

## Problem Statement

The App window lost its header when the menu bar came, so no visible control leads between the views or back to the full Library. The base can also only be browsed as one list: the user cannot group papers into sub-libraries, as a music manager does with playlists.

## Context & Constraints

- **Current behavior:** A browser tab has a header (icon, view tabs, counts, agent link, Data root). The App window has the native menu bar and a status bar, and no header. The Library filters by tag, author, year and text; nothing is saved.
- **Pain point:** Changing view in the app takes the menu or a shortcut. A set of papers that shares no tag cannot be kept.
- **Dependencies:** Keep the menu bar, the status bar, `merlit dashboard` in a browser, the unsaved-input questions and the agent's screen commands. The base is outside git, synced by OneDrive (ADR 0016). Agent routes are closed unless opened on purpose.
- **Tech stack:** Rust (axum, `toml`), `merlit-core` without file access, Svelte 5, Vite and Tailwind, `merlit mcp`.

## Success Metrics

- In the app and in a browser, the nav bar shows the logo and the view tabs, and the logo leads to the full Library from any view or paper.
- The user can create, rename, nest, reorder and delete Collections in the side bar, and add and remove papers by each agreed way.
- A Smart collection shows the papers that match its filters, with no edit when papers arrive.
- Collections are the same on every machine that syncs the Data root, and no failed save or unreadable file loses them.
- An agent can read, open and edit Collections; a deletion waits for the user's click.

## Architecture & Approach

**Nav bar.** One bar at the top in the app and in a browser: Merlit logo (a click shows the full Library: closes the paper, clears the filters and the open Collection), then Library, Issues, Tasks, Tags, Authors, Semantic, Maintenance, Add papers and Settings. The app keeps its status bar for the Data root, the counts and the agent link; in a browser tab, which has no status bar, the nav bar carries these. The logo and the tabs ask first when input would be lost, as the menu does.

**Side bar.** At the left of every view, collapsible, its state remembered. Fixed entries with paper counts: All papers, Recently added (last 30 days, newest first), Not in a collection; Settings has one switch for each. Below, the tree of Collections with counts: create, rename, delete, drag to reorder or nest. A click on an entry from any view opens the Library on it.

**Hand-picked Collections.** They can contain others; opening one also shows the papers of those inside it. A paper can be in several. Papers are added by dragging rows (one, or all the ticked ones), by ticking rows and "Add to collection", by a button in the paper view, or by right-click on a row. Remove applies to the Collection that holds the paper directly; for a paper shown through a child, Merlit names that child.

**Smart collections.** "Save as smart collection" stores the current tag, author, year and text filters; all must match. Editing is changing the filters and saving again. Inside a hand-picked Collection it matches only that Collection's papers; it contains no other. A tag or author rename updates the saved filters. When its tag is removed, it stays and says that the tag no longer exists.

**Open Collection.** The filters, the sorting and the full-text search cover that Collection only.

**Deleting.** Asks first, names how many Collections inside go too, and never deletes a paper.

**Storage.** `collections.toml` in the Data root (ADR 0022). An unreadable file is reported and never overwritten; a failed save leaves the old file. `merlit check` reports an invalid file as an error and an entry for a missing paper as a warning. Edits are allowed under an Ingest run or a Batch, since they change no card.

**Agents.** They can list and open Collections, create and rename them, and add or remove papers; each change is listed and announced. Deleting is a Confirm request.

## Assumptions & Trade-offs

- When two machines edit at the same time, the last save wins, as for the other files of the Data root.
- "The papers of a hand-picked Collection" for a Smart collection inside it means its own papers and those of the hand-picked Collections below it.
- Semantic search stays on the whole library.
- Not included: a rule editor, any-of rules, sharing or exporting a Collection.

## Open Questions

None.

## Notes

- Glossary terms added: Nav bar, Side bar, Collection, Smart collection. ADR 0022 records the storage.
- The user asked for a setting to show or hide the fixed entries of the side bar.
- Tests that trace the desktop-app scenarios "Browser keeps its header" and "Counts stay visible" must follow the spec change.
