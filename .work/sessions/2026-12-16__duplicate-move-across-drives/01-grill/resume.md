# Session: duplicate-move-across-drives

**Date:** 2026-12-16T07:22:57.740Z
**Status:** Grill phase complete
**Size:** Small

## Problem Statement

`merlit ingest duplicate` fails when the Data root and the state folder are on different drives: the move is a rename, which no system allows across drives. The duplicate then stays in `papers/`.

## Context & Constraints

- **Current behavior:** Windows answers "The system cannot move the file to a different disk drive." and nothing is moved.
- **Pain point:** the state folder is in `%LOCALAPPDATA%`, so a library on another drive than C: is affected. CI does not see it: its temp folder is on the checkout's drive.
- **Dependencies:** a paper must never be lost or left half copied; a move on one drive stays a rename.
- **Tech stack:** Rust, `merlit-cli`; `move_file` already does this for single files.

## Success Metrics

- `duplicate_moves_out` passes with the temp folder and the checkout on different drives.
- A failed copy leaves the paper whole and nothing at the destination.
- `cargo test --workspace` passes.

## Architecture & Approach

`ocr::move_dir` renames and, only when the drives differ, copies the folder under a partial name, compares every file by its digest, renames the copy into place and then removes the original.

## Assumptions & Trade-offs

If the original cannot be removed after the copy, both stay and the error says which one to delete by hand.

## Open Questions

None.

## Notes

N/A
