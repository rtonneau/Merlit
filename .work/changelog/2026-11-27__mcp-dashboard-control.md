---
bump: minor
floor: minor
---
- Dashboard link: an agent can now see and move your open Dashboard tab, and search and read the base, through MCP tools (`tools/base/dashboard_mcp.py`; the server `literarthur` of the dotfiles MCP manifest).
- Single edits apply at once: card fields, an author's details and Author fetch proposals, adding or describing a tag, making a decided issue's task, the task Selection and opening a PDF. Open tabs show a notice and reload; a view with unsaved input is not reloaded.
- Publish, starting an Ingest run or a Batch, a Ruling (from the agent's draft, which you can edit), Mark done, and a tag or author rename, merge or removal run only after your mouse or touch click in the tab.
- A new header button shows when an agent is connected, with Pause / Resume and the agent's activity list. Pause is checked when a request arrives: what was already accepted still finishes.
- Scans for loose PDFs that you did not ask for no longer move old uploads to the Recycle Bin.
- A page error on leaving the paper's Text tab is fixed.
- This is not a security boundary: any local program can still call the Dashboard's API. Rebuild (`dashboard/install.ps1`) and restart the Dashboard to get the link.
