# A Rust CLI replaces the Python tools

_ADR 0009, recorded 2026-12-05 (session 2026-12-05__js-to-ts-rust-migration)._

<!-- Format adapted from mattpocock-skills' domain-modeling (ADR-FORMAT.md): https://github.com/mattpocock/skills.git -->

All of `tools/` (base and OCR, MCP bridge included) is rewritten as one Rust binary, `literarthur`, built from a root Cargo workspace that shares a `core` crate with the Dashboard server and the wasm build, and installed with `cargo install --path crates/cli`. The scripts are ported one at a time, and each `.py` is deleted, with its callers switched, in the ticket that ports it. What must stay the same is the results (the files written and the checks enforced), not the command-line interface. This ends the logic being kept in three languages (Python, Rust, JS), at the cost of every documented `python tools/...` command, the pre-commit hook, the skills and the mcp-hub entry changing. `page --png` uses a pure-Rust PDF renderer, so its output may differ from pypdfium2. Rust reads API keys first from its own keyring entry, then from the Python `keyring` entry, and writes only its own.
