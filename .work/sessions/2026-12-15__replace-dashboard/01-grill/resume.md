# Session: replace-dashboard

**Date:** 2026-12-15T16:21:30.249Z
**Status:** Grill phase complete
**Size:** Standard

## Problem Statement

The Dashboard is a browser tab started from a terminal. The user wants Merlit as a standalone app: its own window, started from an icon.

## Context & Constraints

- **Current behavior:** `merlit dashboard` starts an axum server on 127.0.0.1:7878 that embeds a Svelte front end; the user opens the address in a browser.
- **Pain point:** it lives in a browser tab and must be started from a terminal. The web stack and the speed were not named as problems.
- **Dependencies:** `merlit dashboard` stays exactly as it is; one `merlit` binary (ADR 0020); the MCP agent link keeps reaching the server on port 7878 (ADR 0008); Windows x64 and macOS (Intel, Apple silicon) in the first release.
- **Tech stack:** Rust, axum, Svelte, cargo-dist with a hand-edited WiX file; new: `wry` and `tao` (Windows and macOS only).

## Success Metrics

- On Windows, an installed copy starts from the Start menu with no terminal.
- In the App window a paper with math, tables and its PDF displays, and dropping a PDF on Add papers works.
- An agent can move the App window through the MCP tools.
- CI builds and tests Windows and macOS.

## Architecture & Approach

A new `merlit app` command runs the existing Dashboard server in its own process and shows the existing front end in a native window (`wry` + `tao`; ADR 0021). Tauri was left out: its command bridge and bundler add little to an existing server and front end.

- Second start: the open window comes forward. A server already running on the same Data root (`merlit dashboard`) is connected to; a port held by another program or another Data root gives a message, then exit.
- Close: quits window and server. With a Batch or Ingest run active it first says that the run continues without the window; with unsaved input it asks before discarding it.
- No Data root set: the folder window of `merlit setup` opens.
- External links open in the default browser. The window remembers size and position and uses the Merlit icon.
- Missing WebView2: a message says how to install it and names `merlit dashboard`.
- Icons: the MSI adds a Start menu entry; `merlit setup` adds one for other Windows installs and `~/Applications/Merlit.app` on macOS, without admin rights.
- No console window when started from an icon, still with one binary.

## Assumptions & Trade-offs

- Node stays in the build, and the app needs the system webview.
- Not included: an egui or Slint port, a tray icon, several windows, code signing, a Linux window (`merlit app` there points to `merlit dashboard`).
- While Merlit is closed, agents cannot reach the Dashboard; they get the existing "not running" message, which will also name `merlit app`.

## Open Questions

- Can one console binary start from an icon without a visible console? Tested first. A brief flash on older Windows versions is accepted; if it looks bad, a small second launcher `.exe` is the fallback, and the user is asked first.
- The macOS window cannot be tested on this machine: someone with a Mac must check it before a release.

## Notes

The user considered egui and Slint. The papers hold about 970 lines with math, 3,650 table rows and 1,390 figures in a continuous scroll synced with the PDF, the costly part of any port. Batches and Ingest runs are already detached from the server.
