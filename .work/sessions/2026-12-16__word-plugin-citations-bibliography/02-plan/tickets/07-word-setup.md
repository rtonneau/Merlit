# Ticket 07: word-setup

**Acceptance Criteria:**
- [ ] `word-citations/Enabling sets everything up`
- [ ] `word-citations/Failed enabling leaves nothing behind`: tested for a failure at each step, a refused certificate prompt and a prompt left without an answer
- [ ] `word-citations/Disabling removes everything`
- [ ] `merlit word enable`, `disable` and `status` work through one function that the other programs can call
- [ ] The certificate is for `localhost` only, cannot sign others, and its key is in the state folder outside the Data root; a Windows test reads the access list of the key file and finds only the user, SYSTEM and Administrators
- [ ] The Windows code itself is tested without any prompt: the registry code under a throwaway key, the certificate code on an in-memory store
- [ ] Under `cargo test` the real certificate store, registration key and sign-in key cannot be reached: a test proves the refusal
- [ ] On macOS and Linux the commands say the Word pane is for Windows

**Files to Touch:**
- `crates/cli/Cargo.toml`
- `Cargo.lock`
- `crates/cli/src/lib.rs`
- `crates/cli/src/word/mod.rs`
- `crates/cli/src/word/setup.rs`
- `crates/cli/src/word/cert.rs`
- `crates/cli/src/word/windows.rs`
- `crates/merlit/src/main.rs`
- `crates/merlit/tests/word.rs`

**Verification Step:**

Run:
```bash
cargo test -p merlit-cli word && cargo test -p merlit-word && cargo test -p merlit --test word
```

Expected:
All tests pass, no Windows prompt appears, and nothing is added to the real certificate store or registry.

**Notes:**

Security-sensitive. `rcgen` makes the certificate. The certificate store, the registry and the process start go through one trait with a fake that can fail at each step, which tests the undo. Windows itself asks the user to confirm adding and removing a trusted certificate: never bypass that prompt, wait for it with a limit, and treat a refusal as a failed step. Do not run the real `merlit word enable` in this session: nobody is there to answer the prompt, and the check is on the list before merging (ticket 15). Registration: a value under `HKCU\Software\Microsoft\Office\16.0\WEF\Developer` with the manifest path (proven); touch only our own value there. Sign-in start: `HKCU\...\CurrentVersion\Run`. A disable that cannot remove the certificate says so and can be run again.

**Running without the user:** this run is unattended (`02-plan/plan.md`, "Running without stops"). Never wait for an answer or a click. For a choice left open, follow `01-grill/resume.md` and the specs, else take the simplest option that keeps the user's data safe, and write it in Review Notes. Stop only for a permission denial, a danger to the user's real files, or a needed change to the agreed specs. Never report failing work as done.
