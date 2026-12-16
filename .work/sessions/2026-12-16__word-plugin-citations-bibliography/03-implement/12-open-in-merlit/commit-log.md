# Ticket 12: open-in-merlit

**Status:** ✅ Done

## Local Test Result

The Verification Step with `npm run lint` added: exit 0. 48 app, 27 word, 8 `--test app` and 217 web tests pass; typecheck and lint clean. Output: `.scratch/tests/2026-12-16__word-plugin-citations-bibliography/evidence/12-verify.log`.

Also run: `cargo test -p merlit-cli` (153) and `cargo test -p merlit --test word` (7), all pass (`evidence/12-more.log`). Not run: the full workspace tests.

**Real App window, sandboxed** (own config, state, libraries and port; `12-live.mjs`, `evidence/12-app-window.log`): all 8 checks pass. Closed window starts on the paper; open window goes to a Listed reference, also one added after the list was read; unknown, malformed and other-library targets change nothing; unsaved input is asked about, kept on Cancel, left on Discard. Also: an error with nobody reading standard error stays in a message box.

## Review Notes

Base: `00aebd8c258ee1383804c315a6a76a24c22da03d`; no pre-existing changes but the gps session config. Corrections used: 0.

**How it works**
- `merlit app --open=paper:<folder>` or `--open=reference:<key>` (`crates/cli/src/open.rs`). Always one argument, so a name that starts with `--` is no option.
- The pane sends only the key of a work (`POST /api/open`). The service looks it up and starts its own executable with `app`, its own `--data` if it has one, and the target from the base, through `spawn::gui`. Unknown key: 404, nothing is started.
- Second start: token, answer "ok" as before, then the target and the library as JSON. An older window has closed by then and has come forward; an older second start sends nothing more. At most 16 KB is read; a cut or longer message is no JSON and is ignored.
- The window looks the target up in its own library (exact name, off the event loop) before the page gets it, and waits until the page is there. The page asks before it leaves unsaved input.

**Choices**
- A window open on another library than the Word service only comes forward: the same folder name there can be another paper. The pane does not say so.
- A paper already on screen stays as it is. In the References view only the filter is set to the key; what is typed stays, so nothing is asked.
- The button is on each work found and each work of the citation form, not on a work only the document has.
- While a close is being asked, a target is dropped, as a menu command is.
- File > Open library folder restarts without `--open`.

**Beyond "Files to Touch":** `crates/cli/src/open.rs`, `lib.rs`, `Cargo.toml`; `crates/cli/src/setup.rs` (`errors_unread` now counts the null device on Windows, as on macOS: else a failed start from Word would say nothing); `crates/app/src/reopen.rs`; `crates/word/src/library.rs`; `App.svelte`, `menuCommands.ts`, `References.svelte`, `CitationForm.svelte`, `word/service.ts`; `menuCommands.test.ts`, `crates/merlit/tests/word.rs`.

**Limits, not checked**
- Not tried from Word itself, and nobody has seen the buttons in the pane.
- Whether Windows really puts the window in front of Word: the start comes from a background service, so it rests on `tao`'s workaround for the foreground rule. To check by hand.
- From the service to a window that is not open yet: the two halves are tested apart (the service's `merlit app` reaches a stand-in window; a closed window starts on the paper), because the service uses the default port.
- The pane says the work "opens in Merlit" once the program is started; a later failure shows in Merlit's own message box.
- A target that arrives in the moment of a page reload (F5) is lost.

**Acceptance (parent):** the parent read the whole start path (service, command line, loopback message, window) for security and re-ran the verification, all pass. The request names a work only, looked up at both ends; fixed program and arguments. Not tried from Word itself.

## Blockers / Challenges

None.

## Commits

- 9bae841 feat: open a cited work in Merlit from the Word pane (ticket 12)

## Time Spent

16m (ticket-start.js to ticket-complete.js)
