# Merlit glossary

Merlit turns literature into knowledge: scientific papers converted from PDF to Markdown, one card per paper, read by agents to answer questions and extract simulation inputs. The software is the public Software repo; the papers, cards and everything else live in a Data root outside git.

<!-- Format adapted from mattpocock-skills' domain-modeling (GLOSSARY-FORMAT.md): https://github.com/mattpocock/skills.git -->

<!--
How to add a term (the moment it is resolved, not in a batch at the end):

**Term**:
One or two sentences: what it IS, not what it does.
_Avoid_: the other words people use for it

- Be opinionated: one word per concept; list the others under _Avoid_.
- Only terms specific to this project. General programming concepts and
  implementation details don't belong here: this is a glossary, not a spec.
- Group terms under "### <area>" subheadings once natural clusters emerge.
-->

## Language

**Data root**:
The one OneDrive folder (`Merlit-data`) that holds the whole base outside git: every paper folder with its card, text, assets, `ocr.json` and PDFs, plus issues, tasks, notes, synthesis, the tag list, authors, the generated files, the machine settings and the content agents' instructions. Each machine finds it through `data_root` in its User config.
_Avoid_: data repo, vault, PDF store (retired: merged into the Data root)

**Software repo**:
The public git repository `rtonneau/Merlit` (MIT) of the code only (crates, Dashboard, tests with the Fixture papers, tools, the templates of the content agents' instructions); it holds no paper data.
_Avoid_: the repo (ambiguous since the split), code base

**User config**:
The per-user file `%APPDATA%\merlit\config.toml` naming the machine's Data root; overridden by `--data` or `MERLIT_DATA`.
_Avoid_: settings (the Machine settings live in the Data root)

**Staging copy**:
A Batch's local working copy of the Data root, in the state folder outside OneDrive, where its Tasks write: every file of the Data root except the PDFs and the `ocr.json` files, which the tools read from the source Data root (`MERLIT_SOURCE_DATA`) and never write. Each Task's agent and `done` commands run in it, with `MERLIT_DATA` set to it; each Task's changes are kept as a Change set, and the copy is removed when the Batch ends.
_Avoid_: batch branch, sandbox, worktree

**Change set**:
The files one Task changed in the Staging copy (added, changed or removed), kept in the state folder as a JSON manifest with each path's before-hash and the before and after files, until the user accepts or rejects it, when it is deleted. Accepting copies them into the Data root (refused, naming the files, when one changed there since; INDEX.md, library.bib and the records database are regenerated instead), rejecting drops them (also the Change set of a Task settled elsewhere, which can no longer be accepted). A queued Task whose Change set still waits is not run again by a later Batch. A Change set touching a path outside the Task's `allowed` globs marks the Task `failed`.
_Avoid_: patch, diff, commit

**Correction**:
A confirmed OCR conversion error recorded in a paper's `corrections.yaml` as wrong text, right text and PDF page, re-applied to the `.lite.md` on every rebuild.
_Avoid_: fix, patch, erratum

**Known issue**:
An error in the paper itself (as the authors printed it), flagged in the card's `Known issues` section and never changed in the text.
_Avoid_: correction, erratum

**Fixture paper**:
A small synthetic paper with planted defects that the consistency check and rebuild scripts are tested against.
_Avoid_: sample paper, test paper

**Task**:
One small, self-contained piece of content work on one paper, stored as a Markdown file in `tasks/`, run by a fresh subagent and producing one commit.
_Avoid_: job, ticket (a ticket belongs to a gps plan)

**Batch**:
One launcher run (`merlit tasks run`, or Start in the Dashboard): the queued Tasks run one after the other in a Staging copy, each ends in a Change set, and a morning report is written from them; the user accepts or rejects each Change set. No branch, no commit.
_Avoid_: run, queue, batch branch

**Issue**:
A Markdown file in `issues/` describing a problem or decision about the base; only an issue the user marked `decided` can generate a task.
_Avoid_: ticket, bug

**Page index**:
A page's 1-based position in the PDF file, as opposed to the page number printed in the journal.
_Avoid_: page number

**Supplement**:
A paper's supplementary-information PDF, converted into the paper's own folder as `<stem>.si.lite.md`, with page markers that give the supplement PDF's own page index.
_Avoid_: SI file, appendix (an appendix is part of the main PDF)

**Digitised record**:
A record whose value was read off a figure curve, with digiplot (a Digitisation, imported by `merlit figures import`) or, for older records, with WebPlotDigitizer (`merlit digitise`). Its `figure` field names the figure and the tracked Export (a WPD-format JSON or CSV) under `papers/<folder>/digitised/`.
_Avoid_: estimated value, curve record

**Dashboard**:
The local web app (Rust backend, Svelte frontend, bound to 127.0.0.1) for viewing and maintaining the base, used by the user and, over the Dashboard link, by an agent; it writes only a Ruling on an Issue and its `done` status, the Tasks it makes from decided Issues (through `merlit tasks generate`), the task Selection, on Start the `queued` status of the selected tasks, the Change sets a Batch left (accepted or rejected in the Batch review), uploaded PDFs (and the Upload record; a Loose PDF it removes goes to the OS Recycle Bin), Ingest runs, card metadata, the Tag list with the `tags:` line of the cards a tag rename or removal touches, Author details in `authors.toml` with the `authors:` line of the cards an author rename touches, the Machine settings and API keys (in the OS keyring); base edits rebuild INDEX.md, library.bib or records.sql as needed, and nothing is committed (the Data root is outside git).
_Avoid_: UI, front end, viewer

**App window**:
The native window in which `merlit app` shows the Dashboard; one per user session, it runs the Dashboard server itself or connects to the one already running on the same Data root.
_Avoid_: desktop app, client, GUI

**Menu bar**:
The system's own menu of the App window (File, Edit, View, Tools, Help); a browser tab has none.
_Avoid_: toolbar, navigation

**Nav bar**:
The row at the top of the Dashboard, under the Menu bar in the App window, with the Merlit logo (a click shows the full Library) and one tab per view.
_Avoid_: header, toolbar, menu

**Side bar**:
The column at the left of every view, which can be collapsed, with the fixed entries (All papers, Recently added, Not in a collection) and the tree of Collections.
_Avoid_: navigation pane, drawer, panel

**Status bar**:
The thin row at the bottom of the App window with the Data root, the open Issues, the queued Tasks and the Dashboard link; in a browser tab the Nav bar carries these.
_Avoid_: footer, header

**Maintenance command**:
One of the four commands the Dashboard's Maintenance view runs on the base: check the base, rebuild the generated files, update the Vector cache, update the template files. A run belongs to the Dashboard server and ends with it, unlike a Batch or an Ingest run.
_Avoid_: job, task (a Task is something else), batch

**Log**:
The Dashboard's record of what was asked of Merlit and how it went, shown in the Log view and kept per machine in the state folder: one entry per action (by the user, an agent or Merlit itself), per error, and per Detail (a button pressed, a box opened or cancelled).
_Avoid_: activity list (the Dashboard link's list of the agent's actions), history, journal, batch log (the output of a Batch)

**Ruling**:
The user's decision on an Issue: its status set to `decided` and a dated `## Decision` section appended to its body, carried out later by an agent.
_Avoid_: answer, resolution

**Free-text ruling task**:
The Task made from a decided Issue whose Ruling has no `primary:` or `rename:` line. Its agent carries out the `## Decision` text within the paper's card, `corrections.yaml` and `records.yaml`, or files an Issue when the Ruling needs more.
_Avoid_: generic task, ruling job

**Selection**:
The set of tasks the user ticked in the Dashboard, kept in a file of the state folder until Start marks them `queued` in the Data root (no commit) and launches a Batch.
_Avoid_: queue, picked tasks

**Added date**:
The required `added:` field of a card (YYYY-MM-DD): the day the paper entered the base, set at ingest, backfilled from git for older papers, shown in the Library's Added column. Not the publication year.
_Avoid_: date, import date

**Primary tag**:
The first entry of a card's `tags:` list: the paper's main subject, any tag from `tags.toml`. It replaces the former `topic:` field and prefixes synthesis page names.
_Avoid_: topic, category

**Machine settings**:
The file `<Data root>/env/<COMPUTERNAME>/settings.toml` holding one desktop's PdfCraft executable path, default OCR cap and Contact e-mail; read by every tool, edited in the Dashboard's Settings view.
_Avoid_: config, env file, environment variable

**Severity**:
An Issue's optional `severity` field, `error` (the default) or `warning`; only an open `error` turns the Dashboard's Issues button red.
_Avoid_: priority, level

**Ingest run**:
One Dashboard-started ingestion of the PDFs the user ticked: a status file under `.scratch/dashboard/` listing each PDF as queued, processing, done, duplicate or failed, worked through by one headless `/ingest-papers` agent per PDF in the main checkout, left uncommitted.
_Avoid_: import job, conversion batch (a Batch runs tasks)

**Tag list**:
The tracked `tags.toml` at the repository root: every tag a card may use, each with an optional one-line description; edited in the Dashboard's Tags view (add, describe, rename, remove), where a rename or removal rewrites every card that uses the tag.
_Avoid_: tag vocabulary, allowed tags section

**Collection**:
A named group of papers of the base that the user makes in the Side bar, kept in `collections.toml` of the Data root. It refers to papers and never holds them: a paper can be in several, and deleting a Collection deletes no paper. It is hand-picked (the user adds the papers; it can contain other Collections, whose papers it then shows too) or a Smart collection.
_Avoid_: sub-library, playlist, folder, reading list, shelf

**Smart collection**:
A Collection defined by saved Library filters (tag, author, year, text) that a paper must all match, so its papers follow the base. Inside a hand-picked Collection it matches only that Collection's papers; it contains no other Collection.
_Avoid_: saved search, dynamic collection, filter

**Author entry**:
One author as the base knows them: the card's "Surname I." form as identity (one entry per distinct normalised name, no merging of variants), with its Author details (the full name from authors.toml, else from library.bib), stored in the generated `authors` table of records.sqlite and listed in the Dashboard's Authors view.
_Avoid_: contributor, person

**Base citation**:
A reference in one paper's bibliography that resolves to another paper of the base (same DOI, else the same normalised title); shown as an internal link in the Bibliography tab and in the cited paper's "Cited by in base" list.
_Avoid_: internal reference, cross-reference

**Author details**:
The optional facts the base keeps about an Author entry in the tracked `authors.toml` (full name override, ORCID, one affiliation, e-mail), edited in the Dashboard Authors view or proposed by an Author fetch.
_Avoid_: author profile, author metadata

**Author fetch**:
A Dashboard lookup of a paper's DOI on OpenAlex and Crossref that proposes ORCID, affiliation and full name for its Author entries; nothing is written until the user accepts the proposals.
_Avoid_: sync, import

**Mobile Dashboard** (removed, ADR 0018):
The installable, read-only, offline web app (PWA) for reading the base on an Android phone: the Dashboard's Library, Paper and Issues views over a Snapshot, with no PDFs and no writes; its app code is served by the Raspberry Pi on the tailnet.
_Avoid_: PWA, Reader, phone app

**Snapshot** (removed, ADR 0018):
The Mobile Dashboard's on-phone copy of the tracked files of `main` at one commit, downloaded from the GitHub API and updated by Sync with only the files that changed.
_Avoid_: cache, offline copy, mirror

**API key**:
A per-machine secret for an outside service (the OpenAlex API key, the Crossref Metadata Plus API key, the Mistral key), stored in the OS keyring or an environment variable and never in a file of the repository; the Settings view shows only whether it is set.
_Avoid_: token, secret, credential (in prose about this base)

**Crossref pool**:
One of the three tiers of the Crossref REST API (Public, Polite, Metadata Plus), which serve the same metadata at different rate limits; the base uses Metadata Plus when the Crossref API key is set, else Polite when a Contact e-mail is set, else Public.
_Avoid_: tier, plan, access level

**Contact e-mail**:
The address sent to Crossref as the `mailto` query parameter to use the free Polite pool, with no account; `crossref_mailto` in the Machine settings, overridden by the `CROSSREF_MAILTO` environment variable. Not an API key: not secret, shown in the Settings view.
_Avoid_: mailto (the parameter's name), polite e-mail, user e-mail

**Loose PDF**:
A PDF lying directly in `papers/` (a new paper) or in a paper folder (a supplement) that no Ingest run has converted yet; gitignored, so it exists nowhere else until converted.
_Avoid_: pending PDF, upload (an upload is one way a Loose PDF arrives)

**Upload record**:
The Dashboard's gitignored list of the Loose PDFs it uploaded, with the upload date; only these are moved to the Recycle Bin automatically when older than 30 days.
_Avoid_: upload log, upload history

**Dashboard link**:
The connection that lets an agent, through the Dashboard's MCP tools, see and move the user's open Dashboard tab and change the base through it; the user can pause it, and its activity list shows the agent's screen commands and screen reads, writes, Confirm requests and refusals.
_Avoid_: remote control, MCP control, agent mode

**Confirm request**:
An action an agent asks for over the Dashboard link that runs only when the user clicks to confirm it in the tab: starting an Ingest run or a Batch, a Ruling, Mark done, a tag rename or removal, an author rename or merge, and the deletion of a Collection.
_Avoid_: approval, permission prompt

**Core crate**:
The Rust crate holding the base's domain logic (cards, frontmatter, authors, tags, citations, issues, records, search, page markers) with no file-system or network access of its own: it reads through a file source, and the Dashboard server and the `merlit` CLI both call it.
_Avoid_: shared lib, engine, read core (that was the JS port)

**Semantic search**:
Search by meaning: the query is embedded with BAAI/bge-small-en-v1.5 (with its query instruction) and compared by cosine similarity with Card vectors and Passage vectors. Its results are papers ranked by fusion, each listing its best Passages; the top 30 are then reordered by the Reranker unless it is off.
_Avoid_: AI search, vector search, embedding search

**Card vector**:
One of the several embeddings of a paper made from its card: one from the title, one-line summary and tags, and one per Key finding bullet (each text starts with the title; every text fits the model's 512 word-pieces). A paper ranks by its card score: 0.7 times the similarity of its head vector (title, summary, tags) plus 0.3 times that of its best finding vector (the head's alone when it has no findings); Related papers compares the re-normalised mean of each paper's Card vectors.
_Avoid_: paper embedding, abstract vector

**Passage**:
A window of about 200 words (30-word overlap) of a `.lite.md` or `.si.lite.md`. It never crosses a page marker, keeps its paper, source and page index, and has one embedding.
_Avoid_: chunk, snippet (a snippet is display text around a text-search hit)

**Related papers**:
The papers nearest to a given paper, comparing the re-normalised mean of each paper's Card vectors.
_Avoid_: similar papers, neighbours

**Reranker**:
The cross-encoder `cross-encoder/ms-marco-MiniLM-L-6-v2`, which scores a query with the best card text and two best Passages of each of the top 30 papers (pairs cut at 256 word-pieces); the final order is reciprocal rank fusion (k = 60) of the earlier ranking and the cross-encoder's. On by default (`--no-rerank`, MCP `rerank: false`, Dashboard toggle); about 2.5 s per query on CPU. Related papers is not reranked.
_Avoid_: re-ranker, second-stage model

**Hybrid search**:
Paper ranking by reciprocal rank fusion (k = 60) of three lists: BM25 term ranking over cards and text, Card-vector ranking and best-Passage ranking.
_Avoid_: combined search, library search

**Vector cache**:
The gitignored per-machine store of Card and Passage vectors under `.scratch/`, keyed by model revision and text hash, refreshed incrementally before each semantic query.
_Avoid_: embedding index, vector DB

**Figure list**:
A paper's tracked `figures.yaml`: its Digitisable figures, each with its panels and one Digitisation block per time it was digitised, plus the date the paper's figures were screened. It is the home of every figure's metadata (ADR 0015).
_Avoid_: figure index, figure tags file

**Digitisable figure**:
An OCR figure image (`assets/img-N.jpeg`, main text or Supplement) that an agent tagged as a quantitative plot (calibrated axes, data marks), with a plot kind and a record-type hint (`gvalue`, `rate`, `beam`, `amount` or `none`). Tagging only marks it; it extracts nothing.
_Avoid_: candidate figure, plot tag, extractable figure

**Digitisation**:
One extraction of a Digitisable figure's data with digiplot, either **auto** (a headless agent in a Batch drives digiplot-mcp) or **manual** (the user works in the digiplot window). It stores the Export, Overlay and digiplot Figure under `digitised/`, a block in the Figure list, and records when a record type fits; its records are never `verified` until the user marks them.
_Avoid_: extraction run, import (the import is its last step)

**Overlay**:
The PNG digiplot writes next to an Export: the calibration points and picked curves drawn on the figure. A human compares it with the PDF page before marking a Digitisation's records verified.
_Avoid_: preview, verification image

**Working project**:
The gitignored digiplot Project of one paper under `.scratch/digiplot/`, prepared by Merlit (high-resolution crops, pre-filled metadata) and edited by digiplot; only an import copies its results into the paper folder.
_Avoid_: draft project, scratch project

**Listed reference**:
A work the user cites that has no paper in the base: bibliographic details only, kept in `references.bib` of the Data root. When a paper with the same DOI enters the base, the paper is cited in its place.
_Avoid_: reference (ambiguous with a paper's own bibliography), card without PDF, external paper

**Document citation**:
A citation Merlit placed in a Word document: one or more works, each with its optional page, prefix, suffix and hidden author, and a copy of their bibliographic details, so the document stays complete without Merlit.
_Avoid_: Base citation (a link between two papers of the base), in-text reference, field

**Document bibliography**:
The list of the works cited in a Word document, made by Merlit in the document's Citation style.
_Avoid_: reference list, library.bib

**Citation style**:
The CSL file that sets how the Document citations and the Document bibliography of one Word document look; bundled with Merlit or added by the user to the Data root.
_Avoid_: format, template, output style

**Word pane**:
Merlit's side pane in Word, where the user inserts and edits Document citations.
_Avoid_: Word plugin (in the docs' titles only), add-in, macro

**Word service**:
The light background process, started at sign-in once the user turns the Word pane on, that serves the Word pane without the Dashboard.
_Avoid_: daemon, helper, Dashboard server
