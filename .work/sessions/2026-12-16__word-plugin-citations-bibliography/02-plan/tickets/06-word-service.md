# Ticket 06: word-service

**Acceptance Criteria:**
- [ ] `merlit word serve` serves the pane page, the search and the formatting over HTTPS on loopback at a fixed port, reading the Data root itself
- [ ] `word-citations/Foreign page is refused`
- [ ] `word-citations/Pane works with the Dashboard closed`: search, styles and formatting answer with no Dashboard running
- [ ] Search finds papers and Listed references by author, title, year and key; a paper hides the Listed reference with its DOI
- [ ] A second start on the same port ends quietly when the first is the Word service, and says which program holds the port otherwise
- [ ] The service follows a change of Data root and of its files without a restart
- [ ] A test client that trusts only the test certificate loads the page and gets an answer over HTTPS, and one that does not trust it is refused; no certificate store is touched
- [ ] The scheme (HTTPS) is set in one place, used by the service, the guard and the manifest; a hidden plain HTTP mode exists in debug builds only

**Files to Touch:**
- `crates/word/Cargo.toml`
- `crates/word/src/lib.rs`
- `crates/word/src/service.rs`
- `crates/word/src/guard.rs`
- `crates/word/src/manifest.rs`
- `crates/merlit/src/main.rs`
- `crates/merlit/Cargo.toml`
- `dashboard/src/lib.rs`
- `dashboard/web/word.html`
- `dashboard/web/src/word/`
- `dashboard/web/vite.config.ts`
- `crates/merlit/tests/word.rs`
- `Cargo.toml`
- `Cargo.lock`

**Verification Step:**

Run:
```bash
cd dashboard/web && npm run build && npm test && cd ../.. && cargo test -p merlit-word && cargo test -p merlit --test word
```

Expected:
All tests pass.

**Notes:**

Dependencies go one way: `merlit-cli` holds what several programs share (Listed references, and in ticket 7 the set-up of the Word pane); `merlit-dashboard` and `merlit-word` use it; `merlit-word` also uses `merlit-cite` and takes the embedded web files from a public function of `merlit-dashboard`; nothing but `crates/merlit` uses `merlit-word`. `rustls` and `tokio-rustls` are in the lock file already. The page is a second Vite input that shares the components of the Dashboard. The guard accepts only its own `https://localhost:<port>` host and origin, and refuses a cross-site `Sec-Fetch-Site` as well; keep the Dashboard guard as it is. Set a Content-Security-Policy that allows Microsoft's office.js CDN and Word's own frame. Do not build the semantic index or the file search index: the process must stay light. No console window when started at sign-in.

**Running without the user:** this run is unattended (`02-plan/plan.md`, "Running without stops"). Never wait for an answer or a click. For a choice left open, follow `01-grill/resume.md` and the specs, else take the simplest option that keeps the user's data safe, and write it in Review Notes. Stop only for a permission denial, a danger to the user's real files, or a needed change to the agreed specs. Never report failing work as done.
