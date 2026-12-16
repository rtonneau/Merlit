---
bump: patch
floor: patch
---
- `merlit ingest duplicate` now works when the library and the state folder (`%LOCALAPPDATA%\merlit`) are on different drives: the folder is copied, checked, then removed from `papers/`. It failed before, and the duplicate stayed in the library.
