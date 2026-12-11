# Tasks

One Markdown file per task: `tasks/<name>.md`. A task is a unit of work for an
agent, run by a launcher built on this format. `README.md` is not a task.
`literarthur check` validates every other `tasks/*.md`; a missing
`tasks/` folder is valid.

## Format

A flat frontmatter block, then the body. The body is the agent's prompt.

```
---
status: queued
paper: 2024_Chappuis_flash_oxygen
allowed: [papers/2024_Chappuis_flash_oxygen/card.md, notes/*.md]
done: [literarthur check]
ocr_pages: 0
web: [doi.org, crossref.org]
---
The prompt, in Markdown.
```

| Field | Required | Value |
|---|---|---|
| `status` | yes | `queued`, `running`, `done`, `failed`, `accepted` or `rejected` |
| `paper` | yes | the paper the task concerns (folder name or key), non-empty |
| `allowed` | yes | non-empty list of path globs the agent may write |
| `done` | yes | non-empty list of shell commands that must succeed for the task to count as done |
| `ocr_pages` | yes | integer >= 0: the most OCR pages (Mistral credits) the task may spend |
| `web` | no | list of domains the agent may reach; absent means no web access. `api.crossref.org` or `crossref.org` grants the shared Crossref client (`literarthur crossref work\|search\|bibtex`) instead of WebFetch |

Lists use the inline form `[a, b]` (the flat frontmatter parser reads nothing
else). Items are split on commas, so an item cannot contain one: put a command
with a comma in a script and list the script. The body must not be empty.

Status flow: `queued` -> `running` -> `done` or `failed`; the user then marks a
finished task `accepted` or `rejected`.


The task files live in the Data root (`tasks/`). Nothing is committed anywhere: a task's work reaches the
Data root only when the user accepts its Change set (see Accepting and rejecting a batch).

## Launcher

The launcher is `literarthur tasks`. `literarthur tasks list` prints every task: name, status, OCR pages, paper.

`literarthur tasks run [--ocr-cap N] [--date YYYY-MM-DD] [--timeout S] [--max-budget-usd USD]` runs a **Batch**
(Ctrl-C kills the running agent's process tree and stops the batch, exit code 130). The Dashboard's Tasks view
does the same on **Start**, after marking the tasks of its Selection `queued`.

- **The tasks.** It runs the `queued` tasks of the Data root in file-name order. With none queued it does
  nothing. A queued task that `literarthur check` would reject is skipped (`skipped: invalid task file`) and
  stays `queued`. So is one whose status the launcher could not set (lines ended by a lone CR, or more than
  one `status:` line); the skip note names the reason. So is a task whose Change set from an earlier batch
  still waits to be accepted or rejected: it would be run, and paid for, twice.
- **The lock.** The batch takes the Data root lock (`.lock`, kind `batch`) for its whole run and releases
  it when it ends, also on an error or Ctrl-C. A lock held by an Ingest run or by another machine's batch
  makes `run` refuse and name the holder. A lock left by a dead process on this machine is reclaimed
  with a warning; one from another machine is removed only by `literarthur tasks unlock --force`, which the user decides.
- **The Staging copy.** The Data root is never written while the batch runs. The batch copies it into a
  Staging copy in the state folder (outside OneDrive): every file but the PDFs
  (`papers/*/not_to_use/*.pdf`), the OCR responses (`papers/*/assets/ocr*.json`) and the `.lock` file. An untouched mirror of the
  copy is kept next to it. A batch whose copy, mirror or unsettled Change sets still exist for the same
  `--date` is refused (use another `--date`, or accept or reject what is left). The copy is removed when the batch ends.
- **One agent per task.** Each task is a separate `claude -p` process whose working directory is the Staging
  copy and whose prompt, sent on stdin, is the task body. `$LITERARTHUR_DATA` is the copy and
  `$LITERARTHUR_SOURCE_DATA` is the Data root it was made from, where `page`, `build lite`, `figures prepare`,
  `ocr` and the correction check of `check` read a PDF or an `ocr.json` the copy lacks (never writing there).
  The status flips to `running` before the call, in the copy's task file. Afterwards INDEX.md and library.bib are
  regenerated (and, once the base has a `records.yaml`, `records.sql` and `records.sqlite`, as `literarthur build db`
  writes them), the guardrail judges the work, and the files the task changed become its **Change set**.
- **`--ocr-cap N`** (default 0, so OCR tasks never run by accident) is the most Mistral OCR pages
  the batch may spend. A task whose `ocr_pages` would take the running total past N is
  skipped and stays `queued`; later, smaller tasks may still fit. The total counts every task
  that ran, failed or not.
- **A failed agent.** An agent that exits non-zero, times out (`--timeout`, default 3600 s per task) or cannot be
  started has its edits discarded; the task is marked `failed`. A failure (or a panic) of the launcher's own steps after
  the agent (regeneration, `literarthur check`, reading records) fails the task the same way.
  `--max-budget-usd` must be a finite number above 0, and `--timeout` small enough to be a deadline (exit 2 otherwise).
- **The log.** The launcher logs its progress to stdout, flushed line by line (safe to redirect to a file): first
  the batch banner (queued count, OCR cap, Staging copy, log folder); `[i/N] HH:MM:SS start <task>` with the task's
  log path; `[i/N] <status> <task> (elapsed) <note>` when it ends; and a closing summary with the total time and a
  count per status. The agents' raw output is in `<state folder>/staging/<date>-logs/<task>.log`.
- **The report.** It ends with `<state folder>/batches/<date>/report.md`: one row per task that was queued, with paper,
  status, OCR pages, files in its Change set and a note (skip reason or error). The state folder is not in the
  Data root, so `literarthur check` never sees it. `literarthur settings` prints the state folder.

### The `claude -p` command line

Built by `agent_command()` of the software, run with the Staging copy as working directory, task body on stdin,
stdout and stderr written straight to the log file:

```
claude -p --restricted --permission-mode dontAsk
  --tools "Read,Glob,Grep,Edit,Write,Bash[,WebFetch]"
  --allowedTools "Read,Glob,Grep,
                  Bash(literarthur check), Bash(literarthur check *),
                  Bash(literarthur build index), Bash(literarthur build bib),
                  Bash(literarthur page *),
                  Bash(literarthur ocr *)                   only when ocr_pages > 0,
                  Bash(literarthur crossref work *), ... search *), ... bibtex *)
                                                            only when `web` names a Crossref domain,
                  Bash(literarthur figures list|tag <folder> ...)   only when `allowed` has that paper's figures.yaml,
                  Bash(literarthur figures list|prepare|import <folder> ...), Bash(literarthur issue file *),
                  mcp__digiplot__*                          only for a digitising task (see Digitising figures),
                  Edit(<glob>)                              one per `allowed` glob, plus issues/*.md
                  WebFetch(domain:<d>)                      one per other `web` domain"
  --disallowedTools "Bash(git *)" --max-budget-usd <D>
  --strict-mcp-config [--mcp-config <logs>/<task>.mcp.json]   the config only for a digitising task
  --no-session-persistence
  --append-system-prompt "<unattended task in the Staging copy; follow AGENTS.md; write only the allowed
                          globs; no git; the allowed shell commands, listed; a denial refuses that
                          one command only; always run literarthur check; file an issue by hand
                          instead of guessing>"
```

- `--restricted` ignores the user, project and local settings files, so no allow rule from
  them widens what the agent may do, and it confines the file tools (Read, Glob, Grep, Edit,
  Write) to the Staging copy. It removes Bash and WebFetch unless `--tools` names them, which it
  does as above.
- `dontAsk` denies every tool call that no allow rule covers, so an unattended agent never
  waits for a prompt.
- `--tools` removes everything else (no Agent, no WebSearch, no other tools); `WebFetch` is
  present only when the task's `web` key lists a domain other than Crossref's, and then only for
  those domains. Crossref (`api.crossref.org`, `crossref.org`) is reached through the shared client
  `literarthur crossref` (this machine's Contact e-mail or Metadata Plus key, backoff, cache), so
  such an entry adds its three Bash rules instead. With no `web` key there is no web.
- Edits are limited to the task's `allowed` globs and to `issues/*.md` (where the agent files
  an issue instead of settling a doubt itself; format: `issues/README.md`).
- Bash is limited to the explicit rules above, never a wildcard such as `literarthur *`:
  `literarthur tasks` (would start a batch) and `literarthur build lite` are out, and `literarthur build index|bib`
  take no argument. Rules are added per task, never as a wildcard: the OCR rule for a task that
  declares `ocr_pages` above 0, `Bash(literarthur build lite <folder>)` (that paper only: no `--all`,
  `--force` or `--data`) for a task whose `allowed` globs include `papers/<folder>/<folder>.lite.md` (the
  generated task that re-applies a paper's corrections), `Bash(literarthur records validate papers/<folder>/records.yaml)`
  for a task that may write that file, and the `figures` rules above. Git is denied: the launcher records the work.
- `--max-budget-usd` (`run --max-budget-usd D`, default 2) caps the API spend of each task. An agent
  that hits it exits 1 (`Error: Exceeded USD budget`) and the task is `failed`. Size tasks for it: setup plus
  reading one paper costs about US$0.6 and each later turn about US$0.3, so a task that reads more than two or
  three `.lite.md` files in full should be split.
- `Edit(<glob>)` rules cover every file-writing tool; claude ignores `Write(<glob>)` rules, so none are emitted.
- The appended system prompt lists the allowed shell commands. Without that list, agents that met
  one denial (a `python -c` call, say) concluded that the shell was off and skipped `literarthur check`.
- Agents cannot call `file_issue`, and only a digitising task may call `literarthur issue file`, so the others write an issue by hand as
  `issues/<batch date>_<slug>.md` in the `issues/README.md` format; `literarthur check` validates it. Issues
  the launcher files itself go through `literarthur issue file` with the same date.
- On `--timeout` the launcher kills the whole process tree (`taskkill /T /F` on Windows, where `claude` is a
  `.cmd` shim in front of node) and marks the task failed.
- The permission rules are a first fence, not the guarantee: the guardrail below checks every
  task after the run.

### Guardrail

After the agent, the launcher puts the task file back as it was (only `status` changes), puts INDEX.md,
library.bib, `records.sql` and `records.sqlite` back as the task found them and regenerates them, so a hand-edit of
one (a field added to a BibTeX entry, say) does not survive. Then, on the files the task changed (`run_task` of the
software):

1. **Paths.** Every changed path (deletions included) must match one of the task's `allowed` globs, or be the
   task file itself, `INDEX.md`, `library.bib`, `records.sql` or `records.sqlite`; `issues/*.md` is open to **new** files only
   (editing `issues/README.md` or an existing issue is a stray path). In a glob, `*` and `?` stay inside
   one folder and `**` crosses folders, so `notes/*.md` does not match `notes/sub/x.md`.
   The globs and the `done` commands are those of the task file as it was before the run.
2. **No verified record.** An unattended task never sets or changes `verified`: a record of a changed
   `papers/*/records.yaml` that is marked `verified`, or a verified record whose content differs, compared with the copy
   as the task found it, fails the task. Verified records the task leaves untouched do not.
3. **`done` commands.** Each one is run through the shell in the Staging copy, in order (timeout 600 s
   each); every one must exit 0. The shell is `%COMSPEC% /c` (`cmd.exe`)
   on Windows, `/bin/sh -c` elsewhere, so write commands that both understand (no `&&` quoting tricks,
   no bash-only syntax). A comma inside a command splits it: the flat frontmatter reads
   `done: [a, b]` as the list items `a` and `b`, with no escape; put such a command
   in a script and list the script.
4. **No leftovers.** After the commands, the Staging copy must hold exactly what it held before them: a `done`
   command that writes a file fails the task, instead of letting the file into its Change set unjudged.
5. **`literarthur check`.** The base must not get worse. Before the agent starts, the launcher records the
   errors the check already reports in the Staging copy (the baseline); after the run, only an error that is
   not in the baseline fails the task. A failure that was there before (another paper's, say) neither
   blocks a task nor is blamed on it; whether the task fixed *its* failure is what its `done` commands
   prove. The same delta applies to the stop-on-issue case below.

The first failure puts the Staging copy back as the task found it (its edits are dropped), marks the task `failed`,
writes the reason in the report's Note column, and files an issue (`literarthur issue file`, status `open`, `task:` set)
that carries the same reason; that issue is the whole Change set of the failed task. Later tasks still run.

An agent that files issues and changes nothing else (only new `issues/*.md` files, besides the task
file, `INDEX.md` and `library.bib`) has stopped on purpose: after a check pass, the task is
recorded `failed` with the note `stopped by agent: <issue path>`, its issues are kept, and the
launcher files no second one. If that check fails (an invalid issue), the task is rejected as
above and the invalid file is dropped. An issue filed next to real work does not stop the task.

## Generating tasks

`literarthur tasks generate` fills `tasks/` (and `issues/`) from the base itself. It runs nothing: it writes
files in the Data root. A task name is deterministic (a slug plus a short hash of its source), and a source is
skipped when a task of that name exists in any status (`queued` ... `rejected`) or when its issue was already
filed, so a rerun creates nothing new. It prints one line per task or issue: `created`, `exists`, `issue filed`,
or `skipped <name>: <reason>`. A generated task is `queued`, and a batch runs it once it is.

| Source | Task | `allowed` | `ocr_pages` |
|---|---|---|---|
| a `decided` issue | `issue-<issue-name>-<hash>` | primary: the card; rename: both folders; free text: the card, `corrections.yaml`, `records.yaml` (and the `.lite.md` texts, for `literarthur build lite`) | 0 |
| a loose `papers/*.pdf` | `ingest-<pdf-name>-<hash>` | `papers/**` | the PDF's page count |
| the mechanical `literarthur check` failures of one paper | `fix-<paper>-<hash>` | the card and/or the `.lite.md` | 0 |

- **Decided issues.** Only `status: decided` issues are read (the user rules on an issue by setting it to
  `decided`, see `issues/README.md`). A structured ruling is a line of its own, anywhere in the issue, in
  either form (a leading `-` is fine): `primary: <tag>` (make that tag of `tags.toml` the card's Primary tag;
  the folder stays) or `rename: <new folder>` (rename the paper's folder). Without such a line, the text of
  the issue's `## Decision` section makes a **free-text ruling task**: the agent carries out that text by
  editing only the paper's card, `corrections.yaml` and `records.yaml` (it may run `literarthur build lite` for that
  paper after a correction), and files an issue when the ruling needs anything else. An issue with neither
  (no ruling line and no Decision text), with a tag that is not in `tags.toml`, with a `paper:` that is no
  folder or key of `papers/`, or whose rename target exists, is `skipped` with the reason. The issue stays
  `decided` after the task: you set it `done` (Dashboard **Mark done**) once you have reviewed the result.
  Every decided issue gets a task, so mark done a ruling that needs no work before you generate.
  `generate --issues` makes the issue tasks only (no ingest or fix tasks); `generate --issue <file>` (a
  path, or a file name under `issues/`) makes the one task of that issue. The Dashboard runs these two
  (Issues view **Make task**, Tasks view **Tasks from decided issues**) and adds the tasks to the Selection.
  The task name is the whole issue file name plus a short hash of it, so two issues cannot share one. Its
  `done` command is `literarthur check --paper <folder>` (the new folder, for a rename): the check
  limited to that one paper, which prints the same messages as the full run and ignores the rest of the base.
  A `done` command goes through the shell, so it is built only for a plain folder name (letters, digits,
  `_`, `.`, `-`). For any other name (`Smith & Jones 2020`, say) no task is made: `generate` files an open
  issue `Cannot generate a task for issues/<file> (<hash>)` with the reason.
- **Loose PDFs.** One ingestion task for each `papers/*.pdf`. Its body tells the agent to follow
  `.claude/skills/ingest-papers/SKILL.md` with the unattended changes spelled out. The page count comes from
  the PDF's page tree, else from counting `/Type /Page` objects in the file; a PDF whose pages cannot be counted,
  or whose name holds a quote, `%` or a line break, is skipped. `ocr_pages` is that count, so `run` needs
  `--ocr-cap` at least as large. The new folder's name is known only after the OCR, so `allowed` is `papers/**`,
  which covers the paper folder (INDEX.md and library.bib are always allowed). The task has
  `web: [api.crossref.org, doi.org]` for the DOI lookup: the `literarthur crossref` rules, and WebFetch on doi.org
  for a DOI Crossref does not know. Its `done` command is `literarthur check --added-since <date>`, the date the task
  was generated: it checks only the papers whose card `added:` is on or after that day and fails when there is none.
  Another paper's failure does not block an ingestion. `--added-since` cannot be combined with `--paper`.
  A loose PDF sits in `papers/`, which the Staging copy keeps (it leaves out only the PDFs inside paper folders): the
  agent converts it there with `-o papers`, and `literarthur ocr` moves it into the new folder's `not_to_use/`.
  The new folder, its PDF and its `assets/ocr.json` are then added files of the task's Change set, and the loose
  PDF a removed one, so accepting the task brings the whole paper into the Data root and clears the loose PDF; rejecting
  it leaves the loose PDF where it was. A task is never regenerated while a file of its name exists, whatever its
  status: to retry a rejected or failed ingestion, delete `tasks/<name>.md` and run `generate` again.
- **Check failures.** `literarthur check --json` gives each failure its paper and a kind. Three kinds are mechanical:
  a missing card field (the agent fills it from the paper's own text), a tag not in `tags.toml`, and
  a `corrections.yaml` not applied to its `.lite.md` (the task runs `literarthur build lite <folder>`, the one Bash
  rule above). **One task per paper** covers all its mechanical kinds: `fix-<paper>-<hash>`, the hash covering
  the paper and its sorted failure messages (a new failure makes a new task, the same ones the same name).
  Its `done` command is `literarthur check --paper <folder>`, which fails while *any* failure of
  that paper stands, so separate tasks for one paper would block each other. For the same reason, a paper
  that also has a failure that needs your judgement (a bad card, markers, a correction that does not match, a
  missing `assets/`, a layout error, a OneDrive conflict copy) gets **no task**: it gets issues for all its failures. So
  does a paper whose folder name is not plain (see Decided issues). Every failure that is not a task becomes
  an `open` issue titled `Check failure: <kind> [in <paper>] (<hash>)` for you to rule on, the hash being a
  short hash of the failure messages. Only an issue still `open` or `decided` blocks a new one with that
  title: once you set an issue `done` and the same failure comes back, `generate` files it again. A stale
  INDEX.md or library.bib is ignored: every task and `accept` regenerates them. When the `literarthur`
  command cannot run, `generate` prints a warning naming the install step and makes no task and no issue
  from the check: that is a tooling error, not a failure of the base.

## Figure tasks

`literarthur figures tasks --tag|--digitise [--paper KEY ...]` queues the two figure steps of the digiplot link
(`literarthur figures list|tag|prepare|import`). Like `generate`, it runs nothing: it writes `tasks/*.md` in the
Data root and prints one line per paper (`created`, `exists`, `skipped <paper>: <reason>`). A task that exists in any
status is never rewritten.

- `--tag`: one `figures-<paper>-<hash>` task per paper whose `figures.yaml` has no `screened` date (the agent tags
  the plots and ends with `figures tag <paper> --screened`). `allowed`: `figures.yaml`, `records.sql`, `records.sqlite`.

### Digitising figures

`--digitise`: one `digitise-<paper>-<hash>` task per paper whose `figures.yaml` has tagged figures, or panels of a
figure that lists `panels`, with no Digitisation (no `digitised` block, for that panel). A paper with no `figures.yaml`,
or with every figure digitised, gets none. `allowed`: `papers/<folder>/figures.yaml`, `records.yaml`, `digitised/*`,
`records.sql`, `records.sqlite`; `done`: `literarthur check`; `ocr_pages` 0. The body lists the figures still to do and
tells the agent to: run `literarthur figures prepare <folder>` (it prints the absolute path of the Working project);
drive digiplot-mcp in Headless mode on that Working project (`open_project`, `list_figures`, then per figure, always
passing `figure`: `view`, `detect_axes`, `set_calibration`, `image_colours`, `add_dataset`, `auto_trace` or `add_points`,
`set_metadata`); name each dataset as the record text and set the x condition and the units from the axis labels and the
caption; run `literarthur figures import <folder> <id> [--panel P] --method auto --by agent`; never set `verified`; and
file an issue (`literarthur issue file`) for a figure it cannot calibrate. The Working project lives in the state
folder, not in the Data root and not in the Staging copy, so it is no stray path for the guardrail.

For such a task (its `allowed` globs include `papers/<folder>/digitised/*`) the permission rules add, for that paper
only, `Bash(literarthur figures list|prepare|import <folder> ...)` (no `tag`), `Bash(literarthur issue file *)` and
`mcp__digiplot__*`.

**The digiplot MCP route.** The batch agent runs with `--restricted --strict-mcp-config` and no `--mcp-config`
unless the task digitises, so it sees no MCP server at all, neither the user's `mcp-hub` nor `digiplot-mcp` itself;
and without `--strict-mcp-config` `claude` loads the user's whole MCP configuration, which costs far more than a
task's budget. So for a digitising task the launcher passes an explicit `--mcp-config <logs dir>/<task>.mcp.json`,
which it writes before the agent starts:

```json
{"mcpServers": {"digiplot": {"command": "<folder of digiplot_exe>/digiplot-mcp.exe", "args": []}}}
```

`digiplot-mcp` is the program of that name beside the `digiplot_exe` machine setting (`env/<MACHINE>/settings.toml` of
the Data root; set it in the Dashboard Settings view). Without the setting, or without the program, the task is
`failed` at once (`agent exited 1: ...`) and the batch goes on. No args means Headless mode: no window, the Project
files are the state.

Known limits: a task is made once per paper (`exists` afterwards, whatever its status), so figures it left undigitised
(an issue was filed) are not queued again unless you delete the task file; the agent's Calibration and points are a
first pass, to be compared with the figure on the page before anyone sets `verified`.

## Backfilling records

`literarthur tasks backfill <synthesis page> [--paper KEY ...]` queues the extraction of records
(`papers/<folder>/records.yaml`, format: AGENTS.md, section Records) for the papers a research question
needs. Like `generate`, it runs nothing: it writes `tasks/*.md` in the Data root and prints one line per
paper (`created`, `exists`, `skipped <paper>: <reason>`).

- **Source.** `<synthesis page>` is a page of `synthesis/` (a path, or its name with or without `.md`).
  The question is the one in its frontmatter; the papers are the card keys it cites (`[@Key...]` outside
  code), plus every `--paper KEY` (a card key or a folder name). Anything else is read as the question
  itself, and then `--paper` must name the papers: `backfill "Does X depend on Y?" --paper Rabeya_2025`.
- **One task per paper without records.** `records-<paper>-<hash>` (the hash covers the folder only, so a
  second question about the same paper does not make a second task). A paper that has a `records.yaml`
  already is skipped, as is a paper whose task exists in any status; an unknown key is skipped with the
  reason; a folder name the shell would misread files an open issue, as for `generate`.
- **The task.** `allowed` is `papers/<folder>/records.yaml` alone, `ocr_pages` 0, no web. The body gives the
  question and tells the agent to extract the numbers that bear on it, page-anchored, in the paper's units,
  **never `verified`** (it is set only interactively, after a PDF check; `[@Key#type-N, unverified]` is how a page cites
  such a record until then). `done`: `literarthur records validate papers/<folder>/records.yaml` (the file
  exists and follows schema v2) and `literarthur check --paper <folder>`.
- **The database.** The agent has no rule for `literarthur build db`: the launcher rebuilds `records.sql` and
  `records.sqlite` after each task (the guardrail lets them through as generated files), and
  `accept` regenerates them with INDEX.md and library.bib.
- **An unattended task never sets or changes `verified`.** It is set only interactively, after the value was
  checked against the PDF (AGENTS.md, Records). The guardrail fails any task (backfill or ingestion included)
  that marks a record in a `papers/*/records.yaml` `verified`, or changes anything in a record already
  verified (its values, conditions, note or `verified` block); verified records the task leaves untouched do not
  trip it.
- An ingestion task (above) extracts the records of the new paper itself (step 7 of the ingest skill).

Known limits of the generators:

- A fix task's name and an issue-task's name are fixed by their source, so the same failures (same
  messages) coming back after the task was settled does not make a second task; delete the old task file
  to have it generated again.
- The agent has no tool to delete or move a file, so a `rename:` task can copy but not remove the old
  folder, and will usually stop and file an issue; `primary:` (a Primary tag change) is a plain edit.
- A records task checks that the file parses and the paper passes `literarthur check`, not that the records are the
  right ones: review them, and verify the ones a synthesis cites.

## Accepting and rejecting a batch

Review each task's **Change set** (the files it added, changed or removed, with their before and after content) in the
Dashboard's Batch review, or read the report `<state folder>/batches/<date>/report.md`. Then settle it:

```
literarthur tasks accept <date>             copy the Change sets of the whole batch into the Data root
literarthur tasks accept <date> <task>...   copy only those tasks' Change sets
literarthur tasks reject <date> [<task>...] drop the Change sets of the named tasks, or of the rest
```

- **`accept`** copies the files of each Change set into the Data root, in the batch's order, and marks each task that
  finished `done` as `accepted`. A task that `failed` keeps that status (its Change set is the issue the launcher
  filed for it, which is copied). With task names, only a `done` task can be named, and the others stay waiting. A
  Change set is deleted once it is accepted. INDEX.md, library.bib and the records database are regenerated from
  the Data root rather than copied.
- **Refusals.** Nothing is copied, and the command names the files, when a file of a Change set is not in the
  Data root as the Staging copy found it (the user or another machine edited it since, or an earlier task of the
  batch was not accepted yet): accept the earlier tasks first, or reject these. A task whose status in the Data
  root is not `queued` cannot be accepted (reject drops its Change set). An unknown date or task name is refused.
  A copy that stops part-way (a file that cannot be written) keeps the Change sets: accept again to finish.
- **`reject`** drops the Change sets and marks the tasks `rejected`; nothing from them reaches the Data root. The
  Change set of a task that was settled elsewhere (already `accepted` or `rejected`) or whose task file is gone is
  dropped too, the task file left as it is, and the output says so. A task that `failed` may be rejected too.
- **No git.** Neither command runs git or commits anything; a Change set is the only record of what a task did
  until it is accepted or rejected, and a deleted one cannot be recovered.

### Known limits

- **OCR cap.** The cap counts the pages a task *declares* in `ocr_pages`; the launcher does not
  measure what the agent spends. The report shows the declared pages of every queued task (also the
  skipped ones) under "OCR pages (declared)". The Bash rule for `literarthur ocr` exists only for tasks
  with `ocr_pages` above 0, and `--max-budget-usd` bounds the model spend, but nothing stops such an
  agent from OCR-ing more pages than it declared.
- **`literarthur page --png`.** It writes the PNG to the OS temp directory, which `--restricted` keeps out of
  the agent's reach: Read cannot open that file. An agent can run `literarthur page KEY PAGE` (it prints the
  PDF path and page index) but cannot look at the rendered page.
