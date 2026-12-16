## ADDED Requirements

### Requirement: Views are reached from the nav bar

The Dashboard SHALL show a bar at the top, in the App window and in a browser, with the Merlit logo, a tab for each view, Add papers and Settings.

#### Scenario: Logo leads back to the Library

- WHEN the user clicks the logo in any view or paper
- THEN the full Library shows, with no paper, filter or collection open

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
