## ADDED Requirements

### Requirement: The window has a menu bar

The App window SHALL have a native menu bar with the File, Edit, View, Tools and Help menus, and a command chosen there SHALL do the same as the matching control of the Dashboard.

#### Scenario: Menu command acts on the Dashboard

- WHEN the user chooses a view, Add papers, Settings, Find in library, a theme or a Tools command in the menu
- THEN the Dashboard in the window does it as its own control would

#### Scenario: Shortcut runs once

- WHEN the user presses the shortcut of a menu command, with the keyboard in the page or not
- THEN the command runs exactly once

#### Scenario: Unsaved input is kept from a menu command

- WHEN a menu command would leave or reload a view that holds unsaved input
- THEN the user is asked first, and cancelling keeps the view and the input

#### Scenario: Zoom is remembered

- WHEN the user changes the zoom and starts Merlit again
- THEN the window has the last zoom

#### Scenario: Bug report opens on GitHub

- WHEN the user chooses Report a bug
- THEN the default browser opens a new GitHub issue form with the Merlit version and the operating system filled in, and nothing that names the user, the library or a paper

### Requirement: A status bar replaces the header

The App window SHALL show the Data root, the open Issues, the queued Tasks and the Dashboard link in a bar at the bottom, and SHALL NOT show the header of the browser version.

#### Scenario: Counts stay visible

- WHEN an Issue is open or a Task is queued
- THEN the status bar shows the counts, marks an open error Issue in red, and a click opens that view

#### Scenario: Browser keeps its header

- WHEN the Dashboard is open in a browser
- THEN it has its header with the tabs, and no status bar

### Requirement: The library can be changed from the window

Open library folder SHALL restart Merlit on the folder the user chooses, after the questions of a close.

#### Scenario: Merlit reopens on the chosen library

- WHEN the user chooses another library folder and no question of the close is cancelled
- THEN the folder is set in the User config and Merlit opens again on it

#### Scenario: Cancel keeps the library

- WHEN the user cancels the folder window or a question of the close
- THEN the window, the input and the setting stay as they were

#### Scenario: Fixed library cannot be changed

- WHEN the Data root comes from `--data` or `MERLIT_DATA`, or the window shows a Dashboard that another process serves
- THEN the change is refused with the reason and nothing is written

## MODIFIED Requirements

### Requirement: Closing the window is safe

Closing the App window SHALL end Merlit and the server it started. It SHALL first tell the user about work that is running, and ask before discarding what the user typed.

#### Scenario: Idle app closes at once

- WHEN the user closes the window with no Batch, Ingest run or Maintenance command active and nothing unsaved
- THEN the window and its server end without a question

#### Scenario: Running work is announced

- WHEN the user closes the window while a Batch or an Ingest run is active
- THEN a message says that the run continues without the window, and the user can go on closing or cancel

#### Scenario: Running maintenance is announced

- WHEN the user closes the window while a Maintenance command of its own server runs
- THEN a message says that the command will stop, and the user can go on closing or cancel

#### Scenario: Unsaved input is asked about

- WHEN the user closes the window with unsaved input in the Dashboard
- THEN the user is asked first, and cancelling keeps the window and the input
