# Desktop App

## Purpose

Merlit as a standalone app: the Dashboard in its own native window (the App window), started from an icon or with `merlit app`, on Windows and macOS. What the user does in the Dashboard is in `dashboard`; the app icon is in `installation`.

## Requirements

### Requirement: The Dashboard opens in its own window

`merlit app` SHALL show the Dashboard in a native window, with no browser and no other program to start. `merlit dashboard` SHALL go on serving it to a browser.

#### Scenario: App opens the Dashboard

- WHEN the user starts Merlit from its icon or with `merlit app`
- THEN the Dashboard of the library folder shows in a window of its own with the Merlit icon

#### Scenario: Icon start shows no terminal

- WHEN the user starts Merlit from its icon on Windows
- THEN no console window stays open beside the app

#### Scenario: Window comes back where it was

- WHEN the user starts Merlit again after moving or resizing its window
- THEN the window has its last size and position, or a visible one when that place is off every screen

#### Scenario: Agents reach the app

- WHEN the app runs and an agent calls a tool of the Dashboard
- THEN the tool works on the App window as on a browser tab

#### Scenario: System without a window is told

- WHEN `merlit app` runs on a system other than Windows and macOS
- THEN it fails and names `merlit dashboard`

### Requirement: One window at a time

Merlit SHALL keep one App window, and SHALL NOT start a second server on a library that is already served.

#### Scenario: Second start brings the window forward

- WHEN the user starts Merlit while its window is open
- THEN that window comes to the front and no other opens

#### Scenario: Running browser version is joined

- WHEN `merlit dashboard` already serves the same library
- THEN the App window shows that Dashboard, and closing the window leaves it running

### Requirement: Closing the window is safe

Closing the App window SHALL end Merlit and the server it started. It SHALL first tell the user about work that is running, and ask before discarding what the user typed.

#### Scenario: Idle app closes at once

- WHEN the user closes the window with no Batch or Ingest run active and nothing unsaved
- THEN the window and its server end without a question

#### Scenario: Running work is announced

- WHEN the user closes the window while a Batch or an Ingest run is active
- THEN a message says that the run continues without the window, and the user can go on closing or cancel

#### Scenario: Unsaved input is asked about

- WHEN the user closes the window with unsaved input in the Dashboard
- THEN the user is asked first, and cancelling keeps the window and the input

### Requirement: Start problems are explained

When the app cannot show the Dashboard, it SHALL say why in a window, since an icon start has no terminal.

#### Scenario: No library folder asks for one

- WHEN the app starts and no library folder is set
- THEN the folder window of `merlit setup` opens, the app goes on with the folder chosen, and a cancel ends it

#### Scenario: Port in use is explained

- WHEN the port is held by another program, or by a Dashboard on another library
- THEN a message says so and the app ends

#### Scenario: Missing webview is explained

- WHEN the system webview is not installed
- THEN a message says how to install it and names `merlit dashboard`

### Requirement: Links leave the window

The App window SHALL show the Dashboard only.

#### Scenario: External link opens in the browser

- WHEN the user follows a link to another site
- THEN it opens in the default browser and the App window stays on the Dashboard
