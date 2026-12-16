# Ingest runs

## Purpose

An Ingest run converts and indexes the PDFs the user ticked in the Dashboard, one headless agent per PDF, tracked in a status file. This spec also covers the scan that lists the PDFs and the duplicate rules it applies.

## Requirements

### Requirement: Scan the PDFs to ingest

`merlit ingest scan` SHALL list the loose PDFs of `papers/`, the supplements in a table of their own, and the paper folders that need backfill, with pages, size and cost. It SHALL flag a PDF that duplicates a paper of the base or another loose PDF before any OCR is paid for, and SHALL say when a check could not run.

#### Scenario: Loose PDFs and backfill folders are listed

- WHEN `papers/` holds loose PDFs and a folder with a text but no card
- THEN the loose PDFs are listed and the folder is listed for backfill

#### Scenario: Supplements are listed apart

- WHEN a paper folder holds a supplement PDF
- THEN the scan lists it under Supplements with its cost, not among the loose papers

#### Scenario: Duplicate of a card is flagged

- WHEN the first page of a loose PDF carries the title of a card
- THEN the scan flags it as a likely duplicate of that paper

#### Scenario: Identical loose PDFs are flagged

- WHEN two loose PDFs are byte for byte the same
- THEN the second is flagged as identical to the first

#### Scenario: Copy of a stored PDF is flagged

- WHEN a loose PDF is identical to a PDF in a paper's `not_to_use/`
- THEN the scan flags it as identical to the stored PDF of that paper

#### Scenario: Unchecked PDF is reported

- WHEN the text of a PDF cannot be read
- THEN the scan says the DOI and title were not compared

### Requirement: Recognise a paper by its identity

The duplicate rules SHALL match a PDF to a card by the DOI printed on its first page or by the whole title on its first page, ignoring case, accents and line breaks, and SHALL NOT match on a citation of another paper.

#### Scenario: Own DOI matches

- WHEN the first page carries the DOI of a card
- THEN the card is a hit with the reason same DOI

#### Scenario: Title on page one matches

- WHEN page one carries the whole title of a card in other case or with a line break
- THEN the card is a hit with the reason same title on page 1

#### Scenario: Citations do not match

- WHEN a title appears only in a reference list or a DOI only after the first page's own DOI
- THEN there is no hit

#### Scenario: Part of a title does not match

- WHEN only the start of a title is given
- THEN there is no hit

#### Scenario: Stored copy is found by content

- WHEN a PDF has the same bytes as a stored PDF of a paper
- THEN the paper's folder is answered, and a file of the same size with other bytes is not

### Requirement: Track a run in a status file

`merlit ingest new` SHALL write a status file that lists each chosen PDF as queued, as a paper or a supplement, and SHALL refuse a file that is not a PDF of `papers/` or a paper folder.

#### Scenario: Papers and supplements are queued

- WHEN a loose PDF and a PDF inside a paper folder are given
- THEN the status file lists both as queued, the second as a supplement of that folder

#### Scenario: Other files are refused

- WHEN a file other than a PDF of the papers is given, or no file at all
- THEN no status file is written and the command says why

### Requirement: One agent per PDF, each ending in a state

`merlit ingest run` SHALL work through the queued PDFs in order, one headless agent per PDF with a budget, and SHALL leave each as done, duplicate or failed. After the last one it SHALL rebuild the index, the bibliography and the database and run the check once, only if a paper was done.

#### Scenario: Each PDF ends done, duplicate or failed

- WHEN the agents finish three PDFs
- THEN the status file shows the first done, the second duplicate and the third failed with the agent's exit code and output tail

#### Scenario: Final steps run once

- WHEN at least one PDF is done
- THEN the index, bibliography, database and check run once and their result is recorded

#### Scenario: Nothing ingested skips the final steps

- WHEN no PDF is done
- THEN the final steps are not run and the result says no paper was ingested

#### Scenario: Agent without a card is failed

- WHEN an agent ends without leaving a card in the paper folder
- THEN that PDF is failed

### Requirement: One Ingest run at a time

An Ingest run SHALL refuse to start while another run is live on this machine or the Data root lock is held, and SHALL take over a lock whose process is gone.

#### Scenario: Live run refuses a second

- WHEN a run starts while another run's process is alive
- THEN it refuses and names that process

#### Scenario: Stale lock is taken over

- WHEN the lock names a process that is gone
- THEN the run starts and removes the lock when it ends

#### Scenario: Another desktop holding the Data root lock refuses it

- WHEN another desktop holds the Data root lock
- THEN the run does not start and names the holder

### Requirement: Keep each agent within bounds

Each agent SHALL run headless with a budget in US dollars, without prompting, and with a permission list limited to the commands of the ingest skill, the paper folders and the allowed sites.

#### Scenario: Agent command is scoped

- WHEN the command of an agent is built
- THEN it sets the budget and a no-prompt permission mode
- THEN it allows the ingest commands and the paper folders and no general shell

### Requirement: Move a duplicate out of the base

`merlit ingest duplicate FOLDER` SHALL move the new folder of a duplicate out of `papers/` into the state folder, also when that is on another drive, and SHALL take only a plain folder name.

#### Scenario: Duplicate folder moves out

- WHEN a paper folder is given
- THEN it is moved to the state folder and no longer in `papers/`

#### Scenario: State folder on another drive

- WHEN the state folder is on another drive than the Data root
- THEN the folder is copied there, each file is compared with its original, and only then is the original removed

#### Scenario: Move that fails keeps the paper

- WHEN the folder cannot be copied
- THEN the command fails with the reason, the folder in `papers/` is whole and no partial copy is left

#### Scenario: Path-like names are refused

- WHEN the name has a separator, a parent reference or a drive
- THEN the command refuses and nothing outside `papers/` is moved
