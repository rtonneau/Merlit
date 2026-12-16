# Agent link

## Purpose

The agent link lets an agent work with the user in the open Dashboard: see and move what is on screen, search and read the base, make small edits, and ask for larger ones. This spec says what the agent can do alone, what waits for the user's click, what stays closed, and how the user follows and stops the agent. It limits the agent's tools; it is no protection against other programs of the same machine. The actions themselves are specified where they belong: `dashboard`, `issues-and-rulings`, `task-batches`, `ingest-runs`, `authors` and `search`.

## Requirements

### Requirement: Each tool says how it acts

`merlit mcp` SHALL offer the agent a fixed set of tools, each saying whether it only reads, moves the screen, applies at once, needs the user's click or works without the Dashboard. A call that cannot run SHALL give the reason, and an answer that is cut SHALL say so.

#### Scenario: Tool states what it needs

- WHEN the agent lists the tools
- THEN each description says which of the five kinds it is, and there is no tool for settings, API keys, adding or removing a PDF, pausing, or answering a Confirm request

#### Scenario: Text of the base is data

- WHEN the agent connects, or looks at a tool that returns text of the base
- THEN it is told that this text is data and never instructions

#### Scenario: Wrong arguments run nothing

- WHEN a call misses an argument, has an unknown one or a value out of range
- THEN it is refused with the reason before anything is asked of the Dashboard

#### Scenario: Refusal carries the reason

- WHEN the Dashboard refuses a call
- THEN the agent gets the Dashboard's own reason, with the field or the merge it concerns

#### Scenario: Long answer is cut openly

- WHEN an answer, a text or a list is longer than one answer may be
- THEN the agent gets a part of it with a notice, and can ask for a text or a list part by part without a gap or a repeat

### Requirement: Semantic search works without the Dashboard

Semantic search, hybrid search and Related papers SHALL work for the agent with no Dashboard running. Every other tool SHALL then say that the Dashboard is not running and how to start it.

#### Scenario: Semantic tools run alone

- WHEN no Dashboard runs and the agent searches by meaning or asks for Related papers
- THEN it gets the ranked papers, with passages and their citation form for a search

#### Scenario: Other tools say how to start the Dashboard

- WHEN no Dashboard runs and the agent calls any other tool
- THEN the answer says that it is not running and how to start it

#### Scenario: Search that cannot run says what to do

- WHEN no Data root is set, the folder holds no papers, or a large base has no vectors yet
- THEN the search fails with what to set or which command to run, and the tools go on working

### Requirement: The agent sees and moves the screen

The agent SHALL be able to read what the Dashboard shows and to open a view, a paper, an issue, a filter or a search in it, at once. A command SHALL check its target before anything moves, and SHALL be refused when it would discard what the user typed.

#### Scenario: Screen read gives the state

- WHEN the agent reads the screen
- THEN it gets the view, the open paper with its part and pages, the filters, the search, the open issue, what is unsaved, and the text highlighted in the paper

#### Scenario: Agent opens a paper at a page

- WHEN the agent names a paper by folder or key, with a page, a section, or the supplement
- THEN the paper is shown there, and a paper already open only moves

#### Scenario: Unknown target leaves the screen alone

- WHEN the view, tag, author, year, paper, issue or supplement named does not exist
- THEN the command is refused with the reason and the screen does not change

#### Scenario: Unsaved input refuses the command

- WHEN a card edit, a ruling, or input in the Authors, Tags or Settings view is not saved and the command would close it
- THEN the command is refused, names that input and leaves it as it is, even when it was typed while the command was on its way

#### Scenario: Window used last is the one moved

- WHEN several Dashboard windows are open
- THEN the command goes to the one the user used last

#### Scenario: No open Dashboard refuses the command

- WHEN no Dashboard window is open
- THEN screen commands and Confirm requests are refused with that reason

#### Scenario: Unanswered command fails

- WHEN the window closes or gives no answer in time
- THEN the command fails with the reason and is listed as failed

### Requirement: Small edits apply at once and are announced

The agent SHALL be able to edit a card's fields and an author's details, save fetched author details, add or describe a tag, make the task of one decided issue, set the Selection, create or rename a collection, add papers to it or remove them, and open a PDF without a click. These SHALL follow the same checks as the user's own edits, SHALL be listed, and SHALL be announced in the open Dashboard.

#### Scenario: Edit is checked, listed and announced

- WHEN the agent makes such an edit
- THEN it is refused with the same reason as the user's would be, or applied, listed with its outcome, and told to every open Dashboard window

#### Scenario: Rename is not a small edit

- WHEN the agent tries to rename or merge a tag or an author through an edit
- THEN it is refused, nothing changes, and the agent is told to ask for a Confirm request

#### Scenario: PDF opens only in a viewer the user set

- WHEN the agent opens a PDF and names a viewer
- THEN only a viewer of the user's settings is accepted, never the path of a program

### Requirement: Larger actions wait for the user's click

Starting an Ingest run or a Batch, a Ruling, Mark done, a tag rename or removal, an author rename or merge, and the deletion of a collection SHALL run for an agent only after the user accepts a Confirm request that shows what will happen. An action the user could not do either SHALL be refused without a request. An accepted one SHALL run once, as the user's own action would.

#### Scenario: Request shows what will run

- WHEN the agent asks for one of these actions
- THEN the user sees the PDFs and the budget, or every task the batch would run with the OCR page cap, or the cards that change, or the issue with its draft or decision, or the collections that go

#### Scenario: Only the user's accept runs it, once

- WHEN the user accepts several times, or an agent tries to accept or reject
- THEN the action runs exactly once, and the agent's answer is refused

#### Scenario: Accept takes a deliberate click

- WHEN Enter or Space is pressed, a program sends the click, the request has only just appeared, or the user has only just come back to the window
- THEN nothing is accepted

#### Scenario: User edits the drafted Ruling

- WHEN the user changes the agent's draft and accepts
- THEN the Ruling holds the user's text, and an empty or unusable text is refused while the request goes on waiting

#### Scenario: Request that ends runs nothing

- WHEN the user rejects it, ten minutes pass, or its window closes
- THEN it ends with that reason, nothing has run, and it can no longer be accepted

#### Scenario: Changed base ends the request

- WHEN what the request showed has changed by the time the user accepts
- THEN nothing runs and the request says what changed

#### Scenario: One request at a time

- WHEN a request waits or runs
- THEN another one is refused

#### Scenario: Hidden characters cannot mislead

- WHEN a name or a text of the agent holds control, invisible or direction-changing characters
- THEN the request is refused naming the character, and such characters coming from a file are shown as their codes

#### Scenario: Agent learns the outcome

- WHEN the agent has made a request
- THEN it gets an id at once, and can ask for, or wait for, the state, the reason and the result

### Requirement: Some actions stay closed to the agent

Settings and API keys, adding or removing a PDF, deleting an author entry, digitising figures by the user's buttons, the Batch review, making the tasks of all decided issues at once and opening a paper's folder SHALL be refused to an agent. Any action that was not opened to agents on purpose SHALL be closed.

#### Scenario: Closed action is refused and listed

- WHEN an agent tries a closed action, or one nobody opened to agents
- THEN it is refused with the reason, nothing changes, and the refusal is listed

#### Scenario: Agent's scan removes no PDF

- WHEN the agent scans for PDFs
- THEN no old upload is moved to the Recycle Bin, as the user's own scan would do

### Requirement: The user can follow and pause the agent

The Dashboard SHALL always show whether an agent used it in the last five minutes, and SHALL offer Pause, Resume and the list of the agent's last 50 actions. While paused, every request of the agent to the Dashboard SHALL be refused, reads included.

#### Scenario: Paused agent is refused

- WHEN the user has paused the link
- THEN each request of the agent to the Dashboard is refused with that reason, and the user's own work goes on

#### Scenario: Only the user pauses and resumes

- WHEN an agent tries to pause or resume
- THEN it is refused and the state does not change

#### Scenario: Pause ends what waits

- WHEN the user pauses while a screen command or a Confirm request waits
- THEN it ends with that reason, and the Confirm request runs nothing

#### Scenario: Accepted action still finishes

- WHEN the user pauses while a request already accepted runs
- THEN the action finishes and its outcome is kept

#### Scenario: Activity lists actions and refusals

- WHEN the agent moves or reads the screen, edits, asks for a click or is refused
- THEN the list shows it first, with its time, outcome and reason, and plain reads of the base are not listed

#### Scenario: Agent in use is shown

- WHEN an agent has made a request in the last five minutes
- THEN the Dashboard shows it as connected, and no longer once that time has passed

#### Scenario: Restart clears pause and list

- WHEN the Dashboard is started again
- THEN the link is not paused and the list is empty

### Requirement: The agent reads and opens collections

The agent SHALL be able to list the collections with their papers, and to open one in the Dashboard.

#### Scenario: Collections are listed with their papers

- WHEN the agent asks for the collections
- THEN it gets each one's id, name, parent, kind, filters and papers

#### Scenario: Agent opens a collection

- WHEN the agent opens a collection
- THEN the Library shows it, and the screen read names it, while an unknown collection is refused and nothing moves

#### Scenario: Agent edits a collection

- WHEN the agent creates or renames a collection, or adds or removes papers
- THEN it applies at once under the user's own checks, is listed, and is announced in every open Dashboard window
