# Merlit dashboard

The Dashboard of the knowledge base: an app with its own window (`merlit app`, Windows and macOS), or a page in the
browser (`merlit dashboard`). Both are the same Rust server (axum), which embeds a Svelte + Vite front end in the
binary and listens on 127.0.0.1 only.

## Build

One step, on Windows (install or update): `./dashboard/install.ps1` from the repository root
(`-Pull` runs `git pull --ff-only` first, `-Run [-Port N]` starts the built binary afterwards). After installing it runs `merlit setup`, which adds the Merlit icon and asks for the library folder
(the Data root); `-Data <path>` gives the folder without a question, `-SkipSetup` leaves the step out. Users of the
one-line installers run `merlit setup` themselves. `update.ps1` asks the same once per run (`-Data` skips the
question and saves the folder, `-SkipData` skips it and the template refresh).
By hand:

```bash
cd dashboard/web && npm install && npm run build   # writes web/dist
cd ../.. && cargo build                            # workspace root; embeds web/dist
```

Build the front end before `cargo build`: the binary embeds `web/dist`.

The Dashboard is a library crate (`merlit-dashboard`, entry point `run`); the `merlit` binary
(`crates/merlit`) serves it as `merlit dashboard`, and shows it in a window as `merlit app` (`crates/app`). `install.ps1` installs that command
(`cargo install --path crates/merlit --locked --force`, into `~/.cargo/bin`, which must be on `PATH`).
The server does not run it for its own settings: it links the CLI crate's
`settings` module (`crates/cli/src/settings.rs`; `dashboard/src/settings.rs` re-exports it and adds the
validation). Skills and mcp-hub (`merlit mcp`) call `merlit` from `PATH` and stop with an error naming
`install.ps1` when it is missing. Cargo tests use the binary they built (`CARGO_BIN_EXE_merlit`).

## Run

```bash
merlit app                                                          # its own window, as the Merlit icon does
merlit dashboard --data <path-to-data-root>                         # http://127.0.0.1:7878
merlit dashboard --port 8000 --data <path-to-data-root>
cargo run -p merlit -- dashboard --data <path-to-data-root>          # from the sources
```

`--port` defaults to 7878; `--data` (alias `--root`) defaults to `MERLIT_DATA`, else `data_root` of the User config.
`merlit app` takes the same options. [docs/INSTALL.md](../docs/INSTALL.md#7-start-merlit) says how the window behaves
(one window, closing, a port in use, WebView2).
`GET /api/health` returns `{"status":"ok","root":"..."}`.

## Library and paper view

The Library lists `papers/*/card.md`. Its search box filters the table as you type (key, title, folder, tags, authors);
Enter (or Full text) runs the full-text search below and lists the hits; a hit opens its paper at that page
(the supplement for an SI hit). The Added column shows the card's `added:` date (when the paper entered the base). Clicking the Key, Year, Added or Title header sorts the table by that
column (click again for descending; papers with no year or added date sort last). Clicking a row opens the paper view: the card (rendered Markdown, the default),
the Text tab or the bibliography, next to the PDF (pdf.js) as one continuous scroll whose pages render as they come
into view. The Text tab shows the whole `.lite.md` as one continuous rendered scroll too: Markdown, math with KaTeX
(bundled), figures from `assets/`, and a `PDF p. N` divider at each page marker. The two panes scroll on their own:
**→ PDF** (text pane) moves the PDF to the text's page and **← Text** (PDF pane) moves the text to the PDF's page;
**Keep synced** (toolbar; on by default, remembered in the browser) makes each pane follow the other. The page
counter and previous/next/go-to page (arrow keys too) drive the PDF (and the text when synced). Both panes open at
the requested page. A Main/Supplement switch appears when the paper has a `<folder>.si.lite.md`. The nav's **Add
papers** button opens the Library's Add papers panel. **Open with**
starts a viewer on the PDF, detached from the server: PdfCraft (`pdfcraft_exe`), the system default (the OS file
association) or a viewer added in Settings (`viewers`). It defaults to the last one used (`last_viewer`, saved in
the machine settings).

**Edit** on the Card tab edits the card's metadata: every frontmatter field but `key` (shown read only), with
tag checkboxes from the `tags.toml` list (the first tag is the Primary tag, marked ★; ☆ on another ticked tag makes
it primary, and the other tags stay sorted after it; cards have no `topic:` field, ADR 0007) and the authors in one comma-separated line, laid out as name | control rows.
**Save** sends only the changed fields; the server validates them as `merlit check` does, rewrites only those lines of
`card.md`, then runs `merlit build index` and `merlit build bib --card-wins <key> <changed fields>` (in-process:
`merlit_cli::build`), so the edit also wins over
`library.bib`. Nothing is committed. On any failure the card, `INDEX.md` and `library.bib` are put back. A save is
refused while an Ingest run is live. When the year or the first author no longer match the key, the save goes
through with a warning (the key is never renamed).

- `GET /api/papers/<folder>/meta` (`folder`, `key`, `fields` (each a string, or a list for `authors` and `tags`),
  the allowed `tags`).
- `PUT /api/papers/<folder>/meta` with the changed fields (`{"tags": ["pfas", ...], "journal": "..."}`): returns `meta`,
  `changed`, `key_warning` (or null); 422 with `error` and `problems` (field -> message) for invalid values or `key`,
  409 while an Ingest run is live, 500 when the rebuild failed (everything put back), 404 for an unknown paper.
- `GET /api/papers/<folder>` (`paper`, `card` body, `lite_file`, `pages`, `si_file`, `si_pages`).
- `GET /api/papers/<folder>/page?page=N[&si=true]` (`text` of that page; 404 when it has no marker).
- `GET /api/papers/<folder>/text[?si=true]` (`file`, `si`, the whole `text`; 404 when the paper has no such text).
- `GET /api/papers/<folder>/assets/<file>` (a file of the paper's `assets/`, e.g. a figure; plain file names only).
- `GET /api/viewers` (`viewers`: `id`, `label`, `available`; `last`).
- `POST /api/papers/<folder>/open` with `{"si": bool, "viewer": "pdfcraft" | "system" | <name>}` (503 when the
  viewer or the store is not configured, 404 for an unknown viewer); records `last_viewer`.
  `POST /api/papers/<folder>/pdfcraft` with `{"si": bool}` is the same with `viewer: "pdfcraft"`.
- `POST /api/papers/<folder>/reveal` opens `papers/<folder>/` (card, markdown text, assets) in the OS file
  explorer (404 for an unknown paper). The paper view's **Open folder** button calls it; closed to agents.
- `GET /api/pdf/<folder>?si=true` streams the supplement, `not_to_use/<folder>.si.pdf`.

The **Figures** tab (desktop only) shows the paper's Figure list (`figures.yaml`, ADR 0015): each tagged OCR image
with its OCR picture and, per panel, how far it has come: *tagged*, *ready to import* (its Figure in the digiplot Working
project has a Calibration and points), *digitised* (a Digitisation is stored) or *verified*. A paper with no
`figures.yaml` (or none with a `screened` date) shows "Not screened". **Open in digiplot** prepares the Working project
and starts `digiplot_exe` on it (`merlit figures open`). **Import** (a ready panel) stores the saved Figure as the
panel's Digitisation, method `manual`, by `user` (`merlit figures import`; a guarded re-import is refused with
its reasons). **Overlay** shows the Digitisation's Overlay and moves the PDF pane to the Figure's page, so the two can
be compared; **Mark verified**, next to the Overlay, sets `verified: {date}` on the block and `verified: {date, page}`
on each of its records, then rebuilds `records.sql` and `records.sqlite`. Nothing is committed (the Data root is outside git).

- `GET /api/papers/<folder>/figures` (`screened`, `figures`: `id`, `name`, `kind`, `hint`, `page`, `source`, `parts`: per
  panel `status` (`tagged`, `ready`, `digitised`, `verified`), `ready`, `digitisation`); 422 when `figures.yaml` is invalid.
- `GET /api/papers/<folder>/digitised/<file>` (a file of the paper's `digitised/`, e.g. an Overlay; plain file names only).
- `POST /api/papers/<folder>/figures/open` with `{"id": "img-3.jpeg"}` (optional), `.../import` and `.../verify` with
  `{"id", "panel"?}`: `{message}`, 422 with the command's reason, 404 for an unknown paper. All three are closed to agents;
  Mark verified is the user's click and has no Confirm request (a human compared the Overlay with the page).

The filters combine: tag, author (the card's "Surname I." form) and year dropdowns, plus the text box. They, the
sorting and the full-text search cover the open entry of the side bar only (see Collections); the count beside them
names it. In the
table, a tag badge is a button: a click shows the Library filtered by that tag. The paper view header lists the
authors, each name a button, and its tag badges are buttons too. Clicking a tag or an author there (or in the table)
closes the paper, goes back to all papers, clears the other filters and the text, and sets that one filter. `GET /api/papers` carries each
paper's `authors`.

## Citations inside the base

The paper view's **Bibliography** tab links the base to itself. On top, **Cites in base** and **Cited by in base** list the
papers (each key opens that paper, or "none"); under each entry of `references.md` that matches a base paper, a "→ Key" link
opens it. `GET /api/papers/<folder>` carries `citations`: `{cites: [{n, key, folder}], cited_by: [{key, folder, n}]}`
(`n` = the entry number in the citing paper's bibliography; `cited_by` has one row per citing paper, with its first matching
entry). Computed per request in `crates/core/src/citations.rs` (the Core crate) from the cards and `assets/references.md` / `references.bib` (nothing to
cache): an entry (text after its `ref-N` anchor) matches a base paper by DOI (every DOI written in the entry, plus the DOI of
the `% [N]` block of `references.bib`, against the card's `doi:`; lowercase, `https://doi.org/` stripped), else by title
(lowercase alphanumerics: equal to the bib title of entry N, or contained in the entry text for titles of 20+ characters).
A paper matching itself is dropped. When OCR merged several references into one entry (e.g. a whole bibliography under
`ref-1`), every match inside it is reported with that one entry number.

## References view

The **References** tab (`web/src/references/`, server `src/references.rs`) keeps the Listed references: the works the user cites that
have no paper in the base. They live in `references.bib` of the Data root (ADR 0024) and never enter `library.bib` or the
Library. Four ways to add one: **Add by DOI** and **Find by title** (both ask Crossref), **Type by hand** and **Import a file** (BibTeX or
RIS, 5 MB at most, with a preview of the new, duplicate and unreadable entries). Nothing is saved before the user confirms.
A work whose DOI a paper or another entry has is refused and the work it repeats is shown; the same title and year asks first. When a paper with the DOI
of an entry enters the base, the view offers to remove the entry. Removing asks first: documents keep their own copy.

The file can be edited by hand: a change made by Merlit touches only its own entry and keeps comments. Each write needs the `version` of the list the
view read; when the file changed meanwhile the answer is 409 with the new list, and the typed input stays. An agent may read the
list; every other route is closed to it (403).

- `GET /api/references`: the list, its `version`, what each entry lacks (`missing`) and the paper that took it over (`paper`).
- `GET /api/references/lookup?doi=` and `GET /api/references/search?q=&rows=`: Crossref; save nothing (502 when it cannot be reached).
- `POST /api/references`, `PUT /api/references/{key}` (the key stays), `DELETE /api/references/{key}?version=`.
- `POST /api/references/import/preview` with the file as its body, then `POST /api/references/import` with the confirmed entries:
  all or none.

## Word pane

The pane in Word (Windows) is another page of this front end (`web/word.html`, `web/src/word/`), but this server does not serve it:
the Word service does (`merlit word serve`, `crates/word`, `https://localhost:7879`), so it works with the Dashboard closed
(ADR 0023). [docs/INSTALL.md](../docs/INSTALL.md#8-cite-in-word-windows) is the guide for users: turning it on and off, citing, the EndNote conversion, the
messages and the limits.

The **Word pane** card of the Settings view (hidden on other systems) turns it on and off, with the code behind `merlit word enable` and `disable`
(`merlit_cli::word::setup`). Enabling makes a certificate for `localhost`, which Windows asks the user to trust, registers the add-in for this Windows
account and starts the service now and at each sign-in; a step that fails undoes the others. Disabling removes all of it. Run it before Merlit is
uninstalled. The card shows **Renew** when the certificate is close to its end and **Repair** when a part is missing; `merlit doctor` checks
the same parts.

When Word says that it cannot load or start the add-in, the service does not answer or its certificate is not trusted: `merlit word status` shows
which, `merlit word enable` repairs it. `install.ps1`, `update.ps1` and `merlit self-update` stop the service while they replace the program and start
it again (`merlit word stop`, `merlit word start`).

- `GET /api/settings/word`: the state of each part; `busy` while a change runs.
- `PUT /api/settings/word` with `{"on": true | false}`: waits for the answer to Windows, two minutes at most; 409 while another change runs.
  Both are closed to agents.

The pane has an API of its own on the Word service (`crates/word/src/service.rs`), refused to any other origin: `/api/health`, `/api/search`,
`/api/styles`, `/api/format`, `/api/references`, `/api/open`, `/api/convert/preview` and `/api/convert`. What it stores in a document is
`crates/core/src/document_citation.rs`. `tools/word-live-check.ps1` tries the pane in the real Word.

## Authors view

The **Authors** button lists every author of the base: name (the card's form), full name when known, ORCID (a link to
orcid.org), affiliation, and paper count (hover for the keys). Click a header to sort (an unknown full name sorts last);
the box filters by name, full name, ORCID and affiliation. Clicking an author opens the Library filtered by that author.
An entry of `authors.toml` that no card uses any more is greyed with an "unused" badge. Hovering an author name in a
paper view shows the full name, affiliation and ORCID.

**Edit** on a row opens a side panel (Escape closes it) with Name, Full name, ORCID, Affiliation and E-mail, the
entry's papers, and Fetch, Save and Delete (Delete only for an unused entry). Save writes `authors.toml` (AGENTS.md,
Authors) and runs `merlit build db` (in-process: `merlit_cli::build::db`); a changed ORCID or affiliation
gets the source `manual`. A new Name renames the author: the `authors:` line of every card using it and the saved filters of the Smart
collections using it (`collections.toml`) are rewritten, then `merlit build index`, `bib` and `db` run (in-process). Renaming
onto a name that exists already shows a merge preview first; the merge keeps the target's non-empty fields and fills
its empty ones, and is refused when the two have different ORCIDs or e-mails. Every write puts all touched files back
(cards, `authors.toml`, `collections.toml`, INDEX.md, library.bib, records.sql, records.sqlite) when the rebuild fails, and nothing is
committed. A write is refused while an Ingest run is live.

**Fetch** (in the panel) and **Fetch all** (above the table) run `merlit authors fetch --json` (in-process:
`merlit_cli::authors`, with the server's API keys and Contact e-mail), which
looks up each card's DOI on OpenAlex and Crossref (only DOIs leave the machine) and proposes ORCID, affiliation and
full name. A review table lists each proposal (current and proposed value, source, paper) with a checkbox, plus the
conflicts (one name, different ORCIDs) and the DOIs that failed; only **Accept** writes the checked rows.

- `GET /api/authors` returns `authors`, sorted by name: `name`, `full_name` (`null` when unknown), `orcid`,
  `orcid_source`, `affiliation`, `affiliation_source`, `email`, `used`, `count` and `papers` (`key`, `folder`). Same
  rule as the `authors` table of `records.sqlite` (AGENTS.md, Records), mirrored in `crates/core/src/authors.rs` from the cards,
  `library.bib` and `authors.toml`: the name is the card's, trimmed and with inner whitespace collapsed (variants are
  never merged); the full name is the `authors.toml` one when set, else the bib author "Surname, Given" at the same
  position when the surnames agree (diacritics, case and punctuation ignored); on a conflict the longest wins, then the
  alphabetically first. A Rust test compares the result with the `authors` rows of `records.sql`; the `authors.toml`
  reader, rules and writer are the core's (`merlit authors dump` writes the same bytes).
- `PUT /api/authors/<name>` body `{name?, full_name?, orcid?, affiliation?, email?, merge?}` (a missing field stays,
  `""` clears it): 400 with `problems` per field, 409 with a `merge` preview (`from`, `into`, `can_merge`, `conflicts`,
  `fields`, `cards`) when the new name exists and `merge` is not `true`.
- `DELETE /api/authors/<name>`: 409 while a card uses the name, 404 when unknown.
- `POST /api/authors/fetch` body `{author?}`: the fetch JSON (`proposals`, `conflicts`, `errors`); it writes nothing.
- `POST /api/authors/accept` body `{proposals: [{name, field, proposed, source}]}`: all or nothing, 400 with
  `problems` on a bad row.
- Every write returns `{authors, author, changed}` (`changed` = the cards whose `authors:` line was rewritten); 422 for a
  malformed `authors.toml` (in a rename or merge, also for an unusable `collections.toml`), 500 when the rebuild failed.

## Tags view

The **Tags** button lists the tag list, `tags.toml` (ADR 0003), in file order: the tag (its badge), its description (edit it
in the row; **Save** appears once it differs), the number of cards that use it (hover for their keys) and the actions.
**Add a tag** takes a kebab-case name (the check's `TAG_NAME`, `crates/core/src/tags.rs`) and an optional description; the tag goes at the end of the
list. **Rename** rewrites the tag in the list (same place), on every card that uses it and in the saved filters of the Smart collections that use it; it is refused onto an existing
tag (no merging). **Remove** first shows the cards it will change, then asks for confirmation; it strips the tag
from those cards and from the list, and leaves the saved filters as they are. It is refused (409, nothing written) when a card has no other tag, because `merlit check`
requires every card to have one (the confirmation lists those cards and disables **Remove the tag**), and when it is the
last tag of the list (`merlit check` rejects an empty list). Tag badges in the Library table and the paper header show the description as a tooltip.

`tags.toml` is written by one deterministic writer: the header comment kept, `[tags]`, then one `name = "description"`
line per tag in list order, descriptions escaped as TOML strings. A rename or a removal rewrites only the `tags:` line of
each affected card (the inline list `[a, b]`, a trailing `# comment` and the line endings kept); a rename also writes
`collections.toml` when a saved filter uses the tag. Every write then runs
`merlit build index` and `merlit build bib` (in-process); on any failure `tags.toml`, the cards, `collections.toml`, `INDEX.md` and `library.bib` are put back and the
error is returned. Nothing is committed. A write is refused while an Ingest run is live. (`merlit build bib` reads no tag today,
so that run changes nothing; it is kept so both generated files are always rebuilt.)

- `GET /api/tags` returns `tags`: for each tag `name`, `description`, `count` and `cards` (`key`, `folder`).
- `POST /api/tags` with `{"name": "...", "description": "..."}` (description optional) adds a tag: 201, or 422 for a bad
  name or description, 409 for an existing tag.
- `PUT /api/tags/<name>` with `{"description": "..."}` and/or `{"name": "<new name>"}` edits the description and/or renames:
  404 for an unknown tag, 422 for a bad name, 409 for a rename onto an existing tag.
- `DELETE /api/tags/<name>` removes the tag from the list and from the cards: 404 for an unknown tag, 409 when a card
  would be left with no tag (the message lists their keys) or when it is the last tag of the list.
- A successful write returns `tags` (as the GET) and `changed` (the cards whose `tags:` line was rewritten). 409 while an
  Ingest run is live, 500 when the rebuild failed (everything put back).
- Add, edit and remove read `tags.toml` strictly: a file that does not parse, has no `[tags]` table, a non-kebab-case tag
  name or a non-string description gets 422 and nothing is written (fix the file by hand). A rename gets 422 too when
  `collections.toml` is unusable. `GET` stays lenient.

## Collections

A Collection is a named group of papers: hand-picked, which can contain others, or a Smart collection, the papers that
match saved Library filters. They live in `collections.toml` of the Data root (ADR 0022). The core holds the file format and
the rules (`crates/core/src/collections.rs`); `src/collections.rs` serves and saves them.

The **side bar**, at the left of every view (`web/src/collections/`), lists All papers, Recently added, Not in a collection
and the tree of Collections, each with its number of papers. A click opens the Library on the papers of that entry, with
no paper open and no filter set, and marks it; it asks first when that would lose input. With no column sorted, the
papers are in the entry's own order, so Recently added opens newest first. The logo, the Library tab, Add papers and a
click on a tag or an author go back to all papers; Find in library and a paper opened from another view keep the open
entry. The button at the top of the side bar collapses and shows it (remembered in the browser). Settings has a switch for
each of the three fixed entries (`side_bar_hidden`); one switched off leaves the side bar at Save.

The side bar edits the Collections too. The **+** beside Collections names a new one at the top level; the **⋯** of a
row opens its actions: Rename, New collection inside (a hand-picked one only), Move up, Move down, Move into (the places
it can go) and Delete. Deleting asks first and names how many Collections inside go too; no paper is deleted, and when the
open Collection goes the Library shows all papers. A row can also be dragged: dropped on the top quarter of another row it
goes before it, on the bottom quarter after it, between them inside it as its last. The server refuses a move into itself, into
a Collection inside it or into a Smart collection, and the side bar shows its reason. A drop that changes nothing asks nothing.

Papers are put in a hand-picked Collection from the Library (`web/src/collections/CollectionMenu.svelte`), four ways. A box
at each row, and one in the header for all the shown rows, tick them; **Add to collection** then lists the hand-picked
Collections (a Smart collection is not listed). A ticked row that a filter hides is not added, and the ticks are cleared when
another entry opens. A row dragged onto a hand-picked Collection of the side bar adds it, or all the ticked rows when it is one
of them; a Smart collection or a fixed entry does not take the drop. A right-click (or Shift+F10 on a focused row) opens
the same list, for the ticked rows when the row is one of them, and in an open hand-picked Collection also **Remove from this
collection**. In the paper view, **Collections** shows which hand-picked Collections hold the paper (checked) and a click
adds or removes it there. Each way uses `POST /api/collections/<id>/papers/add` or `.../remove` (below): a paper is added once
and stays in its other Collections, and a paper that the open Collection shows only through one inside it is not removed: the
menu shows the server's reason, which names the Collection that holds it. The menus open on their first item, move with the
arrow keys, Home and End, and Escape closes them.

Smart collections are saved from the Library (`web/src/collections/SmartForm.svelte`). With a filter set (tag, author, year or the
text box), **Save as smart collection** asks for a name and a place: the top level or a hand-picked Collection, the open one by
default. Only the text filter of the box is saved, never a full-text query. Opening a Smart collection shows its saved filters as
a line of text and leaves the Library's own controls empty: they and the full-text search only narrow its papers and save nothing.
**Edit filters** loads the saved filters into the controls; the Library then shows what they match within the parent (the whole
base at the top level), the full-text search is off, and **Save** replaces the saved filters, **Save as new** makes another Smart
collection, **Cancel** drops the edit. Leaving with edited filters not saved asks first. The side bar marks a Smart collection
(*smart*) and says *tag gone* when its tag is no longer in the tag list. The matching rule is `matchesControls`
(`web/src/collections/collections.ts`), tested against `web/test/fixture-extra/smart-filter-cases.json`, which the core's
`Filters::matches` passes too.

The Collections are loaded again each time the Library loads its papers, and every 10 s with the counts of the nav
bar; when they list other papers than the Library shows (a synced file), it loads its papers again. If the file cannot be
read, the side bar shows the reason beside the last Collections it read, and All papers goes on working. An open
Collection that is gone gives way to all papers.

The rename of a tag and the rename or merge of an author rewrite the saved filters that use the name, with their other
files: all of them, or none. The file is then written, and put back on a failure, as in an edit (below).

An edit changes this file only and rebuilds nothing. It waits for the Dashboard's other writes (the write lock), but not for a
live Ingest run or Batch. It is saved through a temporary file renamed over the old one, so a save that fails (500) leaves the
file as it was. A file that cannot be read or is not valid gets 422 with the reasons, for every route below, and is never
written over: fix it by hand (`merlit check` names the same reasons).

- `GET /api/collections` returns `collections`, those with the same parent in the user's order: `id`, `name`, `parent` (an id, or null), `kind`
  (`picked` or `smart`), `filters` (`tag`, `author`, `year`, `text`, each null when not set; null for a hand-picked one), `own` (the paper
  folders added to it) and `papers` (the folders it shows, those of the Collections inside it included), and `tag_missing` (true when its filters use a tag that is
  no longer in the tag list). Beside them, the folders of the fixed entries: `all`, `recent` (added in the last 30 days, newest
  first) and `uncollected` (in no hand-picked Collection).
- `POST /api/collections` with `{"name": "...", "parent": "<id>", "filters": {"tag": "..."}}` creates one, the last of its parent: 201. Without
  `parent` it is at the top level; with `filters` it is a Smart collection.
- `PUT /api/collections/<id>` with any of `name`, `move` (`{"parent": "<id>" or null, "position": N}`: the place among the others
  there, from 0; the last without it) and `filters` (they replace the saved ones). All of it is saved, or nothing.
- `DELETE /api/collections/<id>` deletes it with every Collection inside it. The papers stay.
- `POST /api/collections/<id>/papers/add` and `.../papers/remove` with `{"papers": ["<folder>", ...]}`: all of them, or none. Adding
  one that is there already changes nothing; a paper shown through a Collection inside is removed in that one, which the
  refusal names.
- Each edit answers `{id}`. 404 for an unknown Collection or paper, 422 with the reason for a refused edit.
- An agent may read them, create a Collection (also a Smart one), rename one, and add or remove papers: these apply at
  once. Closed to it (403 with the reason): `move` and `filters` of the `PUT`, and the `DELETE`, which
  needs a Confirm request. A name, or a text of the filters, with a hidden character (a control or invisible one) is refused too.

## Add papers (Ingest runs)

The **Add papers** panel (opened by the nav's **Add papers** button, shown above the Library, **Close** hides it) scans for loose `papers/*.pdf` and supplements (PDFs inside a paper folder),
uploads PDFs from the browser (several at once, as new papers or as the supplement of a paper), and starts an
Ingest run on the ticked rows: the server writes `dashboard/ingest-<stamp>.json` (in the state folder) and launches
`merlit ingest run <status> --budget <ingest_budget_usd>` detached (`--ingest-launcher` overrides the
command), which runs one headless `/ingest-papers` agent per PDF, then index, bib, db and check once. Nothing is
committed. A run is refused while another run or a Batch started from this server is live, or while
`dashboard/ingest.lock` (state folder) exists; a Batch is refused while a run is live.

Every row has a bin icon: after a confirm, the PDF goes to the OS Recycle Bin (restorable from Explorer). Every upload is
kept in the Upload record, `dashboard/uploads.json` (state folder) (`{"uploads": [{"pdf", "uploaded"}]}`, local time), and
each scan the user asks for first moves the recorded uploads older than 30 days that are still loose to the Recycle Bin,
and names them (an agent's scan, and a reload after an agent's action, never do).
A PDF copied into `papers/` by hand is in no record and is never removed automatically; a PDF queued or processing in
the live run is never removed (its bin is disabled).

- `GET /api/ingest/scan` (`merlit ingest scan --json`, run in-process: `rate`, `papers`, `supplements`, `backfill`; plus `budget`, `expired`: the
  uploads just sent to the Recycle Bin, and `expire_warnings`; with `?expire=false`, or the agent header, none are sent).
- `POST /api/ingest/upload`, multipart: an optional `supplement_of` field (a paper folder), then `file` parts; each is
  saved under a cleaned name, never overwriting, and recorded in the Upload record (`saved`: paths, `errors`: `name`,
  `error`).
- `POST /api/ingest/remove` with `{"pdf": "papers/x.pdf"}`: sends that Loose PDF to the Recycle Bin (`removed`). A path
  that is not `papers/<name>.pdf` or `papers/<folder>/<name>.pdf`, or no such file, is 422; a PDF of the live run is 409.
- `POST /api/ingest/start` with `{"pdfs": ["papers/x.pdf", ...]}` (`status`, `warnings`; 409 while live).
- `GET /api/ingest/status` (`run`: the newest status file, entries left `queued` / `processing` by a run that is no
  longer live read `interrupted`; `live`; `log`: its tail).

The nav shows `Issues (N)` (open issues; red when one is a `severity: error`, the default, green otherwise) and
`Tasks N` (queued tasks, amber when N > 0), refreshed every 10 s.

## Issue queue

The Issues view lists `issues/*.md`, shows the `.lite.md` passage at the page an issue
cites ("PDF p. N") next to that PDF page (vendored pdf.js in `web/public/pdfjs/`), and
saves a ruling: `status: open` becomes `decided` and a `## Decision` section is appended
(format: `issues/README.md`). Nothing is committed. On a decided issue it shows
**Make task** (or, once one exists, the name and status of the task made from it) and **Mark done**. Make task
runs `merlit tasks generate --issue issues/<id>.md` and adds the task to the Selection (see Task stack). Mark done sets
`status: decided` to `done` and changes nothing else. Neither commits.

- `GET /api/issues`, `GET /api/issues/<id>` (issue plus passage; `raised_by` = the issue's `task:` line, `task` =
  `{name, status}` of the task made from it, or null), `POST /api/issues/<id>/ruling` with `{"text": "..."}`,
  `POST /api/issues/<id>/task` (results as for `from-issues` below), `POST /api/issues/<id>/done` (409 unless decided).
- `GET /api/pdf/<folder>` streams `<Data root>/papers/<folder>/not_to_use/<stem>.pdf`; 404 when the paper has none.

## Maintenance commands

The server runs four commands on the base, one at a time, in its own process (`src/maintenance.rs`): `check` (the base
check, `merlit check`), `rebuild` (`INDEX.md`, `library.bib`, then `records.sql` and `records.sqlite`, as `merlit build`),
`vectors` (the update of the Vector cache, `merlit embed`) and `templates` (the template files of the Data root, `merlit
data update`). Nothing is committed.

- `POST /api/maintenance/{command}` starts one and answers 202 at once with its status. 404 for another name; 409,
  naming the command that runs, while one runs; 409 for a `rebuild`, `vectors` or `templates` while a Batch or an Ingest
  run is live (a Batch started here, an Ingest run, or a lock of the Data root), with nothing written. The check runs
  then. A Batch or an Ingest run is refused (409) while a `rebuild`, `vectors` or `templates` runs.
- `GET /api/maintenance`: `check`, `rebuild`, `vectors` and `templates`, each `{state, progress, ended, error, result}`.
  `state` is `idle`, `running` (with a `progress` text), `done` or `failed` (with `error`); `ended` is the local time it
  ended; the state is kept in memory until the server stops. `result` is tagged by `kind`: `check` (`papers`, `errors`
  with `message`, `paper` and `kind`, `warnings`; a check that finds errors is `done`), `rebuild` (`files`, one
  `{file, error}` each, `error` the reason or null; `failed` when a file was not built), `vectors` (`embedded` texts out
  of `total`; `progress` reads `N of M texts embedded`) or `templates` (`lines`, the files written).
- The rebuild and the templates update hold the write lock (an edit waits for them). The vectors update writes the Vector
  cache in the state folder, not the base, takes minutes and holds no lock.
- Closed to agents: the POST is refused (403) and listed, and the GET is not open either.

The Maintenance view (nav bar tab, after Semantic) shows the four commands, each with what it does, a Run button, its
progress and its last result with the time. It reads `GET /api/maintenance` on opening and every 1.5 s while one runs, so a
command that was left running shows its progress on return. The check's errors are listed by paper, and a paper opens in
the Library; the warnings follow. Vectors and templates ask first, in the page (minutes and a model download; edits to the
template files are overwritten); Cancel sends no request. The agent's `view` command (`screen_view`) accepts `Maintenance`.

## Log

The server keeps a Log of what was asked of it and how it went (`src/log.rs`; not the agent activity list of the
Dashboard link, which is unchanged). It has three kinds of entry: an **action** (a request that changes or starts
something, with a plain name such as `Create collection` or `Save card <folder>`, who asked, `user` or `agent` by the
agent header, and `done`, `refused` (a 4xx answer) or `failed` (a 5xx one) with what was done or the server's reason), an **error** (a
failed `GET`, with its path and no query string, or an error the page reports; an identical one with no action since raises
`count` and `last`) and a **detail** (a button or box of the page that sent nothing). A Maintenance command, a Batch and an
Ingest run also leave an entry when this server sees them end (`Maintenance check ended`, `Batch ended`, `Ingest run
ended`, with the error, the exit of the launcher and, for an Ingest run, its final result); the entry of their start is
the one of the request. What a Confirm request makes run is the agent's: `Confirmed for the agent: <summary>`.

- `GET /api/log`: `{entries}`, newest first, each `{id, time, kind, name, source, outcome, reason, count, last}`.
- `POST /api/log` with `{"entries": [{"kind": "detail" | "error", "label": "...", "message": "..."}]}` (at most 50;
  `message` only for an error): 204. A label or message over its limit is cut; another kind, a field or an empty label is
  refused (422). The page's own calls of these two routes, and of the tabs' focus and result routes, are not logged.
- Closed to agents: both are refused (403), and the refusal is in the Log and in the activity list.
- Every route that is not a `GET` has a name in `NAMES` of `log.rs` or is in its list of bookkeeping routes; a test fails
  otherwise, so a new route is named when it is added. The reason of a request that takes a secret or typed text (an API
  key, the Contact e-mail) is not kept, and neither a body nor a query string is ever read.
- The Log view (nav bar tab after Maintenance; View > Log in the App window's menu; the agent's `view` command accepts
  `Log`) lists the entries newest first with the time, action, source (`You` or `Agent`), result, reason and count, and reads
  the Log again every 3 s while it is open. Entries of the details (a button or box that sent nothing) show only with Show
  details on, which the browser remembers. All or Errors only (the entries of kind `error` and the actions refused or
  failed), a text search over the lines, and Copy, which copies the lines shown as tab-separated text. The tab's red count is
  the errors above the last id the view showed, kept in `localStorage`, so a trimmed Log does not disturb it; the page reads
  it with the other counts every 10 s. When the Log cannot be read, the view says why.
- What the page reports (`web/src/log/record.ts`, installed by `main.ts`; one `POST /api/log` a second at most, and a send when
  the page is hidden). Details: one capture-phase `click` listener on the document, so a press with the pointer or the keyboard
  on a button (`button`, `role=button`, an `input` of type button, submit or reset) reads `Clicked: <label>`, the label being
  its aria-label, else its text (a count in it stays: `Clicked: Tasks 1`), else its title, else `unlabelled button`; the value
  of an input, a select or a text area is never read. A native menu command reads `Menu: <id>` (`view.log`), the collection name
  box `Name box opened` / `cancelled` (Cancel, Escape) / `closed`, the Add papers panel `Add papers panel opened` / `closed`.
  Errors: a script error, an unhandled rejection and a `fetch` of the App's counts that fails (`Server unreachable`; a failed
  GET the server answers, or a refused action, is the server's own entry). What cannot be sent is held in memory (the newest
  100; an identical error held counts up to 20 times) and sent in order when the server answers again; a failed send makes no
  entry. A page reload loses what is held.
- The newest 1,000 actions and errors and, apart, the newest 1,000 details are kept, in memory and in
  `log/log.jsonl` of the state folder of the Data root (one JSON line each; a line that does not parse is skipped; the
  file is rewritten when it holds about twice that). A file that cannot be written stops nothing: the entries stay in memory.

## Machine settings

`env/<MACHINE>/settings.toml` (MACHINE = `COMPUTERNAME` upper-cased; one tracked file per desktop, ADR 0002)
holds `pdfcraft_exe`, `default_ocr_cap`, `ingest_budget_usd` (USD per PDF for an Ingest run's agent, default 3, 0 < x ≤ 100), the optional `theme` (`system` | `light` | `dark`; absent means
`system`), `viewers` (extra "Open with" entries, `[[viewers]]` tables with `name` and `exe`), `last_viewer` and
`crossref_mailto` (the Crossref Contact e-mail, below), and `side_bar_hidden` (the fixed side-bar entries switched off: `all`,
`recent`, `uncollected`; absent means all shown). It is read on every request, so an edit applies without
a restart. The Settings view (gear icon) edits it; nothing is committed.

- `GET /api/settings` (`machine`, `file`, `settings`, `problems` per field, `default_pdfcraft`).
- `PUT /api/settings` with `{"pdfcraft_exe": "...", "default_ocr_cap": N, "theme": "..."}`: a PdfCraft path that is not a file, or a `theme` other than `system`, `light` or
  `dark`, or a viewer with no name, a built-in name (`pdfcraft`, `system`), a duplicate name or an `exe` that is not a
  file, or a `side_bar_hidden` entry that is not `all`, `recent` or `uncollected`, is refused (422) and nothing is written.
  The PUT replaces the whole file, so a client must send `theme`, `viewers` and `side_bar_hidden` back (the Settings view does); a PUT without `last_viewer` or `crossref_mailto` keeps the stored one, and a
  malformed `crossref_mailto` is refused (422).

### External services

The Settings view's second card, **External services**, holds what the Authors view's fetch and the paper
ingestion send to OpenAlex and Crossref, all of it optional.

API keys: the OpenAlex API key and the Crossref Metadata Plus API key. They are kept in the OS keyring by
the code behind `merlit apikeys` (`merlit_cli::apikeys`, in-process), never in `settings.toml`, which is
tracked (ADR 0005). A key the former `tools/base/apikeys.py` stored is still read, and clearing a key removes that
entry too. The `OPENALEX_API_KEY` or
`CROSSREF_PLUS_TOKEN` environment variable overrides the keyring, and a key that comes from one is shown read-only.
The server never returns a key value, and error texts are redacted.

- `GET /api/keys`: `{name: {label, env, set, source}}` for `openalex` and `crossref` (`source` is `env`, `keyring` or null).
- `PUT /api/keys/{name}` with `{"value": "..."}`: stores the key and returns its status. An empty value is 422, a value with white space is
  500 (the message never holds it) and an unknown name is 404.
- `DELETE /api/keys/{name}`: removes the key from the keyring and returns its status.

Crossref: every Crossref request of the base goes through the shared client (`merlit crossref`, also used by
`merlit ocr` and the authors Fetch), which picks the pool from what is
set. With the Metadata Plus key it uses **Metadata Plus** (paid). Otherwise, with a Contact e-mail, it uses **Polite**,
which is free and needs no account. With neither it uses **Public**. All three serve the same metadata. The Contact
e-mail is `crossref_mailto` in the machine settings (ADR 0006: tracked, not a secret); the `CROSSREF_MAILTO`
environment variable overrides it and is then shown read-only. The card shows the pool in use, the e-mail, the Plus
key control and a **Test connection** button. The routes call the code behind
`merlit crossref --root <root> ... --machine <machine>` in-process, so it reads the settings file this server
edits; no response holds the key.

- `GET /api/crossref`: `merlit crossref status --json`, i.e. `{mode, label, mailto, mailto_source, mailto_env, key_set,
  key_source, key_env, warnings}` (`mode` is `plus`, `polite` or `public`; `mailto_source` is `env`, `settings` or null).
- `PUT /api/crossref/mailto` with `{"value": "..."}`: saves the Contact e-mail (an empty value removes it) and returns
  the new status. An address not shaped `local@domain.tld` is 422 and nothing is written.
- `POST /api/crossref/test`: `merlit crossref test --json`. It sends one uncached request and returns `{mode, expected, pool, ok,
  status, rate_limit, interval, concurrency, key_rejected, message}`, where `pool` is Crossref's `x-api-pool` header and
  `ok` means its leading word is the expected pool.

The **Test connection** button also tests OpenAlex, and shows one result line per service:

- `POST /api/openalex/test`: `merlit openalex test --json`. It sends one uncached request and returns `{ok, state, key_set,
  key_source, status, budget_usd, remaining_usd, resets_at, message}`. With a key it asks `/rate-limit`: `state` is
  `accepted` (200, with the key's daily budget) or `rejected` (401). Without one it asks `/works` unauthenticated:
  `no_key`, with the free budget OpenAlex shares among the clients of this IP address. Anything else is `failed`. `ok`
  is true only for `accepted`; no response holds the key.

## Search

The search runs from the Library's search box. At startup the server indexes `papers/*/*.lite.md` (including `*.si.lite.md`),
`papers/*/card.md` and `notes/*.md`. Each file is kept as written and as stripped text
with a map back to the original: math delimiters are removed, LaTeX symbol commands
become Unicode (`2 \( \mu \) m` becomes `2 µm`), `\mathrm{X}` becomes `X`, Markdown
emphasis and the page markers are dropped. A file watcher (`notify`) re-indexes a changed,
new or removed file without a restart. The index is the Core crate's (`crates/core/src/search.rs`, with
`strip.rs`); the watcher is the server's (`src/search.rs`).

- `GET /api/search?q=<text>&limit=<n>` (default 50, at most 500): plain text,
  case-insensitive, white space ignored on both sides (the OCR spaces formulas out).
  With `&collection=<id>` or `&entry=all|recent|uncollected` (a fixed entry), only the files of the papers it shows are
  searched, so no note; `total` and `limit` then count those hits alone. 404 for an unknown Collection, 400 for both.
  Answers `{query, total, indexed_files, hits}`; a hit has `file`, `paper`, `kind`
  (`lite`, `si`, `card`, `note`), `page` (PDF page of the nearest preceding marker, null
  for cards and notes), `offset` and the original text `before`, `matched`, `after`.
  A match that ends inside a formula shows the whole formula.

## Semantic view

The Semantic view searches by meaning:
a query box, a Semantic/Hybrid switch, a Rerank toggle (on by default), results grouped by paper with their best passages
(a passage opens the paper at its page), and a Related-papers lookup. The server loads
`BAAI/bge-small-en-v1.5` (candle) on the first request and refreshes the
Vector cache (`cache/semantic/vectors.sqlite` of the state folder, ADR 0011) after the file
watcher sees a card or `.lite.md` change. A machine with no vectors yet is refused with a
pointer to `merlit embed` (the first build takes about 10 minutes).
Reranking reorders the top 30 papers with the cross-encoder `cross-encoder/ms-marco-MiniLM-L-6-v2`
(about 2.5 s per query on CPU, against about 40 ms without); Related papers is never reranked.
`merlit semantic-eval [--hybrid] [--json]` scores the ranking on `eval/semantic-questions.yaml` (ADR 0013).

- `GET /api/semantic?q=<text>&hybrid=0|1&rerank=0|1&limit=<n>` (default 10, 1–50; `rerank` defaults to 1): papers ranked by
  reciprocal rank fusion of card-vector, best-passage and (hybrid) BM25 term rankings, each
  with up to 3 passages (`source`, `page`, `similarity`, `text`).
- `GET /api/related?key=<Key>&limit=<n>`: the nearest papers by card vector.

Both answer 400 without their parameter, 404 for an unknown Key, 503 when the model or the
cache is not available. `/api/search` is unchanged.

## Task stack

The Tasks view lists `tasks/*.md` (status, paper, OCR pages), keeps the tasks you tick as the
Selection in `dashboard/selection.json` of the state folder, and starts a batch with the CLI's own
launcher: the Dashboard never runs a batch itself.

Start refuses when nothing is selected, when the batch this server started last is still alive, when a
selected task is `running` (in the Data root, or in a Staging copy `staging/<date>/tasks/` of the state folder:
the runner writes `running` only there), or when the batch of today still exists (its Staging copy or its mirror `staging/<date>.base`, or Change
sets not yet accepted or rejected). Otherwise it sets `status: queued` in the selected files of the Data root
(nothing is committed: the Data root is not in git), spawns `merlit tasks run --ocr-cap N --date <today>`
detached with stdout and stderr appended to `dashboard/batch-<date>.log` of the state folder, and clears the
Selection. If the launcher does not start, the files are put back as they were and the Selection is kept.
`N` is the OCR page cap typed in the view (default 0: tasks that declare OCR pages are skipped by the launcher, no
Mistral credits are spent).

The batch runs in a **Staging copy** of the Data root in the state folder (every file but the PDFs and OCR
responses of the papers, which its tools read from the Data root), and ends in one **Change set** per task under
`batches/<date>/<task>/` of the state folder: a `manifest.json` and the `before/` and `after/` files of every
changed, added or removed path. The Data root is not written while the batch runs. The **Batch review** of the
Tasks view lists the Change sets with a per-file diff of each path and accepts or rejects them (all of a batch, or
one task) with the CLI's own code (`merlit tasks accept|reject`): accept copies a Change set into the Data
root and refuses, naming the files, when one changed there since the batch started (INDEX.md, library.bib and the
records database are regenerated, not compared); reject drops it. A Change set is deleted once accepted or
rejected. The Change set of a task whose task file was settled elsewhere or is gone cannot be accepted: reject
drops it and leaves the task file as it is. A task queued in the Data root whose Change set still waits is not
run again by a later batch (the launcher skips it, and the preview says so).

The batch keeps running if the server stops. On Windows the launcher gets no console of its own
(`CREATE_NO_WINDOW`, so its claude children do not open windows), its own process group, and
`CREATE_BREAKAWAY_FROM_JOB`, to leave the job object of `cargo run`, which kills its children when the server
stops. If the job forbids breakaway the launcher still starts, Start returns a warning, and the batch will stop
with the server: **start batches from the built binary** (`merlit dashboard`), not `cargo run`.
On Linux and macOS the launcher gets a process group of its own. The `merlit` command must be on `PATH`
(`dashboard/install.ps1` puts it there), as for Add papers. Start, Make task, Tasks from decided issues and Add
papers look the program up on `PATH` only (not in the server's own folder, where Windows would look first, so
a `target/release/merlit.exe` of `cargo run` is not taken for the installed one) and run it by that path. When it is `merlit`, its
`--version` must print the version and build id of the CLI this server was built with
(`merlit 0.1.0 (build <id>)`, the id a hash of the sources of the CLI, the core and `crates/merlit`): otherwise the action is
refused, before anything is written, with what the installed one says and how to install the matching one
(`dashboard/install.ps1` installs one `merlit` that is both). A `--launcher` naming another program is only
looked up.
If the batch started but the Selection could not be cleared, that is a warning too, not an error.

The server answers only requests whose `Host` is `127.0.0.1`, `localhost` or `[::1]` with its own port, and whose
`Origin`, when present, is `http://` plus one of those (403 otherwise): a web page cannot reach it through a
DNS-rebinding name or a cross-site request.

- `GET /api/tasks` (`tasks` with `batch_running`, the dates of the batches whose Staging copy says the task is `running`,
  `errors`, `selection`), `PUT /api/tasks/selection` with `{"tasks": [...]}`,
  `POST /api/tasks/start` with `{"ocr_cap": N}`, `GET /api/tasks/log` (the end of the newest batch log).
- Batch review: `GET /api/tasks/review` (`{batches: [{date, tasks: [{task, status, note, paper, ocr_pages, files: [{path,
  kind, generated, before_bytes, after_bytes}]}]}], errors}`), `GET /api/tasks/review/file?date=&task=&path=` (`{path, kind,
  binary, before, after}`: the two sides as text, null for a side the file has not, `binary` for a file that is not
  UTF-8 text or larger than 1 MB), `POST /api/tasks/review/accept` and `/reject` with `{"date": "YYYY-MM-DD", "tasks":
  [...]}` (all of the batch's Change sets when `tasks` is empty or absent; `{"message": ...}`, 409 with the CLI's
  refusal, naming the files). All four are closed to agents.
- `POST /api/tasks/from-issues` (the **Tasks from decided issues** button) runs `merlit tasks generate --issues`, the
  decided issues only, never ingest or fix tasks. It answers `{"results": [{name, outcome, reason?}]}` (outcome
  `created`, `exists`, `skipped` or `issue filed`) and adds each created or existing task to the Selection. It
  queues nothing: Start does. A failing generator gives 500 with its output.
- `--generator "<program> [args]"` (default `merlit tasks generate`) replaces that command, as
  `--launcher` does for the batch.
- `--launcher "<program> [args]"` (default `merlit tasks run`, run from the repository root,
  split on white space) replaces the command; the tests use a stub and never start a real batch.

## Page frame: nav bar and status bar

Every page has the nav bar at the top: the Merlit logo (a button: the full Library, with no paper and no filter),
the tabs (Library, Issues, Tasks, Tags, References, Authors, Semantic, Maintenance, Log), Add papers and Settings; the open view's tab
is marked. The logo and the tabs go through the menu commands (`web/src/menuCommands.ts`), so a view or paper with
unsaved input asks first. The Log tab carries a red count of the errors logged since the Log view was last opened, in the App window too. A browser tab also shows in its nav bar the counts (open Issues, red when one is an error,
and queued Tasks), the agent link and the Data root. The App window (`merlit app`, known by `window.ipc`) keeps those
in a status bar at the bottom, and its nav bar does not repeat them; the agent link's panel opens upwards; a click on
a count opens its view. The agent's notices and the out-of-date message show under the nav bar, only when there is
one (`web/src/shell/`). Below the nav bar, every view has the side bar at its left (see Collections).

## Dashboard link (agents)

The Dashboard link lets an agent see and move the user's open Dashboard tab, search and read the base, and change it
through the server ([ADR 0008](../.work/adr/0008-mcp-control-of-dashboard.md)). The agent's side is a stdio MCP server,
`merlit mcp` (`crates/cli/src/mcp/`, the `merlit` command; it replaced `tools/base/dashboard_mcp.py`, whose
tools and answers it keeps), which calls this server and marks every request with the header
`X-Merlit-Agent: 1`. It talks to `http://127.0.0.1:7878`; set `MERLIT_DASHBOARD_URL` for another port (only
an `http` URL of `127.0.0.1` or `localhost` with a port is accepted). It is a separate process, so its tools are there
when the server is not running, and then say how to start it (`merlit app` or `merlit dashboard`, with the Data root).
It is registered through the dotfiles MCP manifest: the Hub-served entry `merlit`
runs `merlit mcp`, so the command must be on `PATH` (`./dashboard/install.ps1` installs it). It needs no Python.

A Dashboard built before the link does not have it: stop the running one, rebuild with `./dashboard/install.ps1` and
start it again (`-Run` starts it).

**It is not a security boundary.** The header and the limits below only restrict what the MCP tools can do. The local
API accepts any local program, as before: a request without the agent header is treated as the user's, so such a program
can call every route, and can read a tab id from `/api/link/status` and accept a Confirm request itself.

### In the tab

The nav bar of a browser tab (the status bar of the App window) always has the link button: **Agent link**, **Agent connected** (an agent called in the last 5 minutes) or
**Agent paused**. It opens a panel with **Pause** / **Resume** and the activity list: the latest 50 entries (screen
commands and screen reads, writes, Confirm requests and refusals), each with its outcome and reason. Other reads are not
listed. The pause state and the list are held in memory, so a server restart un-pauses and empties the list.

Screen tools and Confirm requests go to the target tab: the connected tab that had focus last. At most 4 tabs hold a
live channel (a browser opens only about 6 connections to one server). With more tabs, the least recently focused one
releases its channel and takes one again when it is focused or when one is free.

### Tools

| Group | Tools | What happens |
| --- | --- | --- |
| Link and screen state | `link_status`, `screen_read` (view, open paper and pages, open entry of the side bar, filters, search, open issue, unsaved input, text highlighted in the paper view) | reads only |
| Search and read | `search`, `list_papers`, `list_collections` (with their papers), `read_card`, `read_page`, `read_text`, `list_issues`, `read_issue`, `list_tasks`, `list_tags`, `list_authors`, `list_viewers`, `ingest_scan`, `ingest_status` | reads only; no tab needed |
| Semantic search | `search_semantic`, `search_hybrid`, `find_related` | reads only; run in the MCP process itself, so they work without the Dashboard (ADR 0012) |
| Screen | `screen_view`, `screen_filter`, `screen_search`, `screen_open_collection`, `screen_open_paper`, `screen_open_issue`, `screen_refresh` | moves the target tab at once |
| Apply at once | `edit_card`, `edit_author`, `fetch_author_details` (asks OpenAlex and Crossref, writes nothing), `save_author_proposals`, `add_tag`, `describe_tag`, `create_collection`, `rename_collection`, `add_to_collection`, `remove_from_collection`, `make_issue_task`, `select_tasks`, `open_pdf` | runs without a click |
| Confirm requests | `confirm_ingest`, `confirm_batch`, `confirm_ruling`, `confirm_mark_done`, `confirm_tag_rename`, `confirm_tag_remove`, `confirm_author_rename`, `confirm_collection_remove` | runs only after the user's click |
| Outcome | `confirm_outcome` | reads a Confirm request's state and result |

No tool reads or changes the settings or API keys, uploads or removes a PDF, deletes an Author entry, moves a
Collection, changes the saved filters of a Smart one, makes the tasks of all decided issues at once, pauses or resumes,
or accepts or rejects a Confirm request. An agent's ingest scan never sends old uploads to the Recycle Bin.

A screen tool is refused with no tab and fails when the tab gives no answer within 20 s. A screen command that would
discard unsaved input (the card edit form, the ruling box, the author panel, the Settings or Tags forms) is refused.

`screen_filter` and `screen_search` act in the open entry of the side bar and only narrow it: they never change the saved
filters of a Smart collection, and are refused while the user edits those. Their answer and `screen_read` name the entry
(`entry`: `{entry: all|recent|uncollected, name}` or `{collection: <id>, name}`). `screen_view` Library opens All papers, which
leaves it.

**Apply at once.** These run the same server code as the Dashboard's own controls: the same checks and rebuilds,
nothing committed. Each one is listed in the activity list. After a success the open tabs show a notice and load what
changed. A view that holds unsaved input is not loaded again: the notice says it is out of date and offers **Reload**.

**Confirm requests.** One waits or runs at a time, and asking needs a target tab. That tab shows a panel with what will
run: for an Ingest run the PDFs and the budget; for a Batch every
task the launcher would run (the Selection and the tasks already queued) and the OCR page cap; for a tag or
author change the cards it changes; for the deletion of a Collection that one and every one inside it, which all go
(the papers stay); for a Ruling the issue and the agent's draft, which the user may edit; for Mark
done the issue and its decision. Accepting runs the code of the Dashboard's own button, once. It takes a **mouse (or
touch) click only**: Enter and Space do not accept and Escape does nothing, so a request cannot be accepted from the
keyboard. The buttons take a click only 1.5 s after the panel appears or the window comes back. A request ends without
running when it is rejected, after 10 minutes, on Pause, when its tab closes or loses its channel, or when what it
showed has changed by the time it is accepted (`stale`). The agent reads the outcome with `confirm_outcome`; the server
keeps the last 20 ended requests until it restarts.

### Pause

While paused, every agent request is refused with the reason, reads included; screen commands that wait end at once
(they may or may not have run), and a Confirm request that waits is cancelled. Pause is checked **when a request
arrives**: a write the server has already accepted still finishes (also one waiting for another write), an Author fetch
already running still returns its answer, and a Confirm action the user has already accepted still finishes.

### Other limits

- The check that nothing changed since a Confirm request was asked holds off the Dashboard's own writes only. It cannot
  exclude that another program (an editor, git, a shell, a sync client, an Ingest run's or a Batch's agents) changes a
  file in the milliseconds between the check and the action. An Ingest run or a Batch also reads its files later, as it
  runs.

### Routes

Every route is behind the Host / Origin guard (see Task stack). For a request with the agent header the server denies
by default. Open to it are the GET routes that change nothing (health, papers, their files and figures, PDFs, search, authors,
tags, Collections, viewers, issues, tasks, ingest scan and status), the writes behind the apply-at-once tools, and
the agent routes below. The rest answers 403 with the reason (a protected action names the Confirm request it needs; a
rename through `PUT /api/tags/{name}`, a rename or merge through `PUT /api/authors/{name}`, or a move or new filters
through `PUT /api/collections/{id}`, is refused too). While paused an agent gets 423, and the tab-only routes still
answer it 403. Errors are `{"error": "<reason>"}` (a body the server cannot read may get plain text). `src/link.rs` and `src/confirm.rs` document the bodies.

Agent routes:

- `GET /api/link/status`: `paused`, `agentConnected`, `agentRecentMs`, `tabs`, `freeChannels`, `target`, `activity`,
  `changes`, `changesDroppedAt` and `confirm` (the request that waits or runs, or null). The tab reads it too.
- `POST /api/link/command` with `{"command": "view" | "filter" | "search" | "open_collection" | "open_paper" | "open_issue" |
  "refresh", "args": {...}}`: `{tab, result}`; 409 refused, 423 paused (for any caller), 502 the tab failed or closed, 504 no
  answer in time.
- `GET /api/link/screen`: `{tab, screen}`, with the same errors.
- `POST /api/link/confirm` with `{"action": "ingest" | "batch" | "ruling" | "done" | "tag_rename" |
  "tag_remove" | "author_rename" | "collection_remove", ...}`: the request, `pending`, with its `preview`.
- `GET /api/link/confirm/{id}`: the request now; `state` is `pending`, `running`, `done` (with `result`), `failed`,
  `rejected`, `expired`, `stale` or `cancelled` (with `reason`).

Tab-only routes:

- `GET /api/link/events?focusedAt=<ms>`: the tab's channel (Server-Sent Events `hello`, `state`, `command`, `confirm`
  and `release`).
- `POST /api/link/tabs/{id}/focus`, and `POST /api/link/tabs/{id}/result` (the tab's answer to a command).
- `POST /api/link/pause` and `POST /api/link/resume`.
- `POST /api/link/confirm/{id}/accept` (`{tab, text?}`) and `POST /api/link/confirm/{id}/reject`.

## Develop the front end

`cd web && npm run dev` serves Vite with `/api` proxied to port 7878.

### JavaScript that stays

The front end is TypeScript (`allowJs` is off in `web/tsconfig.json`). The only tracked `.js`, `.mjs` or
`.cjs` files are `web/public/pdfjs/**`, the vendored pdf.js build served as is, and no `.py` file is left.

## Test

```bash
cargo test --workspace
```

This runs the server's tests and the Core crate's (`crates/core`).

`merlit setup` writes the Merlit icon in the folder `MERLIT_ICON_DIR` when that is set, instead of the Start menu or
`~/Applications`. `.cargo/config.toml` sets it, so `cargo run` and the tests never touch the real ones.

## Core crate

The read side of the base lives in `crates/core` (`merlit-core`), a library with no file-system,
network or async code of its own. Its modules: `frontmatter`, `strip`,
`papers` (Library, paper view, pages and texts), `citations`, `references` (the Listed references, their types and the
import of BibTeX and RIS), `document_citation` (the data of a citation in a Word document), `issues` (list, issue, cited passage, task
name), `tags` and `authors` (read and parse), `records` (the `records.yaml` reader, validator, canonical writer
and migrations) and `records_db` (the rows and SQL text of the records database), and `search` (the index,
without a watcher). Each takes a
`FileSource` (`crates/core/src/source.rs`): read a file, list a folder, is it a file or a folder, by a
`/`-separated path relative to the repository root. The server's implementation is `DiskSource`
(`crates/cli/src/source.rs`, shared with the `merlit` command; `src/source.rs` re-exports it); the core's own `MemSource`, a map of paths to bytes, serves its unit tests, and a server
test checks that both give the same answers on the golden corpus. The read routes call the core; the
writes (tag rename, author rename and merge, card edit, rulings), the PDF route, figures and the watcher
stay in the server and use the core's parsers. The read routes answer with the core's types (a few wrap
them in a small object: `{tags}`, `{authors}`, `{issue, context}`, `{page, si, text}`, `{si, file, text}`).
Those wrappers are the structs of `crates/core/src/api.rs` (`TagList`, `AuthorList`, `IssueDetail`,
`PageText`, `FullText`), not `json!` objects.

## Generated API types

The only Rust to TypeScript boundary is `web/src/generated/api.d.ts`: the DTO structs of the `/api`
payloads (the core's, `crates/core/src/api.rs`, and the server's, `src/dto.rs` plus the write-side
structs of `authors.rs`, `tags.rs`, `tasks.rs`, `settings.rs`, `cardmeta.rs`, `link.rs`) derive
[`tsify`](https://crates.io/crates/tsify)'s `Tsify`. The core derives it behind its `ts` feature
(`#[cfg_attr(feature = "ts", derive(tsify::Tsify))]`; the feature pulls `tsify` and `wasm-bindgen`); the server derives it in the test
build only (`cfg_attr(test, ...)`), so the shipped binary carries none of it. `dto::typegen::declarations`
(`src/dto.rs`) is the one list of exported types; the test `generated_api_types_are_current` fails when the
committed file differs from a fresh generation. Regenerate after changing a DTO:

```bash
GENERATE_API_TYPES=1 cargo test -p merlit-dashboard generated_api_types
```

and commit the file (LF line ends; no hand edits). A handler that answers with a typed struct goes through
`dto::sorted`, which writes it through `serde_json::Value` like the old `json!` answers, so the wire bytes
and key order stay as they were. The views import these types (`import type { Paper } from
'../generated/api.js'`); a view that needs fewer fields derives its type with `Pick` / `Partial` from the
generated one (`screen/screen.ts`, `link/link.ts`, `confirm/confirm.ts`), never a copy of the shape. The
`preview` and `result` of a Confirm request are generated too: `confirm.rs` builds each preview from one struct
per action (`dto::IngestPreview`, `BatchPreview`, `RulingPreview`, `DonePreview`,
`TagRenamePreview`, `TagRemovePreview`, `AuthorRenamePreview`, `CollectionRemovePreview`) through `dto::to_value`, which gives the same
sorted `Value` the old `json!` did (`dto::preview_bytes` tests it), and `Confirm['result']` is the union of the
written / started answers. `ConfirmDialog.svelte` and `confirm/confirm.ts` only narrow those unions by action.
Not generated, because the Rust side only passes them through as JSON: the Ingest scan and status (`merlit ingest
scan --json` and the status file), the authors Fetch proposals, the API keys, and Crossref and OpenAlex answers (their
types stay local in `Ingest.svelte`, `Authors.svelte` and `Settings.svelte`).
