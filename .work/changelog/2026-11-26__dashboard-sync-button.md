---
bump: minor
floor: minor
---
- Dashboard: a **Publish (N)** header button commits the base content (papers, issues, generated files, tag and author lists; never code or `env/`) with a message generated from the added papers and other changes, then pulls with rebase and pushes to `origin/main`. It shows `↑N` for unpushed commits and reports hook, conflict and push failures.
