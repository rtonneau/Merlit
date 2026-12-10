# Agents control the Dashboard through an MCP bridge to its server

_ADR 0008, recorded 2026-11-27 (session 2026-11-27__mcp-dashboard-control)._

<!-- Format adapted from mattpocock-skills' domain-modeling (ADR-FORMAT.md): https://github.com/mattpocock/skills.git -->

So that an agent can work with the user's open Dashboard, a small MCP bridge process calls the Dashboard server, which relays screen commands to the open tab; the bridge is separate from the server so its tools stay registered and can explain themselves when the server is not running. Publish, starting an Ingest run or a Batch, a Ruling and Mark done run only after the user's click in the tab, and the user may confirm a Ruling an agent drafted. This limits what the MCP tools can do and is not a security boundary: the local API accepts any local program, as before.

The semantic search tools are the one exception to the bridge proxying the Dashboard: they run in the bridge process itself (see ADR 0012).
