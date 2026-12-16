---
bump: minor
floor: minor
---
- New Log view (its tab, or View > Log): what was asked of Merlit, by you or an agent, when, and whether it was done, refused or failed, with the reason. It also shows errors, such as a failed read or a server that cannot be reached, and when a Maintenance command, a Batch or an Ingest run ended. The tab counts new errors in red.
- In the Log, "Show details" adds every button pressed and box opened or cancelled. "Errors only", a search and "Copy" help with a bug report.
- The Log is a file in this machine's state folder and survives a restart (the newest 1,000 actions and errors, and the newest 1,000 details). It never holds an API key, a search text or what you type in a box, except a name that was saved or that a refusal quotes. Agents cannot read it.
- The "+" of Collections opens a clearly visible name box with Add and Cancel. A typed name is no longer lost when you click elsewhere or when it is refused.
- "Add papers" closes its panel on a second click, and the Library tab, the Merlit logo and the side bar close it too. The panel no longer opens by itself while an Ingest run is live: a badge shows the progress.
