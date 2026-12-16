# Implementation Plan

**Session:** word-plugin-citations-bibliography
**Date:** 2026-12-16T13:40:25.642Z

## Strategy

Build from the data outwards: the Listed references first (file, server, view, import), then the style engine, then the Word service and its set-up, then the Word pane, then the EndNote conversion, and last the documentation with a live check in Word. Every ticket leaves the checks passing and is useful or testable on its own. The Word-facing code talks to Word through one small adapter, so that its rules are tested with a fake document; the live behavior was proven by a throwaway test before this plan (see the resume's Notes).

## Tickets Overview

- **Ticket 1:** `references.bib`: the Listed references model in the core crate, and its check.
- **Ticket 2:** Adding, editing and removing Listed references through the Dashboard server (DOI, title search, by hand).
- **Ticket 3:** The References view of the Dashboard.
- **Ticket 4:** Import of BibTeX and RIS files.
- **Ticket 5:** The citation style engine (`crates/cite`) with bundled and user styles.
- **Ticket 6:** The Word service: `merlit word serve`, its guard, its search and the pane's empty page.
- **Ticket 7:** Turning the Word pane on and off: certificate, registration, sign-in start, doctor, Settings.
- **Ticket 8:** Inserting citations from the Word pane, and the data each citation carries.
- **Ticket 9:** The bibliography, and Update over the whole document.
- **Ticket 10:** Editing citations, styles per document, automatic updating off, works unknown to the base.
- **Ticket 11:** Open in Merlit from the pane.
- **Ticket 12:** Converting an EndNote document into a new document.
- **Ticket 13:** Documentation and the full live check in Word, over HTTPS.

## Sequencing Rationale

1 to 4 deliver the References view without Word. 5 needs the entries of 1. 6 serves 1 and 5 over HTTPS; 7 needs the service of 6 to start. 8 needs 5 and 6, 9 and 10 extend it, 11 extends the pane and the app. 12 writes the citation data that 8 defines. 13 needs everything, and the user at the machine for the Windows prompts.

## Risks & Mitigation

- **Risk:** Word refuses the self-signed certificate (untested: the prompt needs the user at the machine) → **Mitigation:** 6 keeps a hidden plain HTTP mode, which is proven in Word and used for live checks. HTTPS is tested at ticket 7 when the user is at the machine, and at the latest in ticket 13, before the session is finished. If it fails, stop and ask the user about plain HTTP.
- **Risk:** `hayagriva` formats a style wrongly → **Mitigation:** expected output stored in tests for every bundled style; a style that fails is not bundled.
- **Risk:** an update damages the user's text → **Mitigation:** the whole result is computed before the first write, only Merlit's own fields and bibliography control are written, and hand-edited text is asked about.
- **Risk:** the running service keeps `merlit.exe` in use during an update → **Mitigation:** 7 stops it before `merlit self-update` and the source install replace the file, and starts it again after.
- **Risk:** two processes (Dashboard and Word service) write `references.bib` → **Mitigation:** one write function with a file lock, a content check and an atomic replace (2).

## Assumptions

- Word loads the pane over HTTPS with the trusted certificate (the user asked to assume it).
- `office.js` comes from Microsoft's CDN, as Microsoft documents; the first load of the pane needs internet.
- Windows only for the Word parts; the other crates still build and pass on macOS, where `merlit word` says it is for Windows.
- Tests never touch the real certificate store, registry, User config or Data root: those go through traits with fakes.
