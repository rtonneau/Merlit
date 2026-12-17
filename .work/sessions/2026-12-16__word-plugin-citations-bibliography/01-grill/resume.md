# Session: word-plugin-citations-bibliography

**Date:** 2026-12-16T13:16:56.110Z
**Status:** Grill phase complete
**Size:** High-risk

## Problem Statement

Merlit holds the papers the user writes from, but citing them in a Word manuscript still needs EndNote or another tool. The user wants to insert and manage citations and the bibliography of Word documents from Merlit, including works that are not in the base, and to move existing EndNote documents over.

## Context & Constraints

- **Current behavior:** The base has 98 cards; `library.bib` is generated from them (title, author and year on all; some lack journal, DOI, volume or pages). The Dashboard serves plain HTTP on loopback and refuses any other host or origin. No citation style engine, no Word integration.
- **Pain point:** Citations are managed outside Merlit, and works without a card cannot be kept anywhere: a rebuild of `library.bib` drops entries without a card.
- **Dependencies:** Cards and `library.bib` keep their meaning; the Library shows papers only; citations of other tools are never changed outside a conversion; no administrator rights; the Merlit window need not be open.
- **Tech stack:** Rust workspace (core, cli, dashboard with axum), Svelte + Vite front end, Office.js (Word API 1.5 fields), `hayagriva` for CSL, Crossref client already in `crates/cli`. Windows desktop Word (Microsoft 365) only.

## Success Metrics

- With the Merlit window closed, a citation inserted from the pane in a new Word document appears in the chosen style and in the bibliography.
- After citations are moved or deleted, Update renumbers them and the bibliography lists exactly the cited works.
- A document opened on a computer without Merlit reads and prints unchanged.
- A work without a paper can be added by DOI, title search, hand or BibTeX/RIS import, and cited.
- An EndNote document converts into a new document with pages, prefixes and suffixes kept, and the original file is unchanged.
- `merlit word disable` leaves no certificate, key, registration or sign-in start.

## Architecture & Approach

An Office task pane in Word, served over HTTPS on loopback by the Word service, a light process of the `merlit` program started at sign-in once the user turns the pane on (`merlit word enable` / `disable`, or Settings). The service reads the Data root itself, so the Dashboard can be closed; Open in Merlit starts or raises the app. The certificate is made on the machine for `localhost`, cannot sign others and is trusted for the Windows account only. A failed enable is undone.

Document citations are Word fields holding Merlit's versioned data and a copy of each work's details. Formatting runs in Rust with `hayagriva` over the whole document; a failure leaves the document as it was. Updating runs after each insert or edit in the pane (can be switched off) and on the Update button. Styles: a bundled set plus the user's CSL files in the Data root, chosen per document.

Listed references live in `references.bib` of the Data root (ADR 0024), with a References view in the Dashboard; a paper with the same DOI takes over. EndNote conversion reads the records embedded in the document, shows a preview, and opens a converted copy as a new document. All three parts ship in this session.

## Assumptions & Trade-offs

- The per-user add-in registration is a route Microsoft intends for development; it worked on the user's Word over plain HTTP (see Notes).
- HTTPS with the trusted certificate is assumed to work, at the user's request: the test needs a click on a Windows prompt and the user was remote. The certificate was kept by the user's decision, although plain `http://localhost` also loaded, because Microsoft's manifest reference requires HTTPS.
- Word cannot start Merlit: add-ins may not open custom protocols, hence the service at sign-in.
- `hayagriva` may differ from Zotero or EndNote in some styles; bundled styles are tested against expected output. Its bundled styles are CC-BY-SA 3.0 and need attribution.
- Cards store "Surname I.", so styles with full first names show initials.
- Not included: Mac, Word on the web, Zotero conversion, citing from the Dashboard or through an agent, use without Merlit installed.

## Open Questions

- Does Word load the pane over HTTPS with a self-signed, non-CA `localhost` certificate trusted in the user's Root store? Not tested; to be checked at the machine as soon as the user is there. Fallback: plain HTTP on loopback, which is proven.

## Notes

Throwaway test on 2026-12-16 with Word 16.0.20625 (x64), over plain HTTP; files in `.scratch/tests/2026-12-16__word-plugin-citations-bibliography/word-proof`:

- The `HKCU\Software\Microsoft\Office\16.0\WEF\Developer` registration loads the pane and shows its ribbon button, also after a Word restart, with no prompt and no administrator rights. WordApi up to 1.9 and WordApiDesktop up to 1.4 are supported.
- An `Addin` field can be inserted in the body and in a footnote, with its data and visible text set and read back, also with track changes on; the data is in the saved file as base64 UTF-16LE in `w:fldData`.
- Corrected in ticket 09: text written to `field.result` of a new `Addin` field lands behind the field, not in it. Insert a `Quote` field with a text, then set its code to `ADDIN ...`. In a file made outside Word, the base64 of `w:fldData` must end with a line break, or Word cuts the data.
- `getSelection().fields` does not find the field around the cursor. Reading the fields of the cursor's paragraph and comparing locations with `compareLocationWith` does, in footnotes too. The same call orders footnotes against body citations.
- EndNote: the inline form is read from the field code; the data form comes back from `field.data` as UTF-8 bytes packed in UTF-16 units, and from `getOoxml` as `w:fldData`.
- `getFileAsync` returns the document; `createDocument(base64).open()` opens a copy as an untitled window, so the conversion can run on the file in Rust.
- A content control holds a several-paragraph bibliography with italic and bold.
- 100 citations: about 4 s to insert, 0.7 s to update.
