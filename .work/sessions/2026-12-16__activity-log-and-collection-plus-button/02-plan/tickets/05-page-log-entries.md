# Ticket 05: page-log-entries

**Model:** medium
**Effort:** high

**Acceptance Criteria:**
- [ ] `dashboard/Details show a button that sends nothing`: a press on any button, with the pointer or the keyboard, and a native menu command leave a detail with the label; the collection name box and the Add papers panel leave opened, closed and cancelled.
- [ ] `dashboard/Error is logged`, the page's half: a script error, an unhandled rejection and an unreachable server become error entries; those that cannot be sent are held (bounded) and sent when the server answers again; a repeat raises the count.
- [ ] `dashboard/Log keeps secrets and input out`, the page's half: the label of a button comes from its aria-label, text or title; the value of an input, select or text area is never read, also when the button has no label.
- [ ] An entry that cannot be sent makes no new entry, so the Log never feeds itself.

**Files to Touch:**
- `dashboard/web/src/log/record.ts` (new)
- `dashboard/web/src/log/index.ts`
- `dashboard/web/src/main.ts`
- `dashboard/web/src/App.svelte`
- `dashboard/web/src/collections/SideBar.svelte`
- `dashboard/web/src/ingest/Ingest.svelte`
- `dashboard/web/test/record.test.ts` (new)
- `dashboard/README.md`
- `.work/changelog/` (the fragment of this session)

**Verification Step:**

Run:
```bash
cd dashboard/web && npm test && npm run typecheck && npm run lint && npm run build
```

Expected:
All pass; `record.test.ts` tests, with the `// scenario:` lines, the label rule (a labelled button, one with text, one with neither, one beside a filled input), the held queue with its bound and its sending after a failure, and that a failed send adds nothing. In a browser on a fixture copy: press "+", press Cancel, open Log with Show details on, and read the press, the box opened and the box cancelled; stop the server, press a button, start it again, and read the unreachable-server error.

**Notes:**

One capture-phase `click` listener on the document is enough: a key press on a button also fires `click`. Native menu commands reach the page through `merlitCommand`. Send in batches (about one request a second at most) and flush when the page is hidden. Keep the rules as plain functions that take a small element-like object, so they are tested in node without a DOM. Never wrap or replace `fetch` for the link's event stream.
