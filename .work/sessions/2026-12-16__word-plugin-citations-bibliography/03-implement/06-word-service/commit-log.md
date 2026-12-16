# Ticket 06: word-service

**Status:** ✅ Done

## Local Test Result

```bash
cd dashboard/web && npm run build && npm test && cd ../.. && cargo test -p merlit-word && cargo test -p merlit --test word
```

Exit 0: front end built, 183 web tests, 14 `merlit-word` tests and 3 `merlit --test word` tests pass, no warning. Output: `.scratch/tests/2026-12-16__word-plugin-citations-bibliography/evidence/06-verify.log`.

Also run: `npm run typecheck` and `npm run lint` (clean), `cargo test -p merlit-dashboard` (242 pass, 1 ignored), `cargo test -p merlit-cli word`, `cargo test -p merlit --test cli --test app` (pass), `cargo check --release -p merlit-word` (compiles without the plain HTTP mode).

By hand, with the debug build over plain HTTP: headless Edge loaded the pane with office.js under the Content-Security-Policy and showed the library path (`evidence/06-pane-dom.html`, `06-pane-console.log`); curl without an origin and with a foreign one got 403.

Not run: the full workspace tests, and the pane inside Word (ticket 09 has the first live check).

## Review Notes

Base: `22dd1b4b2ae093f7763cdb7e7cfabddf85b5d784`; no pre-existing changes but the gps session config. Corrections used: 1.

**The service.** `https://localhost:7879`, listening on 127.0.0.1 only. `GET /api/health`, `GET /api/search?q=&limit=`, `GET /api/styles`, `POST /api/format`, and the files of the pane; the Dashboard's page and its API are not served. The Data root is resolved and read again at each request (`shortcut:` comment: no cache of the cards). The pane itself only shows the library folder or the problem: ticket 09 fills it.

**Guard.** Every route needs the host `localhost:<port>`; a foreign `Origin` or a `Sec-Fetch-Site` other than `same-origin` (`none` too for the page) is refused. `/api` also needs a proof: the own `Origin`, or `Sec-Fetch-Site: same-origin`. A program that asks `/api` (doctor, ticket 08) must send the `Origin`, as `merlit_cli::word::answers` does. Bodies are limited to 8 MB, a TLS handshake to 10 s.

**Request of `/api/format`, for tickets 08 to 11:**

```
{"style": "apa", "citations": [{"items": [{"key", "page"?, "prefix"?, "suffix"?, "hide_author"?, "work"?: {"kind", "fields": {...}}}]}]}
-> {"citations": [{"runs", "keys"}], "bibliography": [{"key", "runs"}], "hanging_indent", "works": [{"key", "kind", "fields", "source": "paper"|"listed"|"document"}], "problems": [...]}
```

`work` is the copy the document carries; a work just chosen needs only its key. The pane stores `keys` and the matching `works` back in each citation. 404: the style is missing or unusable here; 422: the document cannot be formatted (nothing is); 503: no Data root.

**Which work is meant** (`crates/word/src/library.rs`):
- The DOI of the copy decides first, then the key. A paper takes over from the Listed reference with its DOI.
- With a copy, the key alone is not enough: another base can use `Doe_2020` for another work. The titles must be alike (ratio 0.6), or equal when both have a DOI and the two differ. Otherwise the copy is used and gets a free key (`Doe_2020a`), so that the document never cites another work silently.
- Consequence: a title rewritten almost completely in Merlit, on a work without DOI, no longer reaches a document that cites it.
- `problems` says when `references.bib` cannot be read: the papers are still found and the copies still format.

**Beyond "Files to Touch":**
- The address, the certificate paths, the probe, the program that holds a port and the **manifest** are in `merlit_cli::word` (`crates/cli/src/word/mod.rs`, `manifest.rs`), not in `crates/word/src/manifest.rs`. The set-up of ticket 07 is in `merlit-cli` and the Dashboard calls it, and neither may use `merlit-word`.
- `crates/word/src/library.rs`; icons `dashboard/web/public/word/icon-*.png`, made from `crates/app/assets/merlit.png`; `merlit_cite::Work::text` is now public.

**For ticket 07:** the certificate goes to `<state dir>/word/cert.pem` and `key.pem` (PEM; `merlit_cli::word::cert_files`). The scheme is `merlit_cli::word::SCHEME`. `merlit word serve` fails with a line on standard error (port held, certificate missing or broken), which nobody sees at sign-in: enable and doctor must check with `answers`. On macOS and Linux `merlit word` says it is for Windows.

**Limits:**
- After a renewed certificate the running service keeps the old one until it restarts, and a second start then reports `merlit.exe` as the holder of the port.
- The program that holds the port is named on Windows, for an IPv4 listener; else the message says "another program".
- Whether Word's own web view sends `Sec-Fetch-Site: none` for the pane is not tested: if it sends `cross-site`, the guard refuses the page, as the ticket asks. Ticket 09's live check shows it.
- The policy has no `unsafe-eval`. It blocks the telemetry frame of office.js, with no effect seen. Outside Word only the loader of office.js runs, so the scripts it loads inside Word are unproven under this policy.

New packages: `tokio-rustls` is now a direct dependency (with `aws-lc-rs`, which `merlit` already held; rustls advises against `ring`), `rcgen` a dev-dependency.

**Independent review (round 1)**, base 22dd1b4b2ae093f7763cdb7e7cfabddf85b5d784, whole working tree. Guard, paths, TLS and scheme: no finding. All five findings accepted, to be fixed in correction pass 1:

1. P2 `crates/word/src/guard.rs`: `Cache-Control: no-store` also goes on the ribbon icons (`word/*`); Microsoft's manifest reference says Office then shows a generic image. Send none for `word/*`, keep `no-store` for the page and `/api`; assert both in the page test.
2. P2 `crates/word/src/library.rs`: one card that is not UTF-8 makes `disk::cards` (`unwrap_or_default`) give no paper at all, silently. Skip only the bad card, report it (and any other unreadable card) in `problems`; test with one good and one bad card. The same helper serves the Dashboard's duplicate check in `dashboard/src/references.rs`: it must not lose all papers either.
3. P3 `crates/word/src/service.rs`: a program listening on `[::]` or `[::1]` at the port is not noticed. Also bind (serve) `[::1]`, and look up IPv6 listeners in `port_program`; a machine without IPv6 must still work.
4. P3: no limit on connections, no timeout after the handshake. Cap them (permit held for the life of the stream) and end idle or stalled ones.
5. P3: `health` reads the disk on an async worker: use `spawn_blocking`.

**Correction pass 1** (all five fixed, tests added):

1. `guard.rs`: `Cache-Control: no-store` is sent for the page and `/api`, none for `word/*`. The page test asserts both.
2. `crates/cli/src/references.rs`: new `cards_and_problems` (`cards` calls it). The scan already leaves out only the bad card; its error goes to `problems` (`Library::read`). Test `a_card_that_is_not_text_is_told_and_the_other_papers_are_found`. The Dashboard keeps all good papers through `cards`.
3. `service.rs`, `cli/src/word/mod.rs`: the service also binds `[::1]` (no IPv6: skipped; `[::1]` held by another program: same refusal as for 127.0.0.1); `port_program` reads the IPv4 and IPv6 listener tables. Test `a_program_on_the_ipv6_loopback_is_named_too` (skips without IPv6).
4. `service.rs`: a semaphore of 64 connections (permit taken before `accept`, held by `Held` for the life of the stream); `Held` fails a connection silent for 60 s. Test `a_silent_connection_ends_and_gives_its_place_back`. Limit: the plain-HTTP debug path has neither.
5. `health` reads the Data root in `spawn_blocking`.

Verification: `npm run build` and `npm test` (183), `cargo test -p merlit-word` (16), `cargo test -p merlit --test word` (3), `cargo test -p merlit-cli` (129 + all), `cargo test -p merlit-dashboard` (242): all pass. Clippy on the touched crates: one earlier warning in `dashboard`, not from this change.

**Independent review (round 2)**: corrections right, no P0-P2. P3 `service.rs`: with `[::1]` held, our own 127.0.0.1 listener was asked and could be named: fixed by the parent (listener dropped first). P3 nit (the two waiting accept loops hold a permit each, so 62 of 64): left, harmless.

**Acceptance (parent):** two independent reviews, all P2 fixed; verification re-run after the last edit, all pass. Word's own requests to the guard are first seen in ticket 09.

## Blockers / Challenges

None.

## Commits

- 86083b6 feat: Word service over HTTPS on loopback (ticket 06)

## Time Spent

35m (ticket-start.js to ticket-complete.js)
