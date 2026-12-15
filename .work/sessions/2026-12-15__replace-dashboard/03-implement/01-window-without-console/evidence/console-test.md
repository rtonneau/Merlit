# Console test, ticket 01

Machine: Windows 11 Pro, version 10.0.26100.9711 (24H2 line). Debug build of `merlit.exe`
with the manifest `consoleAllocationPolicy` = `detached` (crates/merlit/build.rs).

## Probe (probe.rs, detached.manifest)

A 20-line console program, built plain and with the manifest, writes `GetConsoleWindow()` and
`GetConsoleProcessList()` to a file.

| How it was started | plain | with `detached` manifest |
|---|---|---|
| `Start-Process` (no console parent, as an icon or Explorer start) | console window 20385812, conhost.exe child, 1 process on it | console window 0, no conhost child, 0 processes on a console, stdout handle 0 |
| from a `cmd` console (a terminal) | console window, 2 processes, stdout valid | console window, 2 processes, stdout valid (the console is shared as before) |
| piped by the test harness | shared console, stdout is the pipe | same |

So the manifest removes the console of an icon start and leaves the terminal case unchanged.

## The real binary

`Start-Process target\debug\merlit.exe app --data tests\fixture --port 7991`, 5 s later:

- process alive; main window title `Merlit`; the only child process is `msedgewebview2.exe`
  (no `conhost.exe`, no console window);
- `GET /api/health` answers on 127.0.0.1:7991;
- `app-window.png`, `app-paper.png`: the Dashboard library and a paper view in the window, with
  the Merlit icon in the title bar (taken with PrintWindow);
- `CloseMainWindow()`: the process exits within 3 s and the server stops answering.

Not seen: a paper with math, tables and its PDF (the fixture has no PDF); a Windows before 24H2
(the fallback, `leave_own_console`, is the code already used by `merlit setup`); macOS.
