# Data root

## Purpose

The Data root is the one folder, outside git, that holds the whole library. This spec says how every tool finds it, how one is made and refreshed, what stays per machine, and how two runs avoid working on it at once.

## Requirements

### Requirement: Find the Data root

Every command SHALL take the Data root from `--data`, else from the `MERLIT_DATA` variable, else from `data_root` in the User config, and SHALL stop with an error that names these three ways when none is set.

#### Scenario: Flag comes first

- WHEN a command is given `--data` and `MERLIT_DATA` is set and the User config names a folder
- THEN the command uses the folder given with `--data`

#### Scenario: Variable comes before the config

- WHEN `MERLIT_DATA` is set, there is no `--data`, and the User config names another folder
- THEN the command uses the folder of `MERLIT_DATA`

#### Scenario: Config is the last resort

- WHEN there is no `--data` and no `MERLIT_DATA`, and the User config names a folder
- THEN the command uses the folder of the User config

#### Scenario: Nothing names a Data root

- WHEN there is no `--data`, no `MERLIT_DATA` and no `data_root` in the User config
- THEN the command fails with an error that names `--data`, `MERLIT_DATA` and the command that sets the folder

#### Scenario: Setting the folder keeps other settings

- WHEN the Data root is set while the User config already holds other keys
- THEN `data_root` is written and the other keys are kept

### Requirement: Make a Data root

`merlit data init` SHALL make a Data root in a missing or empty folder, build its generated files, and name it in the User config. It SHALL refuse a folder that is not empty or is already a Data root, and SHALL change nothing then.

#### Scenario: New Data root passes the check

- WHEN `data init` runs on a missing or empty folder
- THEN the folder holds the template files, the standard folders, the tag and author lists and the generated files
- THEN the User config names it as the Data root and `check` reports no problem

#### Scenario: Folder with other files is refused

- WHEN `data init` runs on a folder that holds other files
- THEN it fails saying the folder is not empty and the User config is left unchanged

#### Scenario: Existing Data root is refused

- WHEN `data init` runs on a folder that is already a Data root
- THEN it fails saying the folder is already a Data root

### Requirement: Refresh the template files only

`merlit data update` SHALL rewrite the template files of a Data root that differ from the ones in the program, and SHALL NOT touch any other file.

#### Scenario: Changed or missing template is restored

- WHEN a template file was edited or deleted and `data update` runs
- THEN it rewrites or recreates that file and lists it

#### Scenario: Nothing to do writes nothing

- WHEN every template file is current and `data update` runs
- THEN it says the files are up to date and writes nothing

#### Scenario: Papers and lists are left alone

- WHEN a Data root holds papers, notes, tasks and a tag list and `data update` runs
- THEN only template files can change

#### Scenario: Folder without the marker is refused

- WHEN `data update` runs on a folder that has no Data root marker
- THEN it fails saying the folder is not a Data root and writes nothing

### Requirement: Keep machine state outside the Data root

Per-machine state SHALL live in a state folder outside the Data root, with one sub-folder for each Data root, so that two Data roots never share caches, runs or selections.

#### Scenario: Each Data root has its own state

- WHEN a state path is asked for two different Data roots
- THEN the two paths differ and both lie under the state folder

#### Scenario: Same Data root gives the same path

- WHEN a state path is asked twice for the same Data root
- THEN the same path is returned

### Requirement: Read the machine's own settings

Machine settings SHALL be read from `env/<computer name>/settings.toml` in the Data root, so each desktop has its own file. A missing file SHALL mean default settings and an unreadable one SHALL be an error.

#### Scenario: Missing file means defaults

- WHEN the settings file of the machine does not exist
- THEN every setting has its default value

#### Scenario: Unreadable file is an error

- WHEN the settings file is not valid TOML
- THEN reading the settings fails and says the file cannot be read

#### Scenario: Each machine reads its own file

- WHEN two machines have different settings files in the same Data root
- THEN each machine sees only the values of its own file

### Requirement: One run at a time

A Batch or an Ingest run SHALL take the lock of the Data root before starting and SHALL refuse to start while another run holds it, naming the holder. The lock SHALL be released when the run ends.

#### Scenario: Lock names its holder and is released

- WHEN a run takes the lock and later ends
- THEN the lock holds the machine, the kind of run, the start time and the process while it runs
- THEN the lock is gone after the run

#### Scenario: Second start is refused

- WHEN a run starts while another holds the lock
- THEN it is refused with the holder named and the lock stays in place

#### Scenario: Stale lock of this machine is reclaimed

- WHEN the lock belongs to this machine and its process is gone
- THEN a new run reclaims the lock and warns that it was stale

#### Scenario: Lock of another machine is kept

- WHEN the lock belongs to another machine, even if its process looks gone
- THEN a new run is refused and the lock is removed only by the forced unlock

#### Scenario: Batch refuses while locked

- WHEN a Batch is started while another desktop holds the lock
- THEN the Batch does not run and names the holder

### Requirement: Move an old checkout into a Data root

`merlit data migrate` SHALL copy the data of an old checkout and its PDF store into a Data root, verify the copy, and keep the sources unless asked to delete them. It SHALL refuse a target that is neither empty nor a Data root.

#### Scenario: Copy is verified and sources are kept

- WHEN `data migrate` runs without the delete flag
- THEN the data files are in the Data root byte for byte, the check passes and the sources are still there

#### Scenario: Target with other files is refused

- WHEN the target folder holds files and is not a Data root
- THEN migrate fails and copies nothing
