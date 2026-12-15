---
bump: minor
floor: minor
---
- Merlit is now an app on Windows and macOS: `merlit app`, or the Merlit icon, opens the Dashboard in its own window, with no browser and no terminal. `merlit dashboard` still serves it to a browser.
- There is one app window: starting Merlit again brings it to the front. It remembers its size and position, and opens links to other sites in your browser. If `merlit dashboard` already serves the same library, the window shows that Dashboard.
- Closing the window ends Merlit. It asks first when you typed something that is not saved, or when a Batch or an Ingest run is active (the run continues without the window).
- The MSI adds Merlit to the Start menu. For the other installs, `merlit setup` makes the icon: a Start menu entry on Windows, `~/Applications/Merlit.app` on macOS. After upgrading one of those, run `merlit setup` once to get it.
- On Windows the app window needs the Microsoft Edge WebView2 Runtime, which Windows 11 has; a message says so when it is missing.
- When Merlit is not running, the agents' tools now say to start it with `merlit app` or `merlit dashboard`.
