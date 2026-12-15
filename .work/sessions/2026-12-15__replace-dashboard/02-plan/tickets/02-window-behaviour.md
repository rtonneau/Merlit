# Ticket 02: window-behaviour

**Effort:** medium

**Acceptance Criteria:**
- [ ] Size and position are saved and restored, with a fallback when the place is off every screen (`desktop-app/Window comes back where it was`)
- [ ] A link to another site opens in the default browser and the window stays on the Dashboard (`desktop-app/External link opens in the browser`)
- [ ] The MCP screen tools read and move the App window (`desktop-app/Agents reach the app`)
- [ ] A PDF dropped on Add papers uploads, and its file picker opens

**Files to Touch:**
- `crates/app/src/lib.rs`
- `crates/app/src/window.rs`
- `crates/app/src/geometry.rs`
- `crates/app/src/links.rs`

**Verification Step:**

Run:
```bash
cargo test -p merlit-app
```

Expected:
All tests pass, including unit tests of the saved geometry (restore, off-screen, damaged file) in `geometry.rs` and of the link decision (own address, other port, other site, `target="_blank"`) in `links.rs`. By hand: an ORCID link opens in the browser, a dropped PDF uploads, and with the app open the MCP tools read the screen and open a paper.

**Notes:**

Do not set wry's own drag-and-drop handler: it would stop the HTML drop of Add papers. Both a navigation and a new-window request can leave the Dashboard; handle the two. Geometry goes in the state folder.
