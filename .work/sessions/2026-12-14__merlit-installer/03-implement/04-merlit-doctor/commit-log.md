# Ticket 04: merlit-doctor

**Status:** ✅ Done

## Local Test Result

`cargo test -p merlit --test doctor` (2 passed) and `cargo run -p merlit -- doctor` (prints the check lines: ok merlit, fail Data root with its fix because the dev-env has none, ok State dir, ok claude CLI 2.1.346, keys ok/warn; exit 1 as designed). `cargo test --workspace` with TMP/TEMP under `.scratch/tmp` (on D:): all test results ok, 0 failed.

## Review Notes

- One line per check (merlit version and path, Data root and marker, state dir writable, `claude --version`, Mistral via `Keys::mistral`, OpenAlex, Crossref), never a key value (the test sets a key and asserts it is not printed).
- Each non-ok line carries a `fix:` line (Mistral: `MISTRAL_API_KEY` or `python -m keyring set mistral api_key`).
- Exit 1 only when a check fails (no Data root or no marker); missing keys, `claude` and an unwritable state dir are warnings.
- `checks` is a pure function over `Facts` (unit-tested in `doctor.rs`); the integration test covers no Data root (fail, non-zero) and a `data init` root (ok) with MERLIT_CONFIG_DIR, MERLIT_STATE_DIR and MERLIT_TEST_KEYRING in temp folders.

## Blockers / Challenges

None. (`claude` on Windows may be `claude.cmd`, so the probe tries both names.)

## Commits

- 6397372 feat(cli): merlit doctor checks the install and setup (ticket 04)

## Time Spent

5m (ticket-start.js to ticket-complete.js)
