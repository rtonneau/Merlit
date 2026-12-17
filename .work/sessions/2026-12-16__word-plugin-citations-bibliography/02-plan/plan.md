# Implementation Plan

**Session:** word-plugin-citations-bibliography
**Date:** 2026-12-16T13:40:25.642Z

## Strategy

Build from the data outwards: the Listed references first (file, server, view, import), then the style engine, then the Word service and its set-up, then the Word pane, then the EndNote conversion, and last the documentation. The run needs nobody at the machine: what only the user can do is a check before merging, not a ticket. Every ticket leaves the checks passing and is useful or testable on its own. The Word-facing code talks to Word through one small adapter, so that its rules are tested with a fake document; the live behavior was proven by a throwaway test before this plan (see the resume's Notes).

## Tickets Overview

- **Ticket 1:** `references.bib`: the Listed references model in the core crate, and its check.
- **Ticket 2:** Adding, editing and removing Listed references through the Dashboard server (DOI, title search, by hand).
- **Ticket 3:** The References view of the Dashboard.
- **Ticket 4:** Import of BibTeX and RIS files.
- **Ticket 5:** The citation style engine (`crates/cite`) with bundled and user styles.
- **Ticket 6:** The Word service: `merlit word serve`, its guard, its search and the pane's empty page.
- **Ticket 7:** Turning the Word pane on and off: certificate, registration, sign-in start, commands.
- **Ticket 8:** The Word pane in doctor and Settings, certificate renewal, and program updates.
- **Ticket 9:** Inserting citations from the Word pane, and the data each citation carries.
- **Ticket 10:** The bibliography, and Update over the whole document.
- **Ticket 11:** Editing citations, styles per document, automatic updating off, works unknown to the base.
- **Ticket 12:** Open in Merlit from the pane.
- **Ticket 13:** The EndNote converter: a document in, a converted document and a report out.
- **Ticket 14:** The conversion in the Word pane: preview, confirm, open the copy.
- **Ticket 15:** Documentation, the full test suite and the list of checks before merging.

## Running without stops

The user asked for this plan to run from the first ticket to the pull request without stopping.

- **No ticket needs the user.** No ticket runs the real `merlit word enable`, because Windows asks for a click. No ticket waits for an answer.
- **Choices left open** are the implementer's: follow the resume and the specs, else take the simplest option that keeps the user's data safe, and write the choice in Review Notes.
- **Live checks in Word** are extra evidence, never the Verification Step. Run one only when Word is not already running and the desktop is reachable, with a time limit, and always clean up. If it cannot run, write "not run" with the reason in Review Notes and go on: it joins the list "Check before merging". If it runs and shows a defect of the feature, the defect is fixed before the ticket is accepted.
- **Network:** tests use stored answers; no ticket needs Crossref or Microsoft to be reachable.
- **Still a reason to stop:** a permission denial, a danger to the user's real files, a needed change to the agreed specs, or a ticket whose tests still fail after its correction pass. Failing work is never marked done to keep the run going.

## Check before merging (the user, about ten minutes)

The pull request is opened with this list, and says that these points are untested:

1. `merlit word enable`, click Yes on the Windows prompt, and open the pane in Word: this is the first test over HTTPS. If Word refuses it, the scheme is set in one place (ticket 6), so plain HTTP, which is proven, is a small follow-up.
2. Follow "Check the Word pane" in `docs/INSTALL.md`, including signing out and in, and `merlit word disable`.
3. Convert one real EndNote document.
4. Any live check reported as "not run".

## Sequencing Rationale

1 to 4 deliver the References view without Word. 5 needs the entries of 1. 6 serves 1 and 5 over HTTPS; 7 needs the service of 6 to start. 8 adds the other places that use the set-up of 7. 9 needs 5 and 6, 10 and 11 extend it, 12 extends the pane and the app. 13 writes the citation data that 9 defines and 14 shows it in the pane. 15 needs everything.

## Risks & Mitigation

- **Risk:** Word refuses the self-signed certificate (untested: the prompt needs the user at the machine) → **Mitigation:** the service is tested over HTTPS with a client that trusts the certificate, the pane is checked in Word over plain HTTP, the scheme is set in one place, and the user checks it before merging.
- **Risk:** a large ticket fails twice and ends the run → **Mitigation:** the set-up and the EndNote conversion are split in two, with the hard part testable without Word.
- **Risk:** `hayagriva` formats a style wrongly → **Mitigation:** expected output stored in tests for every bundled style; a style that fails is not bundled, and four common ones at least must pass.
- **Risk:** an update damages the user's text → **Mitigation:** the whole result is computed before the first write, only Merlit's own fields and bibliography control are written, and hand-edited text is asked about.
- **Risk:** the running service keeps `merlit.exe` in use during an update → **Mitigation:** 8 stops it before `merlit self-update` and the source install replace the file, and starts it again after.
- **Risk:** two processes (Dashboard and Word service) write `references.bib` → **Mitigation:** one write function with a file lock, a content check and an atomic replace (2).

## Assumptions

- Word loads the pane over HTTPS with the trusted certificate (the user asked to assume it).
- `office.js` comes from Microsoft's CDN, as Microsoft documents; the first load of the pane needs internet.
- Windows only for the Word parts; the other crates still build and pass on macOS, where `merlit word` says it is for Windows.
- Tests never touch the real certificate store, registry, User config or Data root: those go through traits with fakes.
