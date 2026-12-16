# Dashboard

## Purpose

The Dashboard is the application in which the user reads and looks after the base. This spec lists what the user can see and do there, and the rules that keep the base and the user's input safe, whatever the application is built with. The effects of an action are specified where they belong: Rulings and Mark done in `issues-and-rulings`, author edits in `authors`, batches and Change sets in `task-batches`, the scan and the Ingest run in `ingest-runs`, digitisation in `figure-digitisation`, ranking in `search`, keys and the Crossref pool in `external-services`. What an agent may do in it is in `agent-link`.

## Requirements

### Requirement: The Library lists and finds papers

The Dashboard SHALL list every paper that has a card, with its key, year, added date, title and tags. It SHALL filter the list by tag, author, year and typed text together, sort it, and search the full text.

#### Scenario: Every card is listed

- WHEN the user opens the Library
- THEN each paper with a card is in the list

#### Scenario: Unreadable card is reported

- WHEN a card cannot be read
- THEN the other papers are listed, and the folder is named with the reason

#### Scenario: Filters combine

- WHEN the user sets a tag, an author, a year and a text
- THEN only the papers that match them all are shown, with their number, the text being looked for in the key, title, folder, tags and authors

#### Scenario: List can be sorted

- WHEN the user sorts by key, year, added date or title, and again by the same
- THEN the order is ascending, then descending, and papers without a year or a date come last

#### Scenario: Text search lists passages

- WHEN the user searches the full text
- THEN each hit shows its paper, its kind, its page and the original text around the match, with the total

#### Scenario: Result opens its paper at the page

- WHEN the user picks a text hit or a passage found by meaning
- THEN its paper opens at that page, in the supplement for a hit of the supplement

#### Scenario: Tag or author filters the Library

- WHEN the user picks a tag or an author shown with a paper, or an author of the author list
- THEN the Library shows the papers of that tag or author only, other filters cleared

### Requirement: A paper is read beside its PDF

The Dashboard SHALL show a paper's card, its whole text with mathematics, figures and page marks, and its bibliography, each together with the PDF, for the main paper and its supplement.

#### Scenario: Card, text and PDF are shown

- WHEN the user opens a paper
- THEN its card, the whole text with its images, and the original PDF can be read

#### Scenario: Text and PDF move together

- WHEN keeping them together is on, as it is at first, and the user moves in the text or in the PDF
- THEN the other goes to the same page, and when it is off either can be brought to the other's page

#### Scenario: Supplement is chosen

- WHEN the paper has a supplement
- THEN the user can read its text and its PDF instead of the main ones

#### Scenario: Missing PDF or text is said

- WHEN the paper has no PDF, no such text or no such page
- THEN the user is told, and no file outside the paper is ever shown

#### Scenario: Bibliography links the base to itself

- WHEN an entry of the bibliography is a paper of the base, or a paper of the base cites this one
- THEN both are listed and lead to the other paper

#### Scenario: PDF opens in a chosen viewer

- WHEN the user opens the PDF in PdfCraft, the system's viewer or a viewer of the settings
- THEN that program opens the main or supplement PDF and is offered first the next time

#### Scenario: Viewer that is not set is refused

- WHEN the viewer is unknown or its program is not set
- THEN nothing starts and the user is told what to set

#### Scenario: Paper's folder opens

- WHEN the user asks for the paper's folder
- THEN the system's file manager shows it

### Requirement: A card's details are edited in place

The user SHALL be able to edit the details of a card, all but its key, choosing tags from the tag list. A save SHALL change only the edited fields, be checked as `merlit check` does, rebuild the index and the bibliography, and leave everything as it was when it cannot finish.

#### Scenario: Bad values are refused by field

- WHEN a value is not valid, a tag is not in the list, or the key is changed
- THEN each bad field is named with its reason and nothing is written

#### Scenario: Save changes only the edited fields

- WHEN the user saves
- THEN only the lines of the edited fields change, comments and line endings kept, and the index and the bibliography hold the new values

#### Scenario: Author change updates the database

- WHEN the user changes the authors of a card
- THEN the records database is rebuilt too, and other edits leave it alone

#### Scenario: Primary tag comes first

- WHEN the user ticks, unticks or promotes a tag
- THEN the Primary tag stays first and the others follow in order, and unticking it promotes the next one

#### Scenario: Key that no longer fits is warned about

- WHEN the year or the first author no longer agrees with the key
- THEN the save goes through with a warning and the key is kept

#### Scenario: Failed save puts the card back

- WHEN a rebuild fails after the card was written
- THEN the card and the rebuilt files are as before and the user is told

### Requirement: Figures are followed from tag to verified

The Dashboard SHALL show a paper's Figure list with each figure's image and how far it has come, and SHALL let the user digitise a figure in digiplot, import the result and mark it verified.

#### Scenario: Each figure shows its state

- WHEN the paper has a Figure list
- THEN each figure or panel reads tagged, ready to import, digitised or verified

#### Scenario: Paper not screened is said

- WHEN the paper has no Figure list
- THEN it reads as not screened, and a list that is invalid is reported with the reason

#### Scenario: digiplot opens on the paper's figures

- WHEN the user opens a figure in digiplot
- THEN digiplot starts on the paper's Working project, or nothing starts and the user is told when the settings name no digiplot program

#### Scenario: Figure is imported, compared, then verified

- WHEN the user imports a ready figure
- THEN it reads digitised but not verified, its Overlay is shown to compare with the PDF page, and the user can then mark it verified

#### Scenario: Refused import says why

- WHEN the figure cannot be imported
- THEN the user sees the reason and no file changes

### Requirement: Issues are ruled on beside their source

The Dashboard SHALL list the issues by status and show an issue with the passage and the PDF page it cites. The user SHALL be able to save a Ruling on an open issue, and to make the task of a decided one or mark it done.

#### Scenario: Issue is shown with its passage

- WHEN the user opens an issue
- THEN its text, status and paper are shown with the passage and the page it cites

#### Scenario: Ruling is saved from the issue

- WHEN the user saves a Ruling on an open issue
- THEN the issue reads decided with that Ruling, and an empty one is refused

#### Scenario: Decided issue offers its next steps

- WHEN the issue is decided
- THEN the user can make its task, unless it has one, or mark it done, and no other issue offers this

#### Scenario: Made task joins the Selection

- WHEN the user makes the task of an issue
- THEN the outcome is shown, with the reason if it was skipped, the issue names the task and its status, and the task is selected

### Requirement: Batches are started and reviewed

The user SHALL be able to select tasks, start a Batch of them with a cap on OCR pages, follow its log, and review each Change set file by file before accepting or rejecting it. A start that could not run SHALL be refused, with nothing changed and the Selection kept.

#### Scenario: Selection is kept

- WHEN the user selects tasks
- THEN the Selection is still there later, and a name that is no task is refused

#### Scenario: Tasks are made from all decided issues

- WHEN the user asks for the tasks of the decided issues
- THEN each outcome is listed, the new and the existing tasks are selected, and no batch starts

#### Scenario: Start queues and launches the Selection

- WHEN the user starts the Selection with an OCR page cap
- THEN the selected tasks become queued, the Batch starts with that cap, the Selection is emptied, and the log can be followed

#### Scenario: Start that cannot run is refused

- WHEN nothing is selected, a selected task is running, the last Batch still runs, or a Batch of the day still exists
- THEN nothing starts, no task changes and the user is told why

#### Scenario: Launch that fails is undone

- WHEN the Batch cannot be launched
- THEN the tasks get back the status they had and the Selection is kept

#### Scenario: Other build of merlit is refused

- WHEN the installed `merlit` that would run the Batch is missing or is another build than the Dashboard
- THEN the start is refused before anything is written, with how to install the right one

#### Scenario: Batch outlives the Dashboard

- WHEN the Dashboard is closed or killed while a Batch runs
- THEN the Batch goes on

#### Scenario: Change set is reviewed by file

- WHEN a Batch has left Change sets
- THEN each task shows its status and note, and each file its kind, its size and the lines that went and came, or that it cannot be shown as text

#### Scenario: Change sets are accepted or rejected

- WHEN the user accepts or rejects one task or the whole batch
- THEN it is done and said, or refused naming the files that changed meanwhile

### Requirement: Papers are added and converted

The user SHALL be able to add PDFs as new papers or as a paper's supplement, choose which to convert with the cost in sight, follow the Ingest run, and remove a PDF not converted yet. A removed PDF SHALL go to the Recycle Bin.

#### Scenario: PDFs are added without overwriting

- WHEN the user adds PDFs
- THEN each is saved under a clean name as a new paper or the chosen paper's supplement, and one that is no PDF, has a name already taken or names no paper is refused

#### Scenario: Cost is shown before converting

- WHEN the user ticks PDFs to convert
- THEN the pages, the estimated OCR cost and the most the agents may spend are shown before the run starts

#### Scenario: Ingest run is followed

- WHEN an Ingest run has started
- THEN the state of each PDF and the log are shown, and a PDF left unfinished by a run that stopped reads interrupted

#### Scenario: Removed PDF goes to the Recycle Bin

- WHEN the user removes a PDF that is not converted
- THEN it is moved to the Recycle Bin, and a PDF of the live Ingest run, or any other file, is refused

#### Scenario: Old uploads are cleared

- WHEN the user scans and a PDF added through the Dashboard has waited over 30 days
- THEN it goes to the Recycle Bin and is named, and a PDF copied in by hand is never removed

### Requirement: The tag list is maintained

The user SHALL be able to add, describe, rename and remove tags, each shown with its description and the cards that use it. A rename or removal SHALL rewrite every card that uses the tag, and no edit SHALL leave a base that `merlit check` rejects.

#### Scenario: Tags are listed with their cards

- WHEN the user opens the tag list
- THEN the tags are in the order of the file, each with its description and its cards

#### Scenario: Tag is added or described

- WHEN the user adds a tag or changes a description
- THEN the list changes, a new tag coming last, and no card does

#### Scenario: Bad tag is refused

- WHEN a name is not lower-case words joined by hyphens or is already taken, or a description is not one line
- THEN the edit is refused and the list is unchanged

#### Scenario: Rename reaches every card

- WHEN the user renames a tag
- THEN it keeps its place in the list, only the tag line of each card that uses it changes, and the check still passes

#### Scenario: Removal reaches every card

- WHEN the user removes a tag
- THEN it leaves the list and each card that used it

#### Scenario: Removal that breaks the base is refused

- WHEN a card would be left with no tag, or the list would be empty
- THEN the removal is refused, with the cards concerned, and nothing is written

#### Scenario: Unreadable tag list is never overwritten

- WHEN the tag file cannot be read or holds a bad entry
- THEN every tag edit is refused and the file is unchanged

#### Scenario: Failed tag edit is undone

- WHEN a rebuild fails after a tag edit
- THEN the list, the cards, the index and the bibliography are as before

### Requirement: Authors are browsed and edited

The Dashboard SHALL list the authors with their details and papers, let the user edit, rename, merge or delete an entry, and show fetched details for review before any is written.

#### Scenario: Author list leads to the papers

- WHEN the user filters or sorts the authors and picks one
- THEN its details and papers are shown and each paper opens

#### Scenario: Fetched details are reviewed first

- WHEN the user fetches details for one author or for all
- THEN each proposal is shown with the current value, its source and its paper, with the conflicts and errors, and only the ticked ones are written when the user accepts

### Requirement: The base is searched by meaning

The user SHALL be able to search by meaning, with or without word matching and reranking, and to list the papers related to one.

#### Scenario: Papers are shown with their passages

- WHEN the user searches by meaning
- THEN the papers are ranked, each with at most three passages that give their page, main text or supplement, and similarity

#### Scenario: Word matching and reranking can be turned off

- WHEN the user turns either off
- THEN the search runs without it

#### Scenario: Related papers are listed

- WHEN the user asks for the papers related to one
- THEN the nearest are listed with their similarity, and an unknown paper is refused

#### Scenario: Missing vectors say what to run

- WHEN a large base has no vectors on this machine yet
- THEN the search is refused with the command that builds them

### Requirement: Settings are edited and checked

The user SHALL be able to see and change the machine's settings, the Data root, the API keys and the Contact e-mail. A value that cannot work SHALL be refused, naming its field, with nothing written.

#### Scenario: Bad setting is refused

- WHEN a program is not a file, a viewer has no name or a taken one, the theme is unknown, or the budget or an address is not valid
- THEN nothing is written and the field is named

#### Scenario: Save keeps what it does not show

- WHEN the user saves the settings
- THEN the Contact e-mail and the viewer used last, which are set elsewhere, are kept

#### Scenario: Data root changes at the next start

- WHEN the user names another folder as Data root
- THEN it is used from the next start of the Dashboard, and a path that is no folder is refused

#### Scenario: Keys are set but never shown

- WHEN the user sets, replaces or clears an API key
- THEN only whether it is set and where it comes from is shown, never its value, not even in an error

#### Scenario: Services can be tested

- WHEN the user tests the connection
- THEN the Crossref pool that answered and whether OpenAlex accepts the key are reported

#### Scenario: Theme is applied

- WHEN the user chooses the light, the dark or the system's theme
- THEN the Dashboard follows it now and at the next start, and PDF pages stay as printed

### Requirement: Removals ask first

The Dashboard SHALL ask for confirmation, saying what goes, before it removes a PDF, a tag, an author entry, an API key or the Contact e-mail.

#### Scenario: Removing a PDF asks first

- WHEN the user removes a PDF not converted yet
- THEN the Dashboard names it, says it is the only copy, and does nothing unless the user confirms

#### Scenario: Removing a tag shows its cards first

- WHEN the user removes a tag
- THEN the cards that will change are listed and the user confirms or cancels

#### Scenario: Removing an author entry, a key or the e-mail asks first

- WHEN the user deletes an author entry that no card uses, or clears an API key or the Contact e-mail
- THEN it is removed only when the user confirms

### Requirement: Nothing is edited or started under a live run

Edits of cards, tags and authors SHALL be refused while an Ingest run is live. An Ingest run and a Batch SHALL NOT be started while the other, or a run that holds the Data root lock, is live.

#### Scenario: Card or tag edit during an Ingest run is refused

- WHEN an Ingest run is live and the user saves a card or a tag edit
- THEN the save is refused with that reason and nothing is written

#### Scenario: Live Batch refuses an Ingest run

- WHEN a Batch started from the Dashboard is live and the user starts an Ingest run
- THEN it is refused

#### Scenario: Live Ingest run refuses a Batch

- WHEN an Ingest run started from the Dashboard is live and the user starts a Batch
- THEN it is refused and the Selection is kept

#### Scenario: Locked Data root is shown and refuses a start

- WHEN another desktop holds the Data root lock
- THEN its machine and kind of run are shown, and starting a Batch or an Ingest run is refused naming them

### Requirement: The Dashboard stays current without losing input

The Dashboard SHALL follow changes of the base while it runs. Loading the base again SHALL NOT discard what the user typed, a save SHALL NOT put back an old value of a field the user did not touch, and saves SHALL be applied one after the other.

#### Scenario: Search follows the files

- WHEN a card, a text or a note is changed, added or removed while the Dashboard runs
- THEN the next text search finds the new state without a restart

#### Scenario: Waiting work is counted

- WHEN issues are open or tasks are queued
- THEN their numbers are always in sight and kept current, and an open issue of severity error stands out

#### Scenario: Change by an agent is loaded

- WHEN an agent has changed something shown on screen
- THEN what shows it is loaded again by itself, and the rest of the screen is left alone

#### Scenario: Unsaved input survives a change of the base

- WHEN an agent changes what a view with unsaved input shows, even when the input is typed while the new data loads
- THEN the input is left as it is, the view is said to be out of date with the reason, and it is loaded again once the input is saved or cancelled

#### Scenario: Untouched fields follow the base

- WHEN the author or the tag list being edited is loaded again after a change
- THEN the fields the user did not touch show the new values and the typed ones stay

#### Scenario: Refused save keeps what was typed

- WHEN a save is refused or fails
- THEN the user's input is still there to correct

#### Scenario: Saves are applied one after the other

- WHEN two edits are saved at the same time
- THEN the second is applied to the result of the first, and neither is lost

### Requirement: The base is maintained from a view

The Maintenance view SHALL run the check of the base, the rebuild of the generated files, the update of the Vector cache and the update of the template files, one at a time, and SHALL show the progress and the last result of each.

#### Scenario: Check lists its problems

- WHEN the user runs the check
- THEN its errors and warnings are listed, and an error of a paper links to that paper

#### Scenario: Rebuild reports each file

- WHEN the user runs the rebuild
- THEN the index, the bibliography and the records database are built, and a failure is shown with its reason

#### Scenario: Vectors and templates ask first

- WHEN the user starts the update of the Vector cache or of the template files
- THEN the user is asked first, with what it does, and cancelling runs nothing

#### Scenario: Run goes on while the user works elsewhere

- WHEN the user leaves the Maintenance view during a command
- THEN the command goes on, and the view shows its state or result on return

#### Scenario: Second command is refused

- WHEN a Maintenance command is started while another runs
- THEN it is refused, naming the one that runs

#### Scenario: Writing command waits for a live run

- WHEN a Batch or an Ingest run is live and the user starts a Maintenance command other than the check
- THEN it is refused with the reason and nothing is written

#### Scenario: Agent cannot start maintenance

- WHEN an agent asks for a Maintenance command over the Dashboard link
- THEN it is refused and listed

### Requirement: Views are reached from the nav bar

The Dashboard SHALL show a bar at the top, in the App window and in a browser, with the Merlit logo, a tab for each view, Add papers and Settings.

#### Scenario: Logo leads back to the Library

- WHEN the user clicks the logo in any view or paper
- THEN the full Library shows, with no paper, filter, collection or Add papers panel open

#### Scenario: Tab opens its view

- WHEN the user clicks a tab
- THEN that view opens and its tab is marked

#### Scenario: Unsaved input is kept from the nav bar

- WHEN the logo or a tab would leave a view or paper that holds unsaved input
- THEN the user is asked first, and cancelling keeps the view and the input

### Requirement: The side bar shows the collections

The Dashboard SHALL show a side bar at the left of every view with All papers, Recently added, Not in a collection and the tree of collections, each with its number of papers.

#### Scenario: Entry opens the Library on its papers

- WHEN the user clicks an entry of the side bar in any view
- THEN the Library shows the papers of that entry only, and the entry is marked

#### Scenario: Recently added lists the last 30 days

- WHEN the user opens Recently added
- THEN the papers added in the last 30 days are shown, newest first

#### Scenario: Papers in no collection are found

- WHEN the user opens Not in a collection
- THEN the papers that no hand-picked collection holds are shown

#### Scenario: Fixed entries can be hidden

- WHEN the user switches a fixed entry off in Settings
- THEN the side bar no longer shows it

#### Scenario: Collapsed side bar stays collapsed

- WHEN the user collapses the side bar and opens the Dashboard again
- THEN it is still collapsed, and one click shows it

### Requirement: Papers are grouped in collections

The user SHALL be able to create, rename, nest, reorder and delete collections, and to add papers to a hand-picked collection and remove them. A collection SHALL refer to papers only: no edit of a collection changes or deletes a paper.

#### Scenario: Papers are added from the list

- WHEN the user drags rows onto a hand-picked collection, or adds the ticked rows or a right-clicked row to it
- THEN those papers are in the collection, once each, and stay in their other collections

#### Scenario: Paper view shows and changes its collections

- WHEN the user opens the collections button of a paper
- THEN it shows which hand-picked collections hold the paper, and the user can add or remove it there

#### Scenario: Parent shows the papers of its children

- WHEN the user opens a collection that contains others
- THEN its own papers and those of every collection inside it are shown, once each

#### Scenario: Paper of a child is removed in the child

- WHEN the user asks to remove a paper from a collection that shows it only through one inside it
- THEN nothing is removed and the collection that holds it is named

#### Scenario: Collection moves with its children

- WHEN the user drags a collection into a hand-picked one or to another place
- THEN it moves there with everything inside it, and a move into itself or into a smart collection is refused

#### Scenario: Deleting asks and keeps the papers

- WHEN the user deletes a collection
- THEN a question names how many collections inside go too, and after it they are gone and every paper is still in the Library

#### Scenario: Open collection limits the search

- WHEN a collection is open and the user filters or searches the full text
- THEN only papers of that collection are found

#### Scenario: Collections change under a live run

- WHEN the user edits a collection while an Ingest run or a Batch is active
- THEN the edit is saved

#### Scenario: Collections file is never lost

- WHEN the collections file cannot be read, or a save fails
- THEN the reason is shown and the file stays as it was

### Requirement: Smart collections follow the base

The user SHALL be able to save the Library's filters as a smart collection, which SHALL show every paper that matches all of them at any time.

#### Scenario: Filters become a smart collection

- WHEN the user sets filters and saves them as a smart collection
- THEN it shows the papers that match all of them, and a paper that matches later appears without an edit

#### Scenario: Smart collection narrows its parent

- WHEN a smart collection is inside a hand-picked one
- THEN it shows only the matching papers of that collection

#### Scenario: Papers are not added by hand

- WHEN the user or an agent tries to add a paper or a collection to a smart collection
- THEN it is refused with the reason

#### Scenario: Rename reaches the saved filters

- WHEN a tag or an author that a smart collection uses is renamed
- THEN its filter uses the new name

#### Scenario: Removed tag is said

- WHEN the tag of a smart collection is no longer in the tag list
- THEN the collection stays and says that the tag no longer exists

### Requirement: A collection is named in a visible box

The Dashboard SHALL ask for the name of a new or renamed collection in a visible box of the side bar with a button that saves and one that cancels, and SHALL NOT drop a typed name unless the user cancels.

#### Scenario: New collection asks for its name

- WHEN the user presses the button that adds a collection
- THEN a box with a border and a hint opens with the keyboard in it, and Enter or its Add button creates the collection

#### Scenario: Typed name survives a click elsewhere

- WHEN the user has typed a name and clicks elsewhere
- THEN the box stays open with the name, and nothing is created

#### Scenario: Empty box closes

- WHEN the user clicks elsewhere with nothing typed, presses Escape or cancels
- THEN the box closes and nothing is created

#### Scenario: Refused name stays in the box

- WHEN the name is refused
- THEN the reason is shown and the box keeps the name

### Requirement: The Add papers panel closes as it opens

The Dashboard SHALL open the Add papers panel from its control and close it from the same control, keeping what was ticked in it.

#### Scenario: Second click closes the panel

- WHEN the panel is open in the Library and the user chooses Add papers again
- THEN the panel closes, and what was ticked is still ticked when it opens again

#### Scenario: Going to the Library closes the panel

- WHEN the panel is open and the user clicks the Library tab, the logo or an entry of the side bar
- THEN the panel is closed

#### Scenario: Add papers opens from elsewhere

- WHEN another view or a paper is on screen and the user chooses Add papers
- THEN the Library shows with the panel open

#### Scenario: Closed panel stops nothing

- WHEN the panel is closed during an upload or an Ingest run
- THEN the upload or the run goes on

### Requirement: The Log shows what was done and how it went

The Dashboard SHALL keep a Log of the actions asked of it and of the errors, and show it in a Log view, newest first, each entry with its time, who asked, its result and the reason of a failure.

#### Scenario: Action is logged with its result

- WHEN the user or an agent makes a change or starts something
- THEN the Log names the action, says whether the user or an agent asked, and whether it was done, refused or failed, with the reason

#### Scenario: Run is logged at both ends

- WHEN a Maintenance command, a Batch or an Ingest run starts, and ends while the Dashboard runs
- THEN the Log has an entry that it started and one that says how it ended

#### Scenario: Error is logged

- WHEN a request fails, the page has a script error or the server cannot be reached
- THEN the Log has an error entry with the message, and an error that repeats is one entry with its count

#### Scenario: Details show a button that sends nothing

- WHEN the user presses a button, or opens or cancels a box, and switches the details on
- THEN the Log shows the button by its label and the box, and without the details these entries are hidden

#### Scenario: Log is narrowed and copied

- WHEN the user shows the errors only or types a text, and copies
- THEN only the matching entries are shown, and those are copied as text

#### Scenario: New errors are counted on the tab

- WHEN errors were logged since the Log view was last opened
- THEN its tab shows their number in red, and opening the view clears it

#### Scenario: Log survives a restart

- WHEN the Dashboard is started again
- THEN the Log still shows the earlier entries, up to the newest 1,000 actions and errors and the newest 1,000 details

#### Scenario: Log keeps secrets and input out

- WHEN the user sets an API key, searches, or types in a box
- THEN the Log never holds the key, the search text or the typed text, except a name that the reason of a refusal quotes or that a saved item now bears

#### Scenario: Log that cannot be written stops nothing

- WHEN the file of the Log cannot be written
- THEN the action is done and answered as without it

#### Scenario: Agent cannot read or write the Log

- WHEN an agent asks for the Log or sends an entry
- THEN it is refused
