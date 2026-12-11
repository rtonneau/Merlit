# LiterArthur dashboard

A local web dashboard for the knowledge base: a Rust server (axum) that embeds a
Svelte + Vite front end in the binary. It listens on 127.0.0.1 only.

## Build

One step, on Windows (install or update): `./dashboard/install.ps1` from the repository root
(`-Pull` runs `git pull --ff-only` first, `-Run [-Port N]` starts the built binary afterwards).
By hand:

```bash
cd dashboard/web && npm install && npm run build   # writes web/dist
cd ../.. && cargo build                            # workspace root; embeds web/dist
```

Build the front end before `cargo build`: the binary embeds `web/dist`.

`install.ps1` also installs the `literarthur` command (`cargo install --path crates/cli --locked --force`,
into `~/.cargo/bin`, which must be on `PATH`). The server does not run it: it links the CLI crate's
`settings` module (`crates/cli/src/settings.rs`; `dashboard/src/settings.rs` re-exports it and adds the
validation). Skills and mcp-hub (`literarthur mcp`) call `literarthur` from `PATH` and stop with an error naming
`install.ps1` when it is missing. Cargo tests use the binary they built (`CARGO_BIN_EXE_literarthur`).

## Run

```bash
cargo run -p literarthur-dashboard -- --data <path-to-data-root>            # http://127.0.0.1:7878
cargo run -p literarthur-dashboard -- --port 8000 --data <path-to-data-root>
```

`--port` defaults to 7878; `--data` (alias `--root`) defaults to `LITERARTHUR_DATA`, else `data_root` of the User config.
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
**Save** sends only the changed fields; the server validates them as `literarthur check` does, rewrites only those lines of
`card.md`, then runs `literarthur build index` and `literarthur build bib --card-wins <key> <changed fields>` (in-process:
`literarthur_cli::build`), so the edit also wins over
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
and starts `digiplot_exe` on it (`literarthur figures open`). **Import** (a ready panel) stores the saved Figure as the
panel's Digitisation, method `manual`, by `user` (`literarthur figures import`; a guarded re-import is refused with
its reasons). **Overlay** shows the Digitisation's Overlay and moves the PDF pane to the Figure's page, so the two can
be compared; **Mark verified**, next to the Overlay, sets `verified: {date}` on the block and `verified: {date, page}`
on each of its records, then rebuilds `records.sql` and `records.sqlite`. Nothing is committed (Publish does it).

- `GET /api/papers/<folder>/figures` (`screened`, `figures`: `id`, `name`, `kind`, `hint`, `page`, `source`, `parts`: per
  panel `status` (`tagged`, `ready`, `digitised`, `verified`), `ready`, `digitisation`); 422 when `figures.yaml` is invalid.
  It is a route of its own: `papers::Detail` is shared with the Mobile Dashboard.
- `GET /api/papers/<folder>/digitised/<file>` (a file of the paper's `digitised/`, e.g. an Overlay; plain file names only).
- `POST /api/papers/<folder>/figures/open` with `{"id": "img-3.jpeg"}` (optional), `.../import` and `.../verify` with
  `{"id", "panel"?}`: `{message}`, 422 with the command's reason, 404 for an unknown paper. All three are closed to agents;
  Mark verified is the user's click and has no Confirm request (a human compared the Overlay with the page).

The filters combine: tag, author (the card's "Surname I." form) and year dropdowns, plus the text box. In the
table, a tag badge is a button: a click shows the Library filtered by that tag. The paper view header lists the
authors, each name a button, and its tag badges are buttons too. Clicking a tag or an author there (or in the table)
closes the paper, clears the other filters and the text, and sets that one filter. `GET /api/papers` carries each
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

## Authors view

The **Authors** button lists every author of the base: name (the card's form), full name when known, ORCID (a link to
orcid.org), affiliation, and paper count (hover for the keys). Click a header to sort (an unknown full name sorts last);
the box filters by name, full name, ORCID and affiliation. Clicking an author opens the Library filtered by that author.
An entry of `authors.toml` that no card uses any more is greyed with an "unused" badge. Hovering an author name in a
paper view shows the full name, affiliation and ORCID.

**Edit** on a row opens a side panel (Escape closes it) with Name, Full name, ORCID, Affiliation and E-mail, the
entry's papers, and Fetch, Save and Delete (Delete only for an unused entry). Save writes `authors.toml` (AGENTS.md,
Authors) and runs `literarthur build db` (in-process: `literarthur_cli::build::db`); a changed ORCID or affiliation
gets the source `manual`. A new Name renames the author: the `authors:` line of every card using it is rewritten, then
`literarthur build index`, `bib` and `db` run (in-process). Renaming
onto a name that exists already shows a merge preview first; the merge keeps the target's non-empty fields and fills
its empty ones, and is refused when the two have different ORCIDs or e-mails. Every write puts all touched files back
(cards, `authors.toml`, INDEX.md, library.bib, records.sql, records.sqlite) when the rebuild fails, and nothing is
committed. A write is refused while an Ingest run is live.

**Fetch** (in the panel) and **Fetch all** (above the table) run `literarthur authors fetch --json` (in-process:
`literarthur_cli::authors`, with the server's API keys and Contact e-mail), which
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
  reader, rules and writer are the core's (`literarthur authors dump` writes the same bytes).
- `PUT /api/authors/<name>` body `{name?, full_name?, orcid?, affiliation?, email?, merge?}` (a missing field stays,
  `""` clears it): 400 with `problems` per field, 409 with a `merge` preview (`from`, `into`, `can_merge`, `conflicts`,
  `fields`, `cards`) when the new name exists and `merge` is not `true`.
- `DELETE /api/authors/<name>`: 409 while a card uses the name, 404 when unknown.
- `POST /api/authors/fetch` body `{author?}`: the fetch JSON (`proposals`, `conflicts`, `errors`); it writes nothing.
- `POST /api/authors/accept` body `{proposals: [{name, field, proposed, source}]}`: all or nothing, 400 with
  `problems` on a bad row.
- Every write returns `{authors, author, changed}` (`changed` = the cards whose `authors:` line was rewritten); 422 for a
  malformed `authors.toml`, 500 when the rebuild failed.

## Tags view

The **Tags** button lists the tag list, `tags.toml` (ADR 0003), in file order: the tag (its badge), its description (edit it
in the row; **Save** appears once it differs), the number of cards that use it (hover for their keys) and the actions.
**Add a tag** takes a kebab-case name (the check's `TAG_NAME`, `crates/core/src/tags.rs`) and an optional description; the tag goes at the end of the
list. **Rename** rewrites the tag in the list (same place) and on every card that uses it; it is refused onto an existing
tag (no merging). **Remove** first shows the cards it will change, then asks for confirmation; it strips the tag
from those cards and from the list. It is refused (409, nothing written) when a card has no other tag, because `literarthur check`
requires every card to have one (the confirmation lists those cards and disables **Remove the tag**), and when it is the
last tag of the list (`literarthur check` rejects an empty list). Tag badges in the Library table and the paper header show the description as a tooltip.

`tags.toml` is written by one deterministic writer: the header comment kept, `[tags]`, then one `name = "description"`
line per tag in list order, descriptions escaped as TOML strings. A rename or a removal rewrites only the `tags:` line of
each affected card (the inline list `[a, b]`, a trailing `# comment` and the line endings kept). Every write then runs
`literarthur build index` and `literarthur build bib` (in-process); on any failure `tags.toml`, the cards, `INDEX.md` and `library.bib` are put back and the
error is returned. Nothing is committed. A write is refused while an Ingest run is live. (`literarthur build bib` reads no tag today,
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
  name or a non-string description gets 422 and nothing is written (fix the file by hand). `GET` stays lenient.

## Add papers (Ingest runs)

The **Add papers** panel (opened by the nav's **Add papers** button, shown above the Library, **Close** hides it) scans for loose `papers/*.pdf` and supplements (PDFs inside a paper folder),
uploads PDFs from the browser (several at once, as new papers or as the supplement of a paper), and starts an
Ingest run on the ticked rows: the server writes `dashboard/ingest-<stamp>.json` (in the state folder) and launches
`literarthur ingest run <status> --budget <ingest_budget_usd>` detached (`--ingest-launcher` overrides the
command), which runs one headless `/ingest-papers` agent per PDF, then index, bib, db and check once. Nothing is
committed. A run is refused while another run or a Batch started from this server is live, or while
`dashboard/ingest.lock` (state folder) exists; a Batch is refused while a run is live.

Every row has a bin icon: after a confirm, the PDF goes to the OS Recycle Bin (restorable from Explorer). Every upload is
kept in the Upload record, `dashboard/uploads.json` (state folder) (`{"uploads": [{"pdf", "uploaded"}]}`, local time), and
each scan the user asks for first moves the recorded uploads older than 30 days that are still loose to the Recycle Bin,
and names them (an agent's scan, and a reload after an agent's action, never do).
A PDF copied into `papers/` by hand is in no record and is never removed automatically; a PDF queued or processing in
the live run is never removed (its bin is disabled).

- `GET /api/ingest/scan` (`literarthur ingest scan --json`, run in-process: `rate`, `papers`, `supplements`, `backfill`; plus `budget`, `expired`: the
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
runs `literarthur tasks generate --issue issues/<id>.md` and adds the task to the Selection (see Task stack). Mark done sets
`status: decided` to `done` and changes nothing else. Neither commits.

- `GET /api/issues`, `GET /api/issues/<id>` (issue plus passage; `raised_by` = the issue's `task:` line, `task` =
  `{name, status}` of the task made from it, or null), `POST /api/issues/<id>/ruling` with `{"text": "..."}`,
  `POST /api/issues/<id>/task` (results as for `from-issues` below), `POST /api/issues/<id>/done` (409 unless decided).
- `GET /api/pdf/<folder>` streams `<Data root>/papers/<folder>/not_to_use/<stem>.pdf`; 404 when the paper has none.

## Machine settings

`env/<MACHINE>/settings.toml` (MACHINE = `COMPUTERNAME` upper-cased; one tracked file per desktop, ADR 0002)
holds `pdfcraft_exe`, `default_ocr_cap`, `ingest_budget_usd` (USD per PDF for an Ingest run's agent, default 3, 0 < x ≤ 100), the optional `theme` (`system` | `light` | `dark`; absent means
`system`), `viewers` (extra "Open with" entries, `[[viewers]]` tables with `name` and `exe`), `last_viewer` and
`crossref_mailto` (the Crossref Contact e-mail, below). It is read on every request, so an edit applies without
a restart. The Settings view (gear icon) edits it; nothing is committed.

- `GET /api/settings` (`machine`, `file`, `settings`, `problems` per field, `default_pdfcraft`).
- `PUT /api/settings` with `{"pdfcraft_exe": "...", "default_ocr_cap": N, "theme": "..."}`: a PdfCraft path that is not a file, or a `theme` other than `system`, `light` or
  `dark`, or a viewer with no name, a built-in name (`pdfcraft`, `system`), a duplicate name or an `exe` that is not a
  file, is refused (422) and nothing is written. The PUT replaces the whole file, so a client must send `theme` and
  `viewers` back (the Settings view does); a PUT without `last_viewer` or `crossref_mailto` keeps the stored one, and a
  malformed `crossref_mailto` is refused (422).

### External services

The Settings view's second card, **External services**, holds what the Authors view's fetch and the paper
ingestion send to OpenAlex and Crossref, all of it optional.

API keys: the OpenAlex API key and the Crossref Metadata Plus API key. They are kept in the OS keyring by
the code behind `literarthur apikeys` (`literarthur_cli::apikeys`, in-process), never in `settings.toml`, which is
tracked (ADR 0005). A key the former `tools/base/apikeys.py` stored is still read, and clearing a key removes that
entry too. The `OPENALEX_API_KEY` or
`CROSSREF_PLUS_TOKEN` environment variable overrides the keyring, and a key that comes from one is shown read-only.
The server never returns a key value, and error texts are redacted.

- `GET /api/keys`: `{name: {label, env, set, source}}` for `openalex` and `crossref` (`source` is `env`, `keyring` or null).
- `PUT /api/keys/{name}` with `{"value": "..."}`: stores the key and returns its status. An empty value is 422, a value with white space is
  500 (the message never holds it) and an unknown name is 404.
- `DELETE /api/keys/{name}`: removes the key from the keyring and returns its status.

Crossref: every Crossref request of the base goes through the shared client (`literarthur crossref`, also used by
`literarthur ocr` and the authors Fetch), which picks the pool from what is
set. With the Metadata Plus key it uses **Metadata Plus** (paid). Otherwise, with a Contact e-mail, it uses **Polite**,
which is free and needs no account. With neither it uses **Public**. All three serve the same metadata. The Contact
e-mail is `crossref_mailto` in the machine settings (ADR 0006: tracked, not a secret); the `CROSSREF_MAILTO`
environment variable overrides it and is then shown read-only. The card shows the pool in use, the e-mail, the Plus
key control and a **Test connection** button. The routes call the code behind
`literarthur crossref --root <root> ... --machine <machine>` in-process, so it reads the settings file this server
edits; no response holds the key.

- `GET /api/crossref`: `literarthur crossref status --json`, i.e. `{mode, label, mailto, mailto_source, mailto_env, key_set,
  key_source, key_env, warnings}` (`mode` is `plus`, `polite` or `public`; `mailto_source` is `env`, `settings` or null).
- `PUT /api/crossref/mailto` with `{"value": "..."}`: saves the Contact e-mail (an empty value removes it) and returns
  the new status. An address not shaped `local@domain.tld` is 422 and nothing is written.
- `POST /api/crossref/test`: `literarthur crossref test --json`. It sends one uncached request and returns `{mode, expected, pool, ok,
  status, rate_limit, interval, concurrency, key_rejected, message}`, where `pool` is Crossref's `x-api-pool` header and
  `ok` means its leading word is the expected pool.

The **Test connection** button also tests OpenAlex, and shows one result line per service:

- `POST /api/openalex/test`: `literarthur openalex test --json`. It sends one uncached request and returns `{ok, state, key_set,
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
  Answers `{query, total, indexed_files, hits}`; a hit has `file`, `paper`, `kind`
  (`lite`, `si`, `card`, `note`), `page` (PDF page of the nearest preceding marker, null
  for cards and notes), `offset` and the original text `before`, `matched`, `after`.
  A match that ends inside a formula shows the whole formula.

## Semantic view

The Semantic view (desktop only; the Mobile Dashboard has no model) searches by meaning:
a query box, a Semantic/Hybrid switch, a Rerank toggle (on by default), results grouped by paper with their best passages
(a passage opens the paper at its page), and a Related-papers lookup. The server loads
`BAAI/bge-small-en-v1.5` (candle) on the first request and refreshes the
Vector cache (`cache/semantic/vectors.sqlite` of the state folder, ADR 0011) after the file
watcher sees a card or `.lite.md` change. A machine with no vectors yet is refused with a
pointer to `literarthur embed` (the first build takes about 10 minutes).
Reranking reorders the top 30 papers with the cross-encoder `cross-encoder/ms-marco-MiniLM-L-6-v2`
(about 2.5 s per query on CPU, against about 40 ms without); Related papers is never reranked.
`literarthur semantic-eval [--hybrid] [--json]` scores the ranking on `eval/semantic-questions.yaml` (ADR 0013).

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
(nothing is committed: the Data root is not in git), spawns `literarthur tasks run --ocr-cap N --date <today>`
detached with stdout and stderr appended to `dashboard/batch-<date>.log` of the state folder, and clears the
Selection. If the launcher does not start, the files are put back as they were and the Selection is kept.
`N` is the OCR page cap typed in the view (default 0: tasks that declare OCR pages are skipped by the launcher, no
Mistral credits are spent).

The batch runs in a **Staging copy** of the Data root in the state folder (every file but the PDFs and OCR
responses of the papers, which its tools read from the Data root), and ends in one **Change set** per task under
`batches/<date>/<task>/` of the state folder: a `manifest.json` and the `before/` and `after/` files of every
changed, added or removed path. The Data root is not written while the batch runs. The **Batch review** of the
Tasks view lists the Change sets with a per-file diff of each path and accepts or rejects them (all of a batch, or
one task) with the CLI's own code (`literarthur tasks accept|reject`): accept copies a Change set into the Data
root and refuses, naming the files, when one changed there since the batch started (INDEX.md, library.bib and the
records database are regenerated, not compared); reject drops it. A Change set is deleted once accepted or
rejected. The Change set of a task whose task file was settled elsewhere or is gone cannot be accepted: reject
drops it and leaves the task file as it is. A task queued in the Data root whose Change set still waits is not
run again by a later batch (the launcher skips it, and the preview says so).

The batch keeps running if the server stops. On Windows the launcher gets no console of its own
(`CREATE_NO_WINDOW`, so its claude children do not open windows), its own process group, and
`CREATE_BREAKAWAY_FROM_JOB`, to leave the job object of `cargo run`, which kills its children when the server
stops. If the job forbids breakaway the launcher still starts, Start returns a warning, and the batch will stop
with the server: **start batches from the built binary** (`target/release/literarthur-dashboard`), not `cargo run`.
On Linux and macOS the launcher gets a process group of its own. The `literarthur` command must be on `PATH`
(`dashboard/install.ps1` puts it there), as for Add papers. Start, Make task, Tasks from decided issues and Add
papers look the program up on `PATH` only (not in the server's own folder, where Windows would look first and
a stale `target/release/literarthur.exe` may sit) and run it by that path. When it is `literarthur`, its
`--version` must print the version and build id of the CLI this server was built with
(`literarthur 0.1.0 (build <id>)`, the id a hash of the CLI's and the core's sources): otherwise the action is
refused, before anything is written, with what the installed one says and how to install the matching one
(`dashboard/install.ps1` installs both from the same sources). A `--launcher` naming another program is only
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
- `POST /api/tasks/from-issues` (the **Tasks from decided issues** button) runs `literarthur tasks generate --issues`, the
  decided issues only, never ingest or fix tasks. It answers `{"results": [{name, outcome, reason?}]}` (outcome
  `created`, `exists`, `skipped` or `issue filed`) and adds each created or existing task to the Selection. It
  queues nothing: Start does. A failing generator gives 500 with its output.
- `--generator "<program> [args]"` (default `literarthur tasks generate`) replaces that command, as
  `--launcher` does for the batch.
- `--launcher "<program> [args]"` (default `literarthur tasks run`, run from the repository root,
  split on white space) replaces the command; the tests use a stub and never start a real batch.

## Publish

The header's **Publish (N)** button commits the base content and pushes it to `origin/main`, so the Mobile
Dashboard's Sync sees it. `N` counts the changed or untracked files under `papers/`, `issues/`, `synthesis/`,
`notes/`, `tasks/`, `INDEX.md`, `library.bib`, `records.sql`, `records.sqlite`, `tags.toml` and `authors.toml`
(`GET /api/publish` returns `{branch, files, ahead, busy}`); `↑M` shows local commits `origin/main` lacks.
The button is disabled when there is nothing to publish, while an Ingest run or a Batch is live, and when the
checkout is not on `main`.

One click (`POST /api/publish`) adds and commits those paths only (`git commit -- <paths>`: code, `env/`, lockfiles
and files staged outside the scope stay out) with a generated message: the subject is
`ingest: N papers (Key1, Key2, …)` when papers were added (a new `card.md`), else `base: <counts>` such as
`base: 3 cards edited, 1 issue`; the body lists the added papers with their titles, then the edited cards, updated
papers, issues, tasks, synthesis pages, notes, tags and authors. Then `git pull --rebase --autostash origin main`
and `git push origin main`, with the machine's own git identity and credentials.

- The pre-commit hook (`literarthur check`) runs as for any commit; when it fails nothing is committed, the paths Publish
  staged are unstaged again and the hook's output is shown.
- A rebase conflict (two machines rewrote `INDEX.md`, say) is aborted: the local commit is kept and git's message
  is shown; resolve it by hand (`git pull --rebase`, then `literarthur build index`, `bib` or `db` for a
  generated file).
- A failed push keeps the commit; the button then shows `↑1`, and the next Publish only pushes.

## Dashboard link (agents)

The Dashboard link lets an agent see and move the user's open Dashboard tab, search and read the base, and change it
through the server ([ADR 0008](../.work/adr/0008-mcp-control-of-dashboard.md)). The agent's side is a stdio MCP server,
`literarthur mcp` (`crates/cli/src/mcp/`, the `literarthur` command; it replaced `tools/base/dashboard_mcp.py` with the
same tools, texts and answers), which calls this server and marks every request with the header
`X-LiterArthur-Agent: 1`. It talks to `http://127.0.0.1:7878`; set `LITERARTHUR_DASHBOARD_URL` for another port (only
an `http` URL of `127.0.0.1` or `localhost` with a port is accepted). It is a separate process, so its tools are there
when the server is not running, and then say how to start it (naming the repository given with `--root`, else the one
the command was built from). It is registered through the dotfiles MCP manifest: the Hub-served entry `literarthur`
runs `literarthur mcp`, so the command must be on `PATH` (`./dashboard/install.ps1` installs it). It needs no Python.

A Dashboard built before the link does not have it: stop the running one, rebuild with `./dashboard/install.ps1` and
start it again (`-Run` starts it).

**It is not a security boundary.** The header and the limits below only restrict what the MCP tools can do. The local
API accepts any local program, as before: a request without the agent header is treated as the user's, so such a program
can call every route, and can read a tab id from `/api/link/status` and accept a Confirm request itself.

### In the tab

The header always has the link button: **Agent link**, **Agent connected** (an agent called in the last 5 minutes) or
**Agent paused**. It opens a panel with **Pause** / **Resume** and the activity list: the latest 50 entries (screen
commands and screen reads, writes, Confirm requests and refusals), each with its outcome and reason. Other reads are not
listed. The pause state and the list are held in memory, so a server restart un-pauses and empties the list.

Screen tools and Confirm requests go to the target tab: the connected tab that had focus last. At most 4 tabs hold a
live channel (a browser opens only about 6 connections to one server). With more tabs, the least recently focused one
releases its channel and takes one again when it is focused or when one is free.

### Tools

| Group | Tools | What happens |
| --- | --- | --- |
| Link and screen state | `link_status`, `screen_read` (view, open paper and pages, filters, search, open issue, unsaved input, text highlighted in the paper view) | reads only |
| Search and read | `search`, `list_papers`, `read_card`, `read_page`, `read_text`, `list_issues`, `read_issue`, `list_tasks`, `list_tags`, `list_authors`, `list_viewers`, `publish_status`, `ingest_scan`, `ingest_status` | reads only; no tab needed |
| Semantic search | `search_semantic`, `search_hybrid`, `find_related` | reads only; run in the MCP process itself, so they work without the Dashboard (ADR 0012) |
| Screen | `screen_view`, `screen_filter`, `screen_search`, `screen_open_paper`, `screen_open_issue`, `screen_refresh` | moves the target tab at once |
| Apply at once | `edit_card`, `edit_author`, `fetch_author_details` (asks OpenAlex and Crossref, writes nothing), `save_author_proposals`, `add_tag`, `describe_tag`, `make_issue_task`, `select_tasks`, `open_pdf` | runs without a click |
| Confirm requests | `confirm_publish`, `confirm_ingest`, `confirm_batch`, `confirm_ruling`, `confirm_mark_done`, `confirm_tag_rename`, `confirm_tag_remove`, `confirm_author_rename` | runs only after the user's click |
| Outcome | `confirm_outcome` | reads a Confirm request's state and result |

No tool reads or changes the settings or API keys, uploads or removes a PDF, deletes an Author entry, makes the tasks
of all decided issues at once, pauses or resumes, or accepts or rejects a Confirm request. An agent's ingest scan
never sends old uploads to the Recycle Bin.

A screen tool is refused with no tab and fails when the tab gives no answer within 20 s. A screen command that would
discard unsaved input (the card edit form, the ruling box, the author panel, the Settings or Tags forms) is refused.

**Apply at once.** These run the same server code as the Dashboard's own controls: the same checks and rebuilds,
nothing committed. Each one is listed in the activity list. After a success the open tabs show a notice and load what
changed. A view that holds unsaved input is not loaded again: the notice says it is out of date and offers **Reload**.

**Confirm requests.** One waits or runs at a time, and asking needs a target tab. That tab shows a panel with what will
run: for Publish the branch, commit subject and files; for an Ingest run the PDFs and the budget; for a Batch every
task the launcher would run (the Selection and the tasks already queued) and the OCR page cap; for a tag or
author change the cards it changes; for a Ruling the issue and the agent's draft, which the user may edit; for Mark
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

- What Publish's `git pull --rebase` takes in from `origin/main` is not shown in the Confirm panel.
- The check that nothing changed since a Confirm request was asked holds off the Dashboard's own writes only. It cannot
  exclude that another program (an editor, git, a shell, a sync client, an Ingest run's or a Batch's agents) changes a
  file in the milliseconds between the check and the action. An Ingest run or a Batch also reads its files later, as it
  runs.

### Routes

Every route is behind the Host / Origin guard (see Task stack). For a request with the agent header the server denies
by default. Open to it are the GET routes that change nothing (health, papers, their files and figures, PDFs, search, authors,
tags, viewers, issues, tasks, Publish status, ingest scan and status), the writes behind the apply-at-once tools, and
the agent routes below. The rest answers 403 with the reason (a protected action names the Confirm request it needs; a
rename through `PUT /api/tags/{name}`, or a rename or merge through `PUT /api/authors/{name}`, is refused too). While
paused an agent gets 423, and the tab-only routes still answer it 403. Errors are `{"error": "<reason>"}` (a body the
server cannot read may get plain text). `src/link.rs` and `src/confirm.rs` document the bodies.

Agent routes:

- `GET /api/link/status`: `paused`, `agentConnected`, `agentRecentMs`, `tabs`, `freeChannels`, `target`, `activity`,
  `changes`, `changesDroppedAt` and `confirm` (the request that waits or runs, or null). The tab reads it too.
- `POST /api/link/command` with `{"command": "view" | "filter" | "search" | "open_paper" | "open_issue" | "refresh",
  "args": {...}}`: `{tab, result}`; 409 refused, 423 paused (for any caller), 502 the tab failed or closed, 504 no
  answer in time.
- `GET /api/link/screen`: `{tab, screen}`, with the same errors.
- `POST /api/link/confirm` with `{"action": "publish" | "ingest" | "batch" | "ruling" | "done" | "tag_rename" |
  "tag_remove" | "author_rename", ...}`: the request, `pending`, with its `preview`.
- `GET /api/link/confirm/{id}`: the request now; `state` is `pending`, `running`, `done` (with `result`), `failed`,
  `rejected`, `expired`, `stale` or `cancelled` (with `reason`).

Tab-only routes:

- `GET /api/link/events?focusedAt=<ms>`: the tab's channel (Server-Sent Events `hello`, `state`, `command`, `confirm`
  and `release`).
- `POST /api/link/tabs/{id}/focus`, and `POST /api/link/tabs/{id}/result` (the tab's answer to a command).
- `POST /api/link/pause` and `POST /api/link/resume`.
- `POST /api/link/confirm/{id}/accept` (`{tab, text?}`) and `POST /api/link/confirm/{id}/reject`.

## Mobile Dashboard

The Mobile Dashboard is a read-only, offline web app (PWA) for reading the base on an Android
phone: the Library, Paper (Card, Text, Bibliography with "Cites in base" / "Cited by in base",
Main/Supplement), Issues, Tags and Authors views of the Dashboard over a **Snapshot**, a copy of
the tracked files of `main` kept on the phone. It downloads that copy from the GitHub API with a
fine-grained read-only token stored on the phone. It shows no PDFs (they live only in the PDF
store) and has no write or launch actions: no card Edit, Open with, rulings, Add papers, no tag
add, describe, rename or remove, no author Edit panel, rename, merge, Fetch or Accept (the
service worker answers every such request 403). As on the desktop, a tag or an author (in a
paper, a Library card, Tags or Authors) opens the Library filtered by it, and a paper link
(Cites in base, Cited by in base, an author's papers) opens that paper. Below the `md` width the
Library, Tags and Authors show one card per row instead of a table; Authors keeps the full
name, affiliation and ORCID.

The Snapshot holds only what these views read (`isSnapshotPath` in `web/src/mobile/snapshot/snapshot.ts`):
`papers/<folder>/card.md`, `*.lite.md` and `*.si.lite.md`, `papers/<folder>/assets/*` but
`ocr*.json` (figures, `references.md` and `references.bib`), `issues/*.md`, `notes/*.md`, and at
the root `AGENTS.md`, `tags.toml`, `authors.toml` and `library.bib` (the full names of the
authors). Never `not_to_use/`, `records.*`, `INDEX.md` or a PDF. The answers come from
the wasm read core (`crates/wasm`, see [Wasm read core](#wasm-read-core)) for the papers, paper, page,
text, search, tags, authors and issues routes (the figures of a paper are served by `api.ts` from the Snapshot);
the core is held to the server by the golden JSON
of `src/golden.rs` (`GOLDEN_UPDATE=1 cargo test golden` regenerates it; `web/test/core.test.ts` and
`web/test/api.test.ts` replay it). The search index is part of the wasm `Core` of a Snapshot: built at the
first search, kept for the next queries, and rebuilt with the `Core` when a Sync switches the Snapshot. The app code
is built and served by the Raspberry Pi on the tailnet, at
`https://<pi>.<tailnet>.ts.net/` (HTTPS from `tailscale serve`, tailnet only). The
desktop Dashboard does not change and stays on 127.0.0.1. ADR 0003
(`.work/adr/0003-mobile-dashboard-reads-github.md`) explains why.

The app is the second build of `web/`: `npm run build:mobile` writes `web/dist-mobile/` (entry
`web/mobile.html`, build config `web/vite.mobile.config.ts`, code in `web/src/mobile/`: TypeScript in
the folders `api/`, `snapshot/`, `sync/`, `token/` and `worker/` (the service worker `sw.ts`, the shell
list, the page-side start-up, the wasm loader `wasm.ts`); there is no JavaScript core any more). `build:mobile` first runs `npm run build:wasm`, which builds the wasm read
core (see [Wasm read core](#wasm-read-core)); the app then ships it as `dist-mobile/core.wasm`. The Pi
scripts are in `mobile/pi/`.

### One-time Pi setup

1. **Tailscale SSH on the Pi**, once, from a console on the Pi (or any session you already have
   there): `sudo tailscale set --ssh`. Check from the desktop with `ssh <user>@raspberrypi true`,
   where `<user>` is your account on the Pi.
2. **Run the setup**, from the repository root on the desktop:

   ```bash
   ssh <user>@raspberrypi 'rm -rf literarthur-mobile-setup'
   scp -r dashboard/mobile/pi <user>@raspberrypi:literarthur-mobile-setup
   ssh -t <user>@raspberrypi bash literarthur-mobile-setup/pi-setup.sh
   ```

   Always remove the old copy first. If the folder already exists, `scp -r` copies into it as
   `literarthur-mobile-setup/pi/`, and the re-run would install the old scripts and units.

   `pi-setup.sh` runs as your user and uses sudo where it must. It is idempotent: re-run it after a
   failed step, or to install changed scripts or units. It checks for Debian / Raspberry Pi OS on
   arm64 or armv7l with systemd and tailscale, and stops with a message on anything else. It
   installs git, curl, xz, flock and the SSH client, and build-essential, pkg-config and libssl-dev
   (to compile wasm-bindgen-cli), with apt if any is missing, and Node.js 22 LTS from nodejs.org into
   `/usr/local` (checksum verified) if `node` is missing or older than 22. Then it creates the
   deploy key `~/.ssh/literarthur_deploy` and pins GitHub's published ed25519 host key in
   `~/.ssh/literarthur_known_hosts` (SSH to GitHub uses only these two, with strict host key
   checking). It then clones the repository over SSH into
   `~/literarthur-mobile/repo` (branch `main`). It installs the Rust toolchain of the wasm read
   core: rustup (stable, minimal profile, in `~/.cargo` and `~/.rustup`; the `https://sh.rustup.rs`
   installer has no published checksum, so it relies on HTTPS), the `wasm32-unknown-unknown`
   target, and `wasm-bindgen-cli` at exactly the version `crates/wasm/Cargo.toml` pins (compiled by
   `cargo install --locked`: several minutes on a Pi, once). Then it installs `literarthur-mobile.service` and
   `literarthur-mobile.timer` for your user. Last, it runs a first build through the service
   (`sudo systemctl start literarthur-mobile.service`, which waits for it to end), enables the timer
   only once that build succeeded, and serves `~/literarthur-mobile/current` with
   `sudo tailscale serve --bg ~/literarthur-mobile/current`.
3. **Add the deploy key** when the script asks. It prints the public key and waits. On the
   desktop, save that line as `literarthur_deploy.pub` and run:

   ```bash
   gh repo deploy-key add literarthur_deploy.pub --repo rtonneau/LiterArthur --title "literarthur-mobile@raspberrypi"
   ```

   Without `--allow-write` the key is read-only. You can also add it in GitHub: Settings > Deploy
   keys > Add deploy key, with "Allow write access" unticked. Then press Enter in the setup.

On the Pi, `~/literarthur-mobile/` holds `repo/` (the clone), `releases/<sha>/` (one built app per
commit), `current -> releases/<sha>` (the served folder), `previous`, `last-built`, and `bin/`
(copies of `rebuild.sh` and `rollback.sh`). A change to those scripts on `main` reaches the Pi only
when you re-run `pi-setup.sh`. Re-run it too when `crates/wasm/Cargo.toml` changes its wasm-bindgen
pin: until then each rebuild fails with build:wasm's message (the CLI version and the
`cargo install` command to run) and the served app stays as it was.

### Rebuilds

The timer runs `rebuild.sh` 2 minutes after boot and then every 15 minutes. `rebuild.sh` fetches
`main` and fast-forwards the clone. It builds (`npm ci && npm run build:mobile`, which runs
`build:wasm` first) only when something under `dashboard/web/` or `crates/`, or `Cargo.toml` or
`Cargo.lock`, changed since the last built commit (`rebuild.sh --force` builds anyway). It puts
`~/.cargo/bin` (`$CARGO_HOME/bin`) first on `PATH`, since the service's `PATH` has only the system
folders. Cargo keeps its build cache in `repo/target/`, so only the first wasm build is slow. The build goes into a new `releases/<sha>`, and `current` moves to it in one atomic
rename only after the build succeeded. A failed build leaves `current` as it was and exits
non-zero (the service shows as failed). The previous release is kept, and older ones are pruned
(3 are kept). A lock stops two runs from overlapping.

```bash
systemctl list-timers literarthur-mobile.timer
journalctl -u literarthur-mobile -n 50          # the rebuild log
sudo systemctl start literarthur-mobile.service # rebuild now
~/literarthur-mobile/bin/rebuild.sh --force     # build even without a change
```

`bash dashboard/mobile/pi/test-rebuild.sh` tests the swap logic on the desktop with a stub build
and a temporary clone; its header lists what it does not cover.

### GitHub token

The phone reads `main` with a fine-grained personal access token. On GitHub, go to Settings >
Developer settings > Fine-grained tokens > Generate new token, and set:

- **Expiration**: a date, for example 90 days. When it expires, Sync fails with a token error:
  make a new token, Sign out and sign in with it.
- **Repository access**: Only select repositories > `rtonneau/LiterArthur`.
- **Permissions**: Repository permissions > **Contents: Read-only**, nothing else.

The token stays in the phone's browser storage. The app sends it only to `api.github.com` (its
CSP allows no other origin).

### Install on Android

1. Put the phone on the tailnet (Tailscale app connected).
2. In Chrome, open `https://<pi>.<tailnet>.ts.net/`.
3. Paste the token and tap **Sign in and sync**. The first Sync downloads the Snapshot.
4. Chrome menu (⋮) > **Add to Home screen** > **Install** (or **Install app**).

After that, the app opens from the home screen and works in airplane mode. The phone needs the
tailnet only to install the app or receive a new version: a rebuilt app is fetched when the app is
opened on the tailnet, and takes effect at the next launch.

### Sync

Sync runs at launch when the phone is online, and when you tap **Sync**. It downloads only the
files whose content changed since the synced commit. The new Snapshot replaces the old one only
once every file has arrived, so an interrupted or failed Sync (network, rate limit, refused
token) leaves the previous copy in place and readable. The header shows `Synced at <sha> (date)`.
**Sign out** (menu ⋮) deletes the token and the Snapshot from the phone.

### Rollback

- A bad app build: `~/literarthur-mobile/bin/rollback.sh` points `current` back at the previous
  release (run it again to undo; `rollback.sh --list` shows the releases, and
  `rollback.sh <name>` picks one). The rollback lasts until the next commit that changes
  `dashboard/web/` or `crates/`.
- For good: `git revert` the app change on `main` and push. The Pi rebuilds within 15 minutes.

### Kill switch

To stop serving the app and cut its access:

1. On the Pi: `sudo tailscale serve reset` (stops serving) and
   `sudo systemctl disable --now literarthur-mobile.timer` (stops rebuilds).
2. Revoke the token: GitHub > Settings > Developer settings > Fine-grained tokens > the token >
   Delete. Every phone signed in with it then fails to Sync. Already-downloaded Snapshots stay
   readable until you Sign out.
3. Remove the deploy key: `gh repo deploy-key list --repo rtonneau/LiterArthur`, then
   `gh repo deploy-key delete <id> --repo rtonneau/LiterArthur` (or Settings > Deploy keys >
   Delete in GitHub). Also delete `~/.ssh/literarthur_*` (the key and the pinned host key) on the Pi.

### Develop the Mobile Dashboard

```bash
cd web && npm run build:mobile && npm run preview:mobile   # http://localhost:4174
```

It needs Node 22 or later (`engines` in `web/package.json`) and the Rust toolchain of the wasm read
core: `rustup target add wasm32-unknown-unknown` and `cargo install wasm-bindgen-cli --version 0.2.130
--locked` (the version `crates/wasm/Cargo.toml` pins). Sign-in and Sync work against GitHub from
`localhost` too. `npm test` runs the web tests, including the mobile read core (JS and wasm), Sync
and service worker. The wasm glue is generated and git-ignored, so run `npm run build:wasm` once after
a clone and after a change under `crates/`, before `npm run typecheck`, `npm run lint` or `npm test`
(they read `web/src/generated/wasm/`).

## Develop the front end

`cd web && npm run dev` serves Vite with `/api` proxied to port 7878.

### JavaScript that stays

The front end is TypeScript (`allowJs` is off in `web/tsconfig.json`). The tracked `.js`, `.mjs` and
`.cjs` files are the two below, and no `.py` file is left:

- `web/public/pdfjs/**`: the vendored pdf.js build, served as is.
- `web/public-mobile/theme-init.js`: copied unbundled to the Mobile Dashboard root and loaded by a plain
  `<script>` in `mobile.html` before the bundle, so the cached theme is applied before first paint (no
  light flash). Bundled TypeScript loads too late for that, and the page's Content-Security-Policy
  forbids inline scripts, so it stays a separate, untransformed file.

## Test

```bash
cargo test --workspace
```

This runs the server's tests, the Core crate's (`crates/core`) and the wasm crate's (`crates/wasm`,
natively: its `Base`, the logic behind the JS bindings).

## Core crate

The read side of the base lives in `crates/core` (`literarthur-core`), a library with no file-system,
network or async code of its own, so it also builds for WebAssembly
(`cargo check -p literarthur-core --target wasm32-unknown-unknown`). Its modules: `frontmatter`, `strip`,
`papers` (Library, paper view, pages and texts), `citations`, `issues` (list, issue, cited passage, task
name), `tags` and `authors` (read and parse), `records` (the `records.yaml` reader, validator, canonical writer
and migrations) and `records_db` (the rows and SQL text of the records database), and `search` (the index,
without a watcher). Each takes a
`FileSource` (`crates/core/src/source.rs`): read a file, list a folder, is it a file or a folder, by a
`/`-separated path relative to the repository root. The server's implementation is `DiskSource`
(`crates/cli/src/source.rs`, shared with the `literarthur` command; `src/source.rs` re-exports it); the core's own `MemSource`, a map of paths to bytes, serves its unit tests, and a server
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
(`#[cfg_attr(feature = "ts", derive(tsify::Tsify))]`; the feature pulls `tsify` and `wasm-bindgen`, and
builds for `wasm32-unknown-unknown` too, so `crates/wasm` can reuse it); the server derives it in the test
build only (`cfg_attr(test, ...)`), so the shipped binary carries none of it. `dto::typegen::declarations`
(`src/dto.rs`) is the one list of exported types; the test `generated_api_types_are_current` fails when the
committed file differs from a fresh generation. Regenerate after changing a DTO:

```bash
GENERATE_API_TYPES=1 cargo test -p literarthur-dashboard generated_api_types
```

and commit the file (LF line ends; no hand edits). A handler that answers with a typed struct goes through
`dto::sorted`, which writes it through `serde_json::Value` like the old `json!` answers, so the wire bytes
and key order stay as they were. The views import these types (`import type { Paper } from
'../generated/api.js'`); a view that needs fewer fields derives its type with `Pick` / `Partial` from the
generated one (`screen/screen.ts`, `link/link.ts`, `confirm/confirm.ts`), never a copy of the shape. The
`preview` and `result` of a Confirm request are generated too: `confirm.rs` builds each preview from one struct
per action (`dto::PublishPreview`, `IngestPreview`, `BatchPreview`, `RulingPreview`, `DonePreview`,
`TagRenamePreview`, `TagRemovePreview`, `AuthorRenamePreview`) through `dto::to_value`, which gives the same
sorted `Value` the old `json!` did (`dto::preview_bytes` tests it), and `Confirm['result']` is the union of the
written / started answers. `ConfirmDialog.svelte` and `confirm/confirm.ts` only narrow those unions by action.
Not generated, because the Rust side only passes them through as JSON: the Ingest scan and status (`literarthur ingest
scan --json` and the status file), the authors Fetch proposals, the API keys, and Crossref and OpenAlex answers (their
types stay local in `Ingest.svelte`, `Authors.svelte` and `Settings.svelte`).

## Wasm read core

`crates/wasm` (`literarthur-wasm`) is the Core crate compiled to WebAssembly for the Mobile Dashboard
(ADR 0010, `.work/adr/0010-mobile-core-is-rust-wasm.md`). It exports one class, `Core`: an in-memory base
(`MemSource`) filled from a Snapshot's file map (`insertText(path, text)`, `insertBytes(path, bytes)`;
`web/src/mobile/worker/wasm.ts` `coreFromFiles(files)` does it for a whole map), with one method per read
route, each answering the server's body as the core's generated type: `papers()`, `paper(folder)`
(`Detail`, or `{error}` for the server's 422), `page(folder, si, page)`, `text(folder, si)`,
`search(q, limit?)` (default 50, capped at 500; the index is built at the first search), `tags()`,
`authors()`, `issues()` and `issue(id)`. A method returns `undefined` where the server answers 404. Paths
match exactly, case included, as the Snapshot's file map does (the desktop disk on Windows does not care
about case). The values cross to JS through serde_json and `JSON.parse` (tsify's `json` feature), so they
are the JSON the server sends.

Build it with `npm run build:wasm` (in `web/`; `scripts/build-wasm.ts`, run by `jiti`):

1. it checks the toolchain and stops with the command to run when the `wasm32-unknown-unknown` target is
   missing, or when `wasm-bindgen --version` is not exactly the version `crates/wasm/Cargo.toml` pins for
   the crate (`wasm-bindgen = "=0.2.130"`; the CLI and the crate must match);
2. `cargo build --locked -p literarthur-wasm --target wasm32-unknown-unknown --profile wasm-release`
   (`opt-level = "s"`, LTO, one codegen unit: the root `Cargo.toml`);
3. `wasm-bindgen --target web --omit-default-module-path` into `web/src/generated/wasm/` (git-ignored):
   `literarthur_wasm.js` (the glue), `literarthur_wasm.d.ts` (`Core` and every core DTO), and
   `literarthur_wasm_bg.wasm`; it prints the module's raw and gzip sizes (about 654 KiB raw, 179 KiB gzip).

The mobile build copies the module to `dist-mobile/core.wasm` (it fails when the module was not built)
and prints its size; being in `dist-mobile/`, it is a shell file, precached at install with the rest. The
service worker bundles the glue into its classic script (no `import.meta.url` in it: the module is always
given explicitly) and loads the module by the explicit URL `/core.wasm`, from its own versioned shell cache
only: there is no network fallback, so the module is always the one built with the worker's glue (a file
fetched after a deploy could be a newer one). A cache miss is an error, not a fetch.

Routing (`web/src/mobile/api/api.ts`): `createService(snapshot, loadCore)` keeps one wasm `Core` per loaded
Snapshot, built from the file map (`coreFromFiles`: text files as UTF-8, a binary file such as a figure as an
empty file, since the core only reads text and the figures are served from the file map) by the first
request that needs it, and freed when a Sync (`snapshot-changed`) replaces the Snapshot. `/api/papers`, `/api/papers/<folder>`
(`{error}` as a 422 for an unreadable card), `.../page`, `.../text`, `/api/issues`, `/api/issues/<id>`,
`/api/tags` and `/api/authors` (`usesCore`) are answered from it; `search` is still answered by the JS
core, one domain moving over per ticket. `api.ts` itself refuses the editors (403), reads the query
(`page` and `si`: a bad one is a 400 whether or not the wasm loads) and gives the 404 messages; the
core gives the bodies. When the wasm cannot be loaded (not in the shell cache, or the module refuses to instantiate) those routes
answer `503 {error: "The read core (wasm) cannot be loaded: <cause>"}`, a call that throws answers
`500 {error: "The read core (wasm) failed: <cause>"}`; no other route is affected, and the next request
retries the load. The page may also post `{type: 'wasm-check'}` with a `MessagePort`: the worker answers
`{ok, url, bytes, papers}` (the Library of an empty base) or `{ok: false, url, error}`. To check a device,
run in the app's DevTools console:

```js
const r = await navigator.serviceWorker.ready, c = new MessageChannel();
c.port1.onmessage = (e) => console.log(e.data);
r.active.postMessage({ type: 'wasm-check' }, [c.port2]);
```

`web/test/core.test.ts` replays every golden case of `src/golden.rs` against the wasm `Core` built
from the golden corpus (each must give the server's body); `web/test/api.test.ts` replays them through the service with the real wasm; `web/test/sw.test.ts`
checks the worker's wasm check against the shell cache.
