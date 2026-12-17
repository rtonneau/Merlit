# Ticket 07: word-setup

**Status:** ✅ Done

## Local Test Result

```bash
cargo test -p merlit-cli word && cargo test -p merlit-word && cargo test -p merlit --test word
```

Exit 0: 24 tests of the `merlit-cli word` filter, 16 of `merlit-word` and 6 of `merlit --test word` pass, no warning. Output: `.scratch/tests/2026-12-16__word-plugin-citations-bibliography/evidence/07-verify.log`.

Also run: `cargo test -p merlit --test cli --test app` (14 pass), `cargo check --release -p merlit-cli`, `cargo clippy` (nothing left in the new code).

The user's account, read only: the add-in and sign-in keys are the same before and after the tests (`evidence/07-reg-before.txt`, `07-reg-after.txt`; the count at the end of both files is 0 because `certutil` output did not match the search, so ignore it). After the tests the user's Root store holds no certificate named Merlit, and the Run key no `MerlitWord`.

Not run: the real `merlit word enable` and `disable`, hence the prompts of Windows; a build on macOS or Linux; the full workspace tests.

## Review Notes

Base: `f55f169678d80f50653f3ead82bc32adf185c74b`; no pre-existing changes but the gps session config. Corrections used: 1.

**One function.** `merlit_cli::word::setup::run(Action::{Enable, Disable, Status}) -> Result<Status, String>`. It blocks, for minutes when Windows asks: never call it on an async task. `Status` gives the certificate, its end date, the registration, the sign-in start, the service and notes. Elsewhere than on Windows it says that the pane is for Windows.

**Files**, in `<state dir>/word/`: `cert.pem`, `key.pem`, `manifest.xml`, `asked.pem`. `asked.pem` lists every certificate that Windows was asked to trust and that is not known to be gone. It is written before the question, so a late click or a crash cannot leave a trusted certificate that Merlit does not know.

**Enable** reads what is there, then: certificate (kept when its key fits and more than 30 days are left), trust, key and certificate files, manifest, registry values, service (always restarted). A failure puts back files, values, trust and the service of before; the error names what could not be undone. An old certificate is removed only once the new one works; if that fails, enabling still succeeds with a note. The fake fails at each call in turn, on a fresh account and over an old installation of a moved program, and everything is compared with the state before.

**Disable** goes on past each failure, deletes the key first, and keeps in `asked.pem` the certificates that stay trusted, for the next run.

**Choices to check:**
- **No answer to the prompt:** the limit is 2 minutes. `asked.pem` then stays behind on purpose (the certificate without its key, not trusted), because the window may outlive the command and a Yes could still come. The message names `merlit word disable`, and `status` reports the certificate if it became trusted. This is the one exception to "nothing behind". The question runs on a thread that holds `<state dir>/word-setup.lock`, so in the Dashboard no second set-up starts while it is open.
- **Which process is stopped:** only one that holds the port, runs this program or the one of the sign-in value, and answers over TLS with one of our certificates. If that cannot be proven (all certificate files deleted, or the program renamed while it runs), it is not ended: the message names the process to close.
- **Refusal under tests:** the real store and keys are refused to any debug build and to anything started by cargo (`CARGO_MANIFEST_DIR`). So `cargo run -- word enable` and an unoptimised build cannot set up the pane; an installed Merlit can.
- The certificate lasts 2 years and is named "Merlit Word pane (localhost)" in the prompt. It is found by thumbprint, then compared byte for byte.
- The registry value of the add-in is named by the add-in's ID, as I recall Microsoft's own tools doing; not checked against their source, and the name used in the proof was not recorded. First thing to look at if the button does not show.
- The WEF\Developer key itself, when Merlit made it, stays empty after a disable: only our value is touched.
- The sign-in command must fit in 260 characters, the documented limit of the Run key; a longer path is refused.

**For ticket 08:** renewal is `run(Action::Enable)`, which replaces a certificate with fewer than 30 days left; `Status::certificate` is false from then on and `expires` gives the date. `windows::holder`, `stop` and `start` find, end and start the service. The self-update must stop the service before the program file is renamed, else it is no longer recognised.

**Limits:**
- On Windows before 11 24H2 a console window can flash at sign-in before `serve` closes it (ticket 06 does that).
- The sign-in start has no environment of its own: with a `MERLIT_STATE_DIR` set only in a terminal, the service would not find its certificate at the next sign-in.
- That the service outlives the command rests on the flags of its start (new group, breakaway from the job, no inherited output); the test starts, finds and stops it, but does not end the parent.

**Beyond "Files to Touch":** `crates/merlit/Cargo.toml` (`rcgen` is no longer a dev-dependency: the tests use our own certificate). `port_program` in `word/mod.rs` is split so that the set-up gets the process and its path; `answers` takes a file with several certificates. New direct dependencies of `merlit-cli`: `rcgen` and `x509-parser` (both were in `Cargo.lock`). `CHANGELOG.md` is left to ticket 15.

**Independent review (round 1)**, base f55f169. Certificate, trust and removal, time limit, undo, unsafe calls, registry, process stop and guards: no defect. One finding, accepted, for correction pass 1:

1. P2 `crates/cli/src/word/windows.rs` (`holder`), `setup.rs` (`enable`, `disable`): the service is recognised through `answers()`, whose TLS check refuses an expired certificate. After the end date `enable` stops with "port used by merlit.exe" and `disable` leaves the service running for ever. For identification compare the certificate presented byte for byte with those of `cert.pem` and `asked.pem` and still verify the handshake signature, but ignore the dates; keep the check of the program path. Add a Windows test that serves an expired certificate on a test port and expects `Holder::Service`, and enable and disable over an expired installation. Look at the same use of `answers()` in `crates/word/src/service.rs` (second start).

**Correction pass 1 (finding 1, done).** New `word::identifies(address, cert)` in `crates/cli/src/word/mod.rs`: the same health request as `answers`, but the TLS client has its own verifier that accepts the end certificate only when it is byte for byte one of those in the file (`cert.pem`, `asked.pem` for the set-up) and still verifies the handshake signature (TLS 1.2 and 1.3, provider `ring`); dates are not looked at, nothing else is loosened. `answers` is unchanged (dates enforced) and is still what `start` waits on. `identifies` is used by `windows::holder` (so `enable` and `disable` find and stop the service after the end date; the program-path check stays) and by the second start in `crates/word/src/service.rs`. New direct dependency of `merlit-cli`: `rustls` (already in `Cargo.lock`, features `ring std tls12`).
Tests: Windows `a_service_with_an_expired_certificate_is_still_ours_and_nothing_else_is` (a TLS server on a test port serves an expired certificate: `answers` refuses it, `identifies` refuses another certificate and accepts ours, `holder` gives `Holder::Service` with this process's id, and `Holder::Other` for another program path); set-up `an_installation_past_the_end_date_is_enabled_again_and_disabled` (fake system, certificate 800 days old with the service running: enable replaces and restarts, disable leaves nothing). Verification Step rerun: `cargo test -p merlit-cli word` (26), `-p merlit-word` (16), `-p merlit --test word` (6) all pass, no warning (`#[allow(deprecated)]` on `rustls::crypto::ring::default_provider`, with a comment). Output: `.scratch/tests/2026-12-16__word-plugin-citations-bibliography/evidence/07-verify-pass1.log`. Not run: the real `enable`/`disable`; the real second start of the service over an expired certificate (the change is one call).

Parent's note on a gap: the value name (the add-in's id) and the key `WEF\Developer` are confirmed: the throwaway test before the plan used exactly that form and Word loaded the add-in.

**Independent review (round 2)**: the correction is right; exact certificate match and a real signature check. P3 accepted as a limit: when enabling over an installation whose certificate has already expired fails, the old service is not started again (the message says so; Word would refuse its certificate anyway).

**Acceptance (parent):** two independent security reviews, the P2 fixed and re-reviewed; verification re-run, all pass; nothing real was touched (registry keys checked by the parent). The Windows prompts are on the list before merging.

## Blockers / Challenges

None.

## Commits

- 5f8c9bc feat: turn the Word pane on and off with merlit word (ticket 07)

## Time Spent

42m (ticket-start.js to ticket-complete.js)
