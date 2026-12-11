# Issues

One Markdown file per issue: `issues/YYYY-MM-DD_<slug>.md` (suffix `-2`, `-3` on
a name collision). An issue is a problem an agent found and must not settle
itself; the user rules on it. `README.md` is not an issue.
`literarthur check` validates every other `issues/*.md`; a missing
`issues/` folder is valid.

## Format

A flat frontmatter block, then the body in Markdown.

```
---
status: open
paper: 2024_Chappuis_flash_oxygen
task: example_task
---
# Short title

What was found, where (PDF page, section), and why it matters.
```

| Field | Required | Value |
|---|---|---|
| `status` | yes | `open`, `decided` or `done` |
| `paper` | yes | the paper the issue concerns (folder name or key), non-empty |
| `task` | no | the task that raised it; omit the line when there is none |
| `severity` | no | `error` (the default when the line is omitted) or `warning`. An open `error` turns the dashboard's Issues button red; open warnings alone leave it green |

The body must not be empty.

Status flow: `open` (filed by an agent) -> `decided` (the user rules; only the
user sets it) -> `done` (the ruling has been carried out).

Agents file issues with `literarthur issue file --paper <key> [--task <name>] --title <title>
(--body <text> | --body-file <file or ->) [--severity error|warning]` (the Data root is
found from `--data <path>`, else `LITERARTHUR_DATA`, else the User config, never from the working directory:
check it with `literarthur settings`), which prints the new file's path and always writes `status: open`. The file is
`issues/YYYY-MM-DD_<slug>.md` (slug of the title, suffix `-2`, `-3` on a collision; never overwritten);
`paper` and `task` must be single plain values (no comma, bracket or line break). Pass a body that holds
quotes on standard input (`--body-file -`).

## Decision

When the user rules on an issue in the dashboard, it sets `status: decided` and appends
one section at the end of the file; nothing else in the file changes:

```
## Decision

**Ruling (user, YYYY-MM-DD):** the user's text.
```

An agent may draft a ruling over the Dashboard link, as a Confirm request: the Dashboard
shows the issue and the draft, the user may edit the draft, and only the user's click saves
it, with the text as the user left it, in the form above. Until that click nothing is written.

Every ruling can become a task. Press **Make task** on the issue in the Dashboard,
**Tasks from decided issues** in the Tasks view, or run `literarthur tasks generate`
(see `tasks/README.md`). A ruling may hold one line of the form `primary: <tag>` (make that tag of
`tags.toml` the paper's Primary tag, the first entry of its `tags:`) or `rename: <folder>`
(rename the paper folder). Any other ruling becomes a free-text ruling task: an agent
carries out the `## Decision` text within the paper's card, `corrections.yaml` and
`records.yaml`, and files an issue if the ruling needs more. A ruling that needs no work
should be marked done instead, before you generate tasks in bulk.

**Mark done** in the Dashboard sets a `decided` issue to `done` and changes nothing else.
Use it once the ruling's task is accepted, or at once for a ruling
that needs no work.

The heading is exactly `## Decision`. A file has at most one such section, with text
under it, and never on an `open` issue (the section and `status: decided` go together).
`literarthur check` checks this. An issue ruled on by hand, with no `## Decision`
section, stays valid. An agent never writes this section (a draft it sent over the Dashboard
link is written by the Dashboard, on the user's click); it carries out the ruling and then
sets `done`.
