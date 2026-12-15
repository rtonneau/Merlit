# Implementation Plan

**Session:** replace-dashboard
**Date:** 2026-12-15T16:32:17.064Z

## Strategy

Open the window first, since it carries the technical risk (no console window from one binary, the webview itself). Then make starting and closing behave, and last put the icons on machines. The server and the front end change as little as possible: the window is one more client of the local server.

## Tickets Overview

- **Ticket 1:** `merlit app` opens the Dashboard in a native window, with no console when started from an icon.
- **Ticket 2:** The window remembers its place, sends external links to the browser, and takes PDF drops and agent commands.
- **Ticket 3:** One window at a time, joining a running Dashboard, and start problems explained in a window.
- **Ticket 4:** Closing is safe: running work is announced and unsaved input is asked about.
- **Ticket 5:** `merlit setup` creates the app icon on Windows and macOS.
- **Ticket 6:** The MSI adds the Start menu entry; the guides and the agents' start hint name the app; the full CI passes on Windows and macOS.

## Sequencing Rationale

Ticket 1 proves or refutes the one-binary approach before anything depends on it. Tickets 2 to 4 need the window. Tickets 5 and 6 hand users an icon, so they come once starting and closing are right; 6 needs the rule of 5 that setup skips a copy installed by the MSI.

## Risks & Mitigation

- **Risk:** a console binary started from an icon shows a console → **Mitigation:** tested first in ticket 1; if a console stays, or the flash looks bad, stop and ask the user about a second launcher `.exe`.
- **Risk:** the macOS window cannot be tried on this machine → **Mitigation:** pull requests are only tested on Windows, so ticket 6 runs `full.yml` on the branch, which builds and tests macOS; the pull request lists the manual checks for someone with a Mac, to do before a release.
- **Risk:** WebView2 writes its data beside the executable by default, which fails in `Program Files` → **Mitigation:** its data folder is set in the Merlit state folder.
- **Risk:** an app started from the macOS Finder has a short `PATH`, so `claude` and `merlit` are not found → **Mitigation:** `Merlit.app` starts through the user's login shell, and the app's default launchers use its own executable.

## Assumptions

- `wry` and `tao` are dependencies for Windows and macOS only, so Linux builds pull in no GTK.
- WebView2 is present on Windows 11; its absence is handled with a message.
- The `consoleAllocationPolicy` manifest setting needs Windows 11 24H2; older versions hide the console right after the start.
