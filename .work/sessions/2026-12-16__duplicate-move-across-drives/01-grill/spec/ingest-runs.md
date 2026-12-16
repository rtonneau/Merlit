## MODIFIED Requirements

### Requirement: Move a duplicate out of the base

`merlit ingest duplicate FOLDER` SHALL move the new folder of a duplicate out of `papers/` into the state folder, also when that is on another drive, and SHALL take only a plain folder name.

#### Scenario: Duplicate folder moves out

- WHEN a paper folder is given
- THEN it is moved to the state folder and no longer in `papers/`

#### Scenario: State folder on another drive

- WHEN the state folder is on another drive than the Data root
- THEN the folder is copied there, each file is compared with its original, and only then is the original removed

#### Scenario: Move that fails keeps the paper

- WHEN the folder cannot be copied
- THEN the command fails with the reason, the folder in `papers/` is whole and no partial copy is left

#### Scenario: Path-like names are refused

- WHEN the name has a separator, a parent reference or a drive
- THEN the command refuses and nothing outside `papers/` is moved
