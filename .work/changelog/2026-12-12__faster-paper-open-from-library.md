---
bump: patch
floor: patch
---
- Opening a paper in the Dashboard is much faster: about 1 s before, now about 15 ms (98 papers). The "cited by" matching normalises each title once, and the Dashboard keeps the citation graph of the base between requests, building it again only when a card or a reference list is added, removed or changed (also by an agent or a OneDrive sync).
