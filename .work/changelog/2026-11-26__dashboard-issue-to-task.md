---
bump: minor
floor: minor
---
- Dashboard: a decided issue has a **Make task** button that queues its task in the Selection, and the Tasks view has a **Tasks from decided issues** button that does this for every decided issue.
- Dashboard: **Mark done** sets a decided issue to `done`. A decided issue also shows the name and status of the task made from it.
- A free-text ruling (one with no `primary:` or `rename:` line) now becomes a task too. An agent carries it out within the paper's card, `corrections.yaml` and `records.yaml`.
- `tasks.py generate --issues` makes only the issue tasks, and `generate --issue <file>` makes only that issue's task.
- Issue API: the issue's `task:` line is now returned as `raised_by`, and `task` is the task generated from the issue.
