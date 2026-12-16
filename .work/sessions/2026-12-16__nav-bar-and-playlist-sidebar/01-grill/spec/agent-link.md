## ADDED Requirements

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

## MODIFIED Requirements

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
