---
bump: minor
floor: minor
---
- Dashboard link: an agent can now see and move your open Dashboard tab, and search and read the base, through MCP tools (`tools/base/dashboard_mcp.py`; the Hub-served server `literarthur` of the dotfiles MCP manifest).
- Card fields, an author's details and Author fetch proposals, adding or describing a tag, making a decided issue's task, the task Selection and opening a PDF apply at once. The open tabs show a notice and reload, except views with unsaved input.
- Publish, starting an Ingest run or a Batch, a Ruling (from the agent's draft, which you can edit), Mark done, and a tag or author rename, merge or removal run only after your mouse click in the tab (a Confirm request).
- The header has a new link button with Pause / Resume and the agent's activity list. Pause is checked when a request arrives: what was already accepted still finishes.
- This is not a security boundary: any local program can still call the Dashboard's API. Rebuild (`dashboard/install.ps1`) and restart the Dashboard to get the link.
