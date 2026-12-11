# Batches are reviewed through a local Staging copy and Change sets

_ADR 0017, recorded 2026-12-11 (session 2026-12-11__move-data-out-of-github)._

<!-- Format adapted from mattpocock-skills' domain-modeling (ADR-FORMAT.md): https://github.com/mattpocock/skills.git -->

With no git on the data, a Batch can no longer run Tasks on a branch and merge them: it now copies the Data root into a local Staging copy outside OneDrive, records each Task's changed files as a Change set (before and after content), and accept copies a Change set into the Data root, refusing any file that changed there since, while reject drops it. We rejected direct writes with an undo log (bad results go live before review) and a local shadow git repository per machine (histories diverge across desktops).
