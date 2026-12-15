# Generated files

## Purpose

`INDEX.md`, `library.bib`, `records.sql` and `records.sqlite` are written from the papers by `merlit build`, never by hand, and `merlit check` compares them with a fresh build. This spec says what they hold and when they are refused or rewritten.

## Requirements

### Requirement: The index lists every card

`merlit build index` SHALL write `INDEX.md` with one row for each card, sorted by year then key, and SHALL escape the characters that would break a table row.

#### Scenario: Rows are sorted by year then key

- WHEN the base holds cards of the same year
- THEN their rows are in key order within the year

#### Scenario: Pipe in a title is escaped

- WHEN a title holds a pipe character
- THEN the row shows it escaped and links to the card

### Requirement: The bibliography follows the cards

`merlit build bib` SHALL write one `library.bib` entry for each card with the card's key, keep the fields of an existing entry that the card does not give, and drop an entry that has no card. Only the fields named with `--card-wins` SHALL take the card's value over the existing entry.

#### Scenario: One entry per card

- WHEN the base holds two cards
- THEN the bibliography holds two entries with the cards' keys

#### Scenario: Other fields are kept

- WHEN an existing entry has fields the card lacks
- THEN they stay, and an entry with no card is dropped

#### Scenario: Card wins only the named fields

- WHEN the card differs from the entry and fields are named with the card-wins option
- THEN those fields take the card's value and the other fields stay

#### Scenario: Bad card-wins arguments are refused

- WHEN the card-wins option names an unknown card or field, or no field
- THEN the command fails with a usage error and the bibliography is unchanged

### Requirement: The records database follows the records

`merlit build db` SHALL write `records.sql` and `records.sqlite` from the records, authors and figures of every paper, with the same bytes for the same base, and SHALL write nothing when a records file or the author list has an error.

#### Scenario: Same base gives the same bytes

- WHEN the database is built twice, in one process or in two
- THEN both files are identical each time

#### Scenario: Both files are written

- WHEN the command runs on a valid base
- THEN `records.sql` and `records.sqlite` hold the same content

#### Scenario: Base without records gives an empty database

- WHEN no paper has records
- THEN the database is built and its records table is empty

#### Scenario: Invalid records write nothing

- WHEN a records file has an error
- THEN the command fails naming the file and line and writes neither file

#### Scenario: Malformed author list writes nothing

- WHEN the author list is not valid TOML
- THEN the command fails naming it and writes no file

### Requirement: Rebuilding is stable and safe

Each build step SHALL give the same file when run again on an unchanged base, and SHALL refuse a card or bibliography that is not UTF-8 text without writing.

#### Scenario: Rebuild gives the same files

- WHEN the index and the bibliography are built twice
- THEN the second run leaves both files byte for byte as they were

#### Scenario: Text that is not UTF-8 is refused

- WHEN a card or the bibliography is not valid UTF-8
- THEN the build fails and the file is not written

### Requirement: The check compares with a fresh build

`merlit check` SHALL report a generated file that is missing or differs from a fresh build, and SHALL name the command that rebuilds it.

#### Scenario: Hand edit is reported

- WHEN `INDEX.md` or `library.bib` was edited by hand
- THEN the check fails saying it differs from a fresh build

#### Scenario: Missing file is reported

- WHEN a generated file was removed
- THEN the check fails saying it is missing

#### Scenario: Card changed without a rebuild is reported

- WHEN a card changes and the index is not rebuilt
- THEN the check fails about `INDEX.md`

#### Scenario: Stale records database is reported

- WHEN a record changes after the database was built
- THEN the check reports that `records.sql` and `records.sqlite` differ

#### Scenario: Missing records database is reported

- WHEN a paper has records and the database files are missing
- THEN the check reports both as missing and names the build command
