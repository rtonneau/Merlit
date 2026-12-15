# Installation

## Purpose

Merlit is installed as one program, `merlit`, which holds the Dashboard. This spec says how it gets on a machine, by a one-line installer, the MSI or the source scripts, how `merlit doctor` checks the machine, and how an installed copy is updated. Making, finding and refreshing a Data root is in `data-root`.

## Requirements

### Requirement: One program is the whole install

Merlit SHALL be one program with the Dashboard inside. A release SHALL offer ready-made builds for Windows (x64) and macOS (Intel and Apple silicon) that need neither Rust nor Node.js.

#### Scenario: Dashboard comes with the command

- WHEN `merlit` is installed
- THEN `merlit dashboard` is one of its commands, with no other program to install

#### Scenario: Version names the build

- WHEN the user runs `merlit --version`
- THEN it prints the version and an identifier of the build

#### Scenario: Release offers the installers

- WHEN a release is published
- THEN it holds the MSI, the PowerShell installer, the shell installer and an archive for each supported system

### Requirement: A one-line installer installs for the user

The PowerShell installer (Windows) and the shell installer (macOS) SHALL put `merlit` in the current user's `.cargo/bin` folder, add that folder to the user's `PATH`, and leave the receipt that lets the copy update itself.

#### Scenario: Windows one-line install

- WHEN the user runs the PowerShell command of the install guide
- THEN `merlit` is in `.cargo\bin` of the user's folder and a new terminal finds it

#### Scenario: macOS one-line install

- WHEN the user runs the shell command of the install guide
- THEN the build for the machine's processor is in `~/.cargo/bin` and a new terminal finds it

#### Scenario: Pre-release is asked for by its tag

- WHEN the user runs the command as given
- THEN the newest full release is installed, and a pre-release only when the command names its tag

### Requirement: The MSI installs for the machine

The MSI SHALL install `merlit` for all users of a Windows machine, in `Program Files` unless the user chooses another folder, add it to the system `PATH` unless the user leaves that out, and appear among the installed apps. Its wizard SHALL end by asking for the library folder of the user who started it, and a silent install SHALL take that folder from the `MERLITDATA` property only.

#### Scenario: MSI install with the defaults

- WHEN the user runs the MSI and keeps its choices
- THEN `merlit` is in `Program Files\merlit\bin`, a new terminal finds it, and it is listed among the installed apps

#### Scenario: PATH can be left out

- WHEN the user leaves out the `PATH` part
- THEN the program is installed and the system `PATH` is unchanged

#### Scenario: Newer MSI replaces the older

- WHEN an MSI of a newer version is run over an installed one
- THEN the new version replaces the old one

#### Scenario: Older MSI is refused

- WHEN an MSI of an older version is run over a newer one
- THEN it stops, saying that a newer version is installed

#### Scenario: Uninstall keeps the base

- WHEN the user uninstalls `merlit` from the installed apps
- THEN the program and its `PATH` entry are removed and the Data root is untouched

#### Scenario: Wizard asks for the library folder

- WHEN the user clicks Finish on the last page of the wizard, after a first install or an upgrade
- THEN the window of `merlit setup` opens as that user, starting from the folder set now, if any

#### Scenario: Folder choice never undoes an interactive install

- WHEN the user cancels the folder window, or the choice fails
- THEN `merlit` stays installed and the previous setting is kept

#### Scenario: Repair and uninstall do not ask

- WHEN the MSI repairs, changes or uninstalls `merlit`
- THEN the library folder is not asked for and its setting is kept

#### Scenario: Silent install sets the given folder

- WHEN the MSI is installed silently with `MERLITDATA` set to the full path of a folder that is missing, empty or already a Data root
- THEN that folder is the library folder of the installing user, made a Data root if it was not one

#### Scenario: Silent install with an unusable folder is rolled back

- WHEN the MSI is installed silently with `MERLITDATA` set to a folder that setup refuses
- THEN msiexec exits with 1603, `merlit` is not left installed, the log gives the reason, and the folder and the setting are unchanged

#### Scenario: Folder given to the wizard is not asked for

- WHEN the wizard is started with `MERLITDATA` set
- THEN Finish uses that folder without asking, and a refused folder leaves `merlit` installed and the setting unchanged

### Requirement: The doctor checks the setup

`merlit doctor` SHALL print one line for each check, marked ok, warn or fail: the program, the Data root, the state folder, the `claude` command and each API key. A line that is not ok SHALL be followed by how to fix it, and only a missing or unusable Data root SHALL make the command fail.

#### Scenario: Ready setup passes

- WHEN the Data root is set and valid
- THEN its line and the state folder's are ok and the command exits 0

#### Scenario: Missing Data root fails

- WHEN no Data root is set
- THEN its line is marked fail with a fix, and the command exits with an error

#### Scenario: Folder that is no Data root fails

- WHEN the folder set does not hold the marker of a Data root
- THEN its line is marked fail with a fix, and the command exits with an error

#### Scenario: Missing key only warns

- WHEN an optional API key is not set
- THEN its line is a warning with its fix, and the command does not fail for it

#### Scenario: Missing claude or state folder only warns

- WHEN the `claude` command is not found, or the state folder cannot be written
- THEN that line is a warning with its fix, and the command does not fail for it

#### Scenario: No key is printed

- WHEN an API key is set
- THEN its line says so and the output never holds its value

### Requirement: An installed copy updates itself

`merlit self-update` SHALL replace a copy made by a one-line installer with the newest release. With `--check` it SHALL only say whether there is one. Any other copy SHALL be left as it is, and the user told how to update it.

#### Scenario: Newer release is installed

- WHEN a newer release exists
- THEN it is installed in place, and the output gives its version and the command that refreshes the templates of the Data root

#### Scenario: Check installs nothing

- WHEN `merlit self-update --check` runs
- THEN it says whether a newer release exists and changes nothing

#### Scenario: Newest copy stays

- WHEN the copy is already the newest release
- THEN the command says so and exits 0

#### Scenario: Copy without a receipt is told how to update

- WHEN the copy comes from the MSI or from the sources, so that it has no receipt
- THEN nothing is installed, the output says how to update with a link to the releases, and the command exits 0

#### Scenario: Failed update says why

- WHEN the releases cannot be reached or the update fails
- THEN the command prints the reason and exits 1

### Requirement: The install script builds from the sources

On Windows, `dashboard/install.ps1` SHALL build the Dashboard and install `merlit` from a checkout into the user's `.cargo\bin`, SHALL stop at the first step that fails, and SHALL then run `merlit setup` to choose the library folder.

#### Scenario: Source install

- WHEN the user runs the script with Node.js and Rust present
- THEN the Dashboard is built, `merlit` is installed with it inside, and the script prints where it is

#### Scenario: Missing tool stops the script

- WHEN `npm` or `cargo` is not found
- THEN the script stops before doing anything and names what to install

#### Scenario: Program that is not on PATH is warned about

- WHEN `merlit` is installed but not found on `PATH`
- THEN the script warns and names the folder to add, and skips the library setup with a hint to run `merlit setup` later

#### Scenario: Pull before and start after

- WHEN the script is given `-Pull` or `-Run`
- THEN it first updates the checkout, only by fast-forward, or starts the Dashboard at the end, after the library setup

#### Scenario: Install asks for the library folder

- WHEN the script ends the install and `-Data` is not given
- THEN it runs `merlit setup` once, which asks for the library folder, and a cancel does not make the script fail

#### Scenario: Given folder skips the question

- WHEN the script is given `-Data <path>`
- THEN it runs `merlit setup --data <path>` without asking, and a folder that setup refuses fails the script with the reason while the installed `merlit` stays installed

#### Scenario: Setup can be left out

- WHEN the script is given `-SkipSetup`
- THEN it does not run `merlit setup`

### Requirement: The update script renews a source install

On Windows, `dashboard/update.ps1` SHALL reinstall `merlit` through the install script, which asks once for the library folder, and then refresh the template files of the library folder chosen with the new program. It SHALL refuse to start while a `merlit` process runs, unless told to stop it.

#### Scenario: Running merlit refuses the update

- WHEN a `merlit` process runs, such as the Dashboard or an agent's tools
- THEN the script stops before changing anything and lists the processes

#### Scenario: Running merlit is stopped on request

- WHEN the script is given `-StopRunning`
- THEN it stops those processes and goes on

#### Scenario: Templates are refreshed

- WHEN `merlit` is reinstalled
- THEN the question about the library folder is asked once per run, or skipped with `-Data <path>`, which also saves that folder, and the template files of the folder chosen are refreshed, while `-SkipData` skips the question and leaves the templates

#### Scenario: Failed refresh only warns

- WHEN the templates cannot be refreshed, as when no library folder is set after a cancel
- THEN the script warns that the refresh was skipped, says how to do it later, and the new `merlit` stays installed

#### Scenario: Summary compares the builds

- WHEN the script ends
- THEN it prints the build before and after, says when they are the same, and shows the changelog's lines about upgrading

### Requirement: Merlit has an app icon

An installed copy SHALL have an icon that starts the app: a Start menu entry on Windows, `Merlit.app` in the user's `Applications` folder on macOS. Creating it SHALL need no rights beyond those of the install.

#### Scenario: MSI adds the Start menu entry

- WHEN the MSI installs `merlit`
- THEN the Start menu has a Merlit entry that starts the app

#### Scenario: MSI uninstall removes its entry

- WHEN the user uninstalls the MSI copy
- THEN its Start menu entry is gone

#### Scenario: Setup adds the Windows entry

- WHEN `merlit setup` runs for a copy that the MSI did not install
- THEN the user's Start menu has a Merlit entry that starts that copy

#### Scenario: Setup adds the macOS app

- WHEN `merlit setup` runs on macOS
- THEN `~/Applications/Merlit.app` starts that copy

#### Scenario: Setup again makes no duplicate

- WHEN `merlit setup` runs again
- THEN there is still one Merlit icon, and it starts the current copy

#### Scenario: Icon failure keeps the install

- WHEN the icon cannot be created
- THEN setup warns, and the install and the library folder are kept
