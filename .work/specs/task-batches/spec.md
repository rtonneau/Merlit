# Task batches

## Purpose

A Task is a unit of work for an agent. A Batch runs the queued tasks unattended on a Staging copy of the Data root, judges the work of each one, and keeps it as a Change set until the user accepts or rejects it. This spec covers running a batch, the limits of the agent, the judgement, the Change sets with accept and reject, and the tasks generated from the base. The format of a task file belongs to `base-check`, the lock a batch takes to `data-root`, and the Ingest run to `ingest-runs`.

## Requirements

### Requirement: A batch runs the queued tasks

`merlit tasks run` SHALL run the queued tasks of the Data root in file-name order, each once, and SHALL leave alone, still queued, a task that the check would reject, whose status it cannot set, that would pass the OCR cap or whose Change set still waits. It SHALL refuse a batch that already exists for its date and arguments out of range, before any agent starts.

#### Scenario: Only queued tasks run

- WHEN `tasks/` holds queued tasks and tasks in other statuses
- THEN only the queued ones run

#### Scenario: No queued task makes no batch

- WHEN no task is queued
- THEN the command says so, starts no agent and makes no Staging copy

#### Scenario: Unusable task is skipped and stays queued

- WHEN a queued task has an invalid file, or a status line that the launcher cannot rewrite
- THEN it is skipped with that reason in the report and stays queued

#### Scenario: Task past the OCR cap is skipped

- WHEN a task's declared OCR pages would take the total past the cap, which is zero unless `--ocr-cap` gives another
- THEN it is skipped and stays queued, and a later, smaller task may still run

#### Scenario: Task with a waiting Change set is not run again

- WHEN a queued task has a Change set of an earlier batch that is not accepted or rejected
- THEN it is skipped, without spending its OCR pages, and the report names that batch

#### Scenario: Existing batch of the date is refused

- WHEN a batch of the same date still holds Change sets
- THEN the command refuses and starts no agent, and runs again once they are accepted or rejected

#### Scenario: Arguments out of range are refused

- WHEN the date is not YYYY-MM-DD, the cap is negative, or the budget or the timeout is not a usable number
- THEN the command exits 2, says why and starts nothing

### Requirement: A batch never writes the Data root

A batch SHALL work on a Staging copy in the state folder and leave the Data root as it found it until the user accepts a Change set. The copy SHALL leave out the PDFs, the OCR responses and the lock, and SHALL be removed when the batch ends, however it ends.

#### Scenario: Agents work in the copy

- WHEN an agent runs
- THEN its working directory and `MERLIT_DATA` are the Staging copy and `MERLIT_SOURCE_DATA` is the Data root it was made from

#### Scenario: Copy leaves out PDFs and OCR responses

- WHEN the Staging copy is made
- THEN the PDFs of paper folders and the OCR responses are missing, and every other file, loose PDFs and empty folders included, is there

#### Scenario: Data root is untouched until accept

- WHEN a batch has run
- THEN no file and no task status of the Data root has changed, and the Change sets, the copy and the logs are in the state folder

#### Scenario: Leftover copy refuses the batch

- WHEN a Staging copy or its mirror is left by a dead run for the same date
- THEN the batch is refused, names the folders and leaves them for the user to remove

### Requirement: One agent per task, within limits

Each task SHALL run as one separate agent process on the Staging copy, with the task body as its prompt, a budget in US dollars and a timeout, and with only the tools its task needs. A failed agent SHALL mark its task failed and SHALL NOT stop the batch.

#### Scenario: Failed agent leaves no edits

- WHEN an agent exits with an error
- THEN its edits are discarded, the task is failed with the exit code and the tail of its output as the note, and the next task still runs

#### Scenario: Hung or missing agent is reported

- WHEN an agent exceeds the timeout, cannot be found or cannot start
- THEN its whole process tree is killed when it hangs, the task is failed with an exit code and a message, and the batch goes on

#### Scenario: Agent works without prompts and without git

- WHEN the agent command is built
- THEN it ignores the user's settings files, denies any tool no rule allows, has no session, no git and no MCP server of the user, and may edit only the task's allowed paths and new issues

#### Scenario: Shell is limited to named commands

- WHEN the agent command is built
- THEN the shell is allowed only the check, the index and bibliography builds, the page command, and the rules the task earns: the OCR command for a task with OCR pages, and `merlit build lite` for one paper only for a task that may write that paper's text; never a wildcard, a batch command, `--all`, `--force` or another Data root

### Requirement: The work of each task is judged

After each agent the launcher SHALL judge the files the task changed: every path inside the task's `allowed` globs, every `done` command passing, no file left behind by those commands, no new error from `merlit check`, and no verified record set or changed. A task that fails any of these SHALL be failed with its work dropped, and an issue filed with the reason.

#### Scenario: Stray path fails the task

- WHEN a task adds, changes or deletes a file outside its allowed globs, or rewrites its own task file
- THEN its work is dropped, it is failed with the note `paths outside allowed`, an open issue with the reason is filed as its whole Change set, and the globs judged are those of the task file as it was before the run

#### Scenario: Done commands must pass in the copy

- WHEN the task's `done` commands run
- THEN they run in the Staging copy after the work, in order, and a non-zero exit fails the task

#### Scenario: Old failure does not fail the task

- WHEN the base already fails the check before the agent starts and the agent adds no error
- THEN the task is done

#### Scenario: New error fails the task

- WHEN the agent's work adds an error to what the check already reported
- THEN the task is failed with the count of new errors and the work is dropped

#### Scenario: Marking a record verified fails the task

- WHEN a task sets `verified` on a record of a `records.yaml`
- THEN it is failed, naming the record

#### Scenario: Editing a verified record fails the task

- WHEN a task changes the content of a record that is already verified
- THEN it is failed

#### Scenario: Agent that only files issues is stopped

- WHEN a task adds only new issue files, passing the check
- THEN it is recorded failed with the note `stopped by agent`, its issues are kept and no second issue is filed

#### Scenario: Fault of the launcher fails the task

- WHEN the check, a command or the regeneration after the agent fails or panics
- THEN that task is failed with the fault as its note and the batch goes on

### Requirement: A Change set records what a task did

Each task SHALL end with a Change set in the state folder listing the files it added, changed or removed, each with its before and after content and hashes, and the batch SHALL end with a report.

#### Scenario: Change set lists added, changed and removed files

- WHEN a task adds, changes and deletes files
- THEN each file is listed with its kind, the hash of the Data root's version before and of its own after, and its before and after texts, and a path outside the Data root is refused

#### Scenario: Report lists every queued task

- WHEN the batch ends
- THEN `report.md` has a row for each queued task with its paper, status, declared OCR pages, number of files and note, says the OCR pages are declared and not measured, and names the accept and reject commands

### Requirement: The user accepts or rejects each Change set

`merlit tasks accept` SHALL copy the Change sets of a batch, or of the named done tasks, into the Data root in the batch's order and mark them accepted, and SHALL refuse, copying nothing, when a file of a Change set is not in the Data root as the copy found it. `merlit tasks reject` SHALL drop Change sets and mark their tasks rejected. Neither runs git.

#### Scenario: Accept copies the whole batch

- WHEN the user accepts a batch
- THEN the files are copied into the Data root, the done tasks become accepted, the Change sets are deleted, and nothing else in the Data root changes

#### Scenario: Accept takes only the named tasks

- WHEN the user names done tasks
- THEN only their Change sets are copied and the others wait

#### Scenario: Changed Data root refuses the accept

- WHEN a file of a Change set has changed in the Data root since the copy was made, an added file now exists there, or a removed file has changed
- THEN nothing is copied and no status is written, the command names the files, and the user may reject instead

#### Scenario: Failed task stays failed and its issue is kept

- WHEN a batch holding a failed task is accepted
- THEN its issue is copied, the task stays failed, and naming that task alone is refused

#### Scenario: Reject drops the Change sets

- WHEN the user rejects named tasks, or the rest of the batch
- THEN their Change sets are dropped, their tasks become rejected, failed ones included, and nothing else changes in the Data root

#### Scenario: Unknown batch or task is refused

- WHEN the date is not valid, the batch has no Change set left, or a task has none
- THEN the command exits 1 and says which

### Requirement: Tasks are generated from the base

`merlit tasks generate` SHALL write queued tasks, and open issues for what it cannot make a task of, from the decided issues, the loose PDFs of `papers/` and the failures of `merlit check`, with names fixed by their source. It SHALL create nothing for a source whose task exists in any status or whose issue is still open or decided.

#### Scenario: Primary ruling makes a task

- WHEN a decided issue holds a line `primary: <tag>` and the tag is in `tags.toml`
- THEN a queued task may edit the paper's card only, checks that paper, and tells the agent to make that tag the Primary tag, and an open issue makes none

#### Scenario: Free-text ruling makes a task

- WHEN a decided issue has a Decision text and no ruling line
- THEN the task may edit the card, `corrections.yaml` and `records.yaml`, and may rebuild that paper's text

#### Scenario: Ruling it cannot carry out is skipped

- WHEN the tag is unknown, the paper is neither a folder nor a key, the rename target exists, or the line is not a known form
- THEN the issue is skipped with the reason and no task is made

#### Scenario: Loose PDF makes an ingestion task

- WHEN `papers/` holds a loose PDF
- THEN one queued task names it, declares its page count as OCR pages, may write under `papers/`, may reach Crossref and doi.org, and ends with a check of papers added since that day

#### Scenario: Failures of a paper make one fix task

- WHEN a paper has only mechanical failures: a missing card field, a tag not in the list, a correction not applied
- THEN one task for that paper may edit its card and text, and its `done` command checks that paper

#### Scenario: Judgement failure gets issues and no task

- WHEN a paper also has a failure that needs the user's judgement, or a failure belongs to the whole base
- THEN no task is made and each failure becomes an open issue naming the paper

#### Scenario: Generating again creates nothing new

- WHEN `generate` runs again, or a task of that name exists in any status, or its issue is still open or decided
- THEN it reports `exists` and creates no task and no issue

#### Scenario: Unplain folder name gets an issue, not a task

- WHEN a paper folder's name would be misread by the shell
- THEN no task is made and an open issue says why

### Requirement: Records and figure tasks are queued

`merlit tasks backfill` and `merlit figures tasks` with `--tag` or `--digitise` SHALL queue one task for each paper that needs the step, never rewrite a task file that exists, and report each paper as created, existing or skipped with the reason.

#### Scenario: Backfill queues each cited paper without records

- WHEN a synthesis page cites papers, some of which have a `records.yaml` or no card
- THEN one task is made for each cited paper without records, may write that paper's `records.yaml` only, is told never to set `verified`, and the others are skipped

#### Scenario: Figure tasks are made once for each paper

- WHEN papers have unscreened or undigitised figures
- THEN one tag task is made for each paper with no `screened` date, one digitise task for each paper with undigitised figures or panels, and a paper whose figure list is invalid is skipped

#### Scenario: Digitising task gets the digiplot tools

- WHEN a digitising task runs
- THEN its agent is given an explicit MCP configuration naming `digiplot-mcp` beside `digiplot_exe`, and is failed at once when that setting or program is missing
