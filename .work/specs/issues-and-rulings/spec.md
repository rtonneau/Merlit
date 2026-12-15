# Issues and rulings

## Purpose

An Issue is a doubt an agent found and must not settle itself; the user rules on it. This spec owns the file an agent files, how issues are read with the passage they cite, and what saving a ruling and Mark done do to the file. The format check belongs to `base-check`, the task a ruling becomes to `task-batches`, and the fact that the user can rule and mark done in the Dashboard to `dashboard`.

## Requirements

### Requirement: Agents file an open issue

`merlit issue file` SHALL write `issues/YYYY-MM-DD_<slug>.md` with the status open, the paper, the task that raised it when one is given, the severity only when it is a warning, the title as the heading and the body. It SHALL never overwrite a file and SHALL write nothing when its input is refused.

#### Scenario: Issue is written open

- WHEN an agent files an issue with a paper, a task, a title and a body
- THEN the file is named by the date and a slug of the title, holds `status: open`, the paper, the task, the title and the body, and the command prints its path

#### Scenario: Filed issue passes the check

- WHEN an issue has just been filed in a base that passes `merlit check`
- THEN the check still passes

#### Scenario: Same title gets a numbered name

- WHEN the same title is filed again on the same day
- THEN the new file ends in `-2`, then `-3`, and the first file is not changed

#### Scenario: Warning is written, error is not

- WHEN the severity is `warning`
- THEN the file has a `severity: warning` line, and an error, the default, leaves the line out

#### Scenario: Unknown severity is refused

- WHEN the severity is neither `error` nor `warning`
- THEN no file is written

#### Scenario: Missing or composite values are refused

- WHEN the paper, the title or the body is empty, or the paper or the task holds a comma, a bracket or a line break
- THEN the command exits 1, says the value must be a single plain value, and creates neither the file nor the `issues/` folder

#### Scenario: Body may come from standard input

- WHEN the body is read from standard input
- THEN its quotes are kept and the blank space around it is trimmed

### Requirement: Issues are read from the folder

The files of `issues/` other than `README.md` SHALL be the issues. Each SHALL be read with its id (the file name without `.md`), status, paper, raising task, severity (error when absent), title (the first heading, else the id), body without the Decision section, and decision text. A file that cannot be read SHALL be reported with its reason and SHALL NOT hide the others.

#### Scenario: README and other files are not issues

- WHEN `issues/` holds `README.md`, a file that is not Markdown and a folder named like a file
- THEN none of them is listed and none is found by id

#### Scenario: Unreadable issue is reported

- WHEN an issue file has no frontmatter, or lacks its status or its paper
- THEN the list names it with the reason and the other issues are still listed

#### Scenario: Fields are read

- WHEN an issue has a status, a paper, a task, a title and a body
- THEN each is returned, and the decision is empty while there is no Decision section

#### Scenario: Decision heading in a code fence is not a section

- WHEN the line `## Decision` sits inside a code fence of the body
- THEN it stays in the body and the issue has no decision

#### Scenario: Issue shows the task made for it

- WHEN the task file generated for an issue exists
- THEN the issue names that task and its status, and the status is empty when the task file has none

#### Scenario: Task name follows the file name

- WHEN a task is made for an issue
- THEN its name is `issue-` and a slug of the whole file name plus a short hash of that name, so two issues never share one

### Requirement: An issue shows the passage it cites

An issue SHALL show the passage of its paper's text on the PDF page it cites (`PDF p. N`), the paper being named by its folder or its key. When it cites no page, or the text has no marker for the page, it SHALL show the start of the text and say that the page was not found.

#### Scenario: Cited page is shown

- WHEN an issue cites `PDF p. 2` and the text has a marker for page 2
- THEN the passage is the text of that page, with the paper folder and the text file

#### Scenario: Paper may be named by its key

- WHEN the issue's paper is a card key
- THEN the folder is found from the key

#### Scenario: Missing page falls back to the start

- WHEN the cited page has no marker, or no page is cited
- THEN the start of the text is shown on page 1 and the passage is marked as not found

#### Scenario: Unknown paper has no passage

- WHEN the issue's paper is neither a folder nor a key
- THEN there is no folder and no passage

#### Scenario: Only PDF pages are cited

- WHEN a body says `PDF p. 7`, `PDF pp. 3, 71`, `PDF p.28`, `SI p. 5` or `PDF p. 0`
- THEN the cited page is the first valid PDF page, and an SI page or page 0 is not one

#### Scenario: Page text lies between markers

- WHEN a text has markers for pages 1, 2 and 4
- THEN page 2 is what follows its marker up to the next one, and page 3 has none

### Requirement: A ruling decides an open issue

Saving a ruling SHALL change only the status line of an open issue to `decided` and append a `## Decision` section holding `**Ruling (user, DATE):** <text>`. It SHALL refuse an empty ruling, a ruling with a `## Decision` line, an issue that is not open and an issue that already has the section, and SHALL write the file whole or not at all.

#### Scenario: Ruling changes only the status and appends

- WHEN the user rules on an open issue
- THEN `status: open` becomes `status: decided`, every other byte stays, and the section is appended with the ruling trimmed and the date

#### Scenario: Saved ruling reads back as decided

- WHEN a ruling has been saved
- THEN the issue is read with the status decided and the ruling as its decision

#### Scenario: Line endings and comments are kept

- WHEN the issue uses CR LF, has a comment after its status or has no final newline
- THEN the ruling is appended in the same line endings and the comment stays

#### Scenario: Bad ruling is refused

- WHEN the ruling is empty, or holds a line `## Decision`
- THEN nothing is written

#### Scenario: Issue that is not open is refused

- WHEN the issue is already decided or done, has no frontmatter, or already has a Decision section
- THEN the ruling is refused and the file is unchanged

#### Scenario: Ruling is saved once without leftovers

- WHEN a ruling has been saved and a second one is sent
- THEN the second is refused, the file is as the first left it, and no temporary file remains

#### Scenario: Unknown issue is not found

- WHEN the id is unknown, `README`, a path outside `issues/` or empty
- THEN no ruling is saved and the answer is not found

### Requirement: Mark done closes a decided issue

Mark done SHALL change only the `status: decided` line of a decided issue to `done`, keeping every other byte, and SHALL refuse an issue that is not decided.

#### Scenario: Only the status line changes

- WHEN a decided issue with CR LF endings, a comment after its status and a BOM is marked done
- THEN only the word `decided` of the first status line becomes `done`

#### Scenario: Only a decided issue is marked

- WHEN an open or a done issue is marked done
- THEN it is refused and the file is unchanged
