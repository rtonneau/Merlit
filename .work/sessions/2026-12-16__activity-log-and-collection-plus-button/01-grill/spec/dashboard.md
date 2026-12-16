## ADDED Requirements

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

## MODIFIED Requirements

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
