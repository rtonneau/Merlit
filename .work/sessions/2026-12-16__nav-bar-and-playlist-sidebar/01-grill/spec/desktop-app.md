## REMOVED Requirements

### Requirement: A status bar replaces the header

**Reason:** The App window gets a nav bar at the top again; the status bar stays and is covered by the added requirement.

## ADDED Requirements

### Requirement: The window has a nav bar and a status bar

The App window SHALL show the nav bar of the Dashboard below the menu bar, and the Data root, the open Issues, the queued Tasks and the Dashboard link in a status bar at the bottom.

#### Scenario: Status bar keeps the counts

- WHEN an Issue is open or a Task is queued
- THEN the status bar shows the counts, marks an open error Issue in red, and a click opens that view

#### Scenario: Browser shows the counts in the nav bar

- WHEN the Dashboard is open in a browser
- THEN its nav bar also shows the Data root, the counts and the Dashboard link, and there is no status bar
