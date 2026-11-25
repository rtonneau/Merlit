---
bump: minor
floor: minor
---
- Mobile Dashboard: a read-only, offline web app (PWA) for reading the base on an Android phone. It shows the Library with full-text search, the paper's Card, Text and bibliography (Main/Supplement), and Issues. There are no PDFs and no writes.
- The phone keeps a Snapshot of `main`, downloaded from GitHub with a fine-grained read-only token. Sync runs at launch and from a button, and fetches only the files that changed; an interrupted Sync keeps the previous Snapshot. Sign out wipes the token and the Snapshot.
- The Raspberry Pi builds and serves the app on the tailnet (`https://<pi>.<tailnet>.ts.net/`) from `dashboard/mobile/pi/`: a one-time `pi-setup.sh`, a 15-minute rebuild timer that only swaps in a successful build, and `rollback.sh`. Setup steps are in `dashboard/README.md`.
