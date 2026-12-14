---
bump: minor
floor: minor
---
- Merlit is one program: the Dashboard is started with `merlit dashboard` (same options as before: `--port`, `--data`/`--root`, `--launcher`, `--ingest-launcher`, `--generator`), and the separate `merlit-dashboard` executable is gone. `dashboard/install.ps1` builds the front end and installs this one `merlit` (`cargo install --path crates/merlit`); `-Run` starts `merlit dashboard`. The binary is the new `merlit` crate (`crates/merlit`), which also holds the CLI integration tests; `merlit-cli` and `merlit-dashboard` are libraries.
- New `merlit doctor` checks the setup in one line each (`ok`, `warn`, `fail`): merlit version and path, the Data root and its marker, the state dir, the `claude` CLI, and the Mistral, OpenAlex and Crossref keys (set or not, never the value). Each line that is not ok names the command or link that fixes it; the exit code is non-zero only when there is no Data root.
