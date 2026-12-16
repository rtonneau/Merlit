# Ticket 01: collection-name-box

**Status:** ✅ Done

## Local Test Result

`cd dashboard/web && npm test && npm run typecheck && npm run lint && npm run build`: 12 files, 155 tests passed; typecheck 0 errors; eslint clean; build ok.
Browser: `cargo build -p merlit`, then merlit dashboard on port 7899 over a clean fixture copy (`.scratch/tests/<session>/base2`, own state/config dirs), `node repro.mjs <playwright> <evidence>`; output in `.scratch/tests/<session>/evidence/repro-01.txt` (screenshots box.png, refused.png). Seen: input type=text, border 1px, placeholder "Name of the collection", focused; typed text kept after a click elsewhere with 0 POST; "+" again keeps "Alpha"; Cancel, Escape and an empty blur close with no POST; double Enter gave 1 POST; a whitespace name was refused with 422 and the box stayed with the reason "a collection needs a name"; rename shows Cancel/Save and an unchanged blur closes; New collection inside created "Child". The server I started (PID 232236) is stopped.

## Review Notes

- Base: e1de118b048002c48f349f7a7d070b66e62a6431. Pre-existing changes: none outside the session record. Recovery passes used: 0.

All six criteria checked in the browser run above. Rules in `closesOnBlur` (collections.ts) with a unit test carrying the scenario lines for Typed name survives, Empty box closes, Refused name stays and New collection asks (the last two are covered in the browser run, the unit test is the existing editCollection refusal test). `edit()` now returns whether the server accepted; the box closes only then; a `saving` flag blocks a double Enter. No review rounds.

- Parent: diff inspected; the typed name was lost when the side bar is collapsed, so the parent keeps it in state (`typed`) and re-ran npm test (155 passed), typecheck, lint, build, repro.mjs and a collapse check (name kept). No separate review: UI only, verification seen passing. Implementer: sonnet, medium.

## Blockers / Challenges

None. Note: the server accepts duplicate names, so the refusal was exercised with a whitespace-only name. The changelog fragment was left to the parent.

## Commits

- e6a98a4 fix: the collection name box is visible and keeps the typed name (ticket 01)

## Time Spent

9m (ticket-start.js to ticket-complete.js)
