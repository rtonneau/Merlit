---
bump: patch
floor: patch
---
- For contributors: the Rust code is formatted with `cargo fmt`, pull requests need the `fast` check (format, web lint and typecheck, tests), and the nightly run also runs clippy. Development builds are smaller and leave CPUs free. Run `git config core.hooksPath .githooks` once per clone.
