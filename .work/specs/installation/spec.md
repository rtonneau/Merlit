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

The MSI SHALL install `merlit` for all users of a Windows machine, in `Program Files` unless the user chooses another folder, add it to the system `PATH` unless the user leaves that out, and appear among the installed apps.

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

On Windows, `dashboard/install.ps1` SHALL build the Dashboard and install `merlit` from a checkout into the user's `.cargo\bin`, and SHALL stop at the first step that fails.

#### Scenario: Source install

- WHEN the user runs the script with Node.js and Rust present
- THEN the Dashboard is built, `merlit` is installed with it inside, and the script prints where it is

#### Scenario: Missing tool stops the script

- WHEN `npm` or `cargo` is not found
- THEN the script stops before doing anything and names what to install

#### Scenario: Program that is not on PATH is warned about

- WHEN `merlit` is installed but not found on `PATH`
- THEN the script warns and names the folder to add

#### Scenario: Pull before and start after

- WHEN the script is given `-Pull` or `-Run`
- THEN it first updates the checkout, only by fast-forward, or starts the Dashboard at the end

### Requirement: The update script renews a source install

On Windows, `dashboard/update.ps1` SHALL reinstall `merlit` through the install script and then refresh the template files of the Data root with the new program. It SHALL refuse to start while a `merlit` process runs, unless told to stop it.

#### Scenario: Running merlit refuses the update

- WHEN a `merlit` process runs, such as the Dashboard or an agent's tools
- THEN the script stops before changing anything and lists the processes

#### Scenario: Running merlit is stopped on request

- WHEN the script is given `-StopRunning`
- THEN it stops those processes and goes on

#### Scenario: Templates are refreshed

- WHEN `merlit` is reinstalled
- THEN the template files of the Data root in use, or of the one given with `-Data`, are refreshed, and `-SkipData` leaves them

#### Scenario: Failed refresh only warns

- WHEN the templates cannot be refreshed, as when no Data root is set
- THEN the script warns, says how to do it later, and the new `merlit` stays installed

#### Scenario: Summary compares the builds

- WHEN the script ends
- THEN it prints the build before and after, says when they are the same, and shows the changelog's lines about upgrading
