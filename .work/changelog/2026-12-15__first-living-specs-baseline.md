---
bump: minor
floor: minor
---
- New `merlit setup` chooses your library folder (the Data root): a folder window on Windows and macOS, typed questions without a desktop. A new or empty folder becomes a library, an existing library is used unchanged, and a folder with other files is never touched: setup offers a `Merlit-data` subfolder in it. `merlit setup --data <path>` asks nothing.
- The MSI asks for the library folder: **Finish** on its last page opens the `merlit setup` window, on upgrades too. Cancelling keeps the current folder and leaves Merlit installed.
- A silent MSI install keeps the current folder, or sets the one given as `MERLITDATA="<full path>"`; an unusable folder fails it (exit code 1603) and undoes the install.
- `dashboard/install.ps1` and `dashboard/update.ps1` ask for the library folder once per run. `-Data <path>` skips the question and saves that folder (`update.ps1` used it for that run only before); `-SkipSetup` (install) and `-SkipData` (update) leave the question out.
- `merlit doctor` names `merlit setup` as the fix when no usable library folder is set.
