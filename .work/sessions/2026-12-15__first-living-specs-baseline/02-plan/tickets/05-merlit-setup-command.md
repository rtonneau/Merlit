# Ticket 05: merlit-setup-command

**Model:** inherit
**Effort:** high

**Acceptance Criteria:**
- [ ] `library-setup/First run asks for the folder`
- [ ] `library-setup/Current folder is filled in`
- [ ] `library-setup/Missing folder becomes a library`
- [ ] `library-setup/Empty folder becomes a library`
- [ ] `library-setup/Existing library is chosen`
- [ ] `library-setup/Subfolder is accepted`
- [ ] `library-setup/Subfolder is declined`
- [ ] `library-setup/Cancelled with no library set`
- [ ] `library-setup/Cancelled with a library set`
- [ ] `library-setup/Given folder is used`
- [ ] `library-setup/Given folder is unusable`
- [ ] A typed prompt replaces the folder window when no window can open; end of input counts as a cancel
- [ ] A Data root with a newer marker format is refused as unusable
- [ ] An existing `Merlit-data` subfolder follows the same rules as any chosen folder
- [ ] Setup warns when `MERLIT_DATA` is set, because it overrides the saved choice
- [ ] A test proves each scenario above and carries its `scenario:` comment; every test sets its own `MERLIT_CONFIG_DIR` and `MERLIT_STATE_DIR`

**Files to Touch:**
- `crates/cli/src/setup.rs`
- `crates/cli/src/lib.rs`
- `crates/cli/Cargo.toml`
- `crates/merlit/src/main.rs`
- `crates/merlit/tests/setup.rs`
- `Cargo.lock`
- `AGENTS.md`

**Verification Step:**

Run:
```bash
cargo test -p merlit --test setup --locked && cargo test --workspace --locked
```

Expected:
All tests pass, the setup tests included.

**Notes:**

Reuse `data::init`, `data::MARKER` and `dataroot::{config_data_root, set_data_root}`; do not change `data init` or `settings set-data`. Keep the decision logic behind a small trait or closure for "ask for a folder" and "offer the subfolder", so tests need no window. Folder window: the `rfd` crate (Windows and macOS). It returns nothing both for a cancel and for a failure, so detect a missing desktop first. A hidden flag that forces the typed prompt lets integration tests drive it through stdin. `--data` is already a global flag: read the flag only, not `MERLIT_DATA`, and warn when `MERLIT_DATA` is set because it overrides the saved choice. The current folder is `data_root` of the User config. A cancel exits 0. Tests must never write the real User config.
