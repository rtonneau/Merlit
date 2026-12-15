# Authors

## Purpose

The authors of the base are the names the cards list, completed with the details of `authors.toml`: full name, ORCID, affiliation and e-mail. This spec owns how the list is built, the layout of the details file, the proposals fetched from OpenAlex and Crossref, and the effect of the user's edits. The checks of the file belong to `base-check` and the author tables of the database to `generated-files`.

## Requirements

### Requirement: Authors come from the cards

The author list SHALL hold each name that a card lists, as the card writes it with its white space collapsed, with the cards that list it, and each name of `authors.toml` that no card lists, marked as unused. Two spellings are never merged.

#### Scenario: Names are listed with their papers

- WHEN cards list authors
- THEN each name appears once, with the key and folder of each card that lists it, and a card that lists a name twice counts once

#### Scenario: Full name follows the bibliography

- WHEN the bibliography entry of a card has an author at the same position whose surname matches the card's, ignoring accents, case and punctuation
- THEN that author's full name belongs to the name

#### Scenario: Longest full name wins

- WHEN several papers give different full names for one name
- THEN the longest wins, then the alphabetically first, and a surname that does not match gives none

#### Scenario: Details of the file win

- WHEN `authors.toml` has an entry for a listed name
- THEN its full name, ORCID, affiliation, e-mail and their sources are the ones shown

#### Scenario: Unused entry is still listed

- WHEN an entry of `authors.toml` is listed by no card
- THEN it appears with no paper and marked unused, and an entry with no field is not an author

#### Scenario: Surnames ignore initials and accents

- WHEN a card name ends in initials, such as `da Silva G.` or `Jay-Gerin J.-P.`
- THEN its surname is what precedes them, and the comparison folds accents and case

### Requirement: The details file has one canonical layout

`authors.toml` SHALL hold one table per author, named as the cards write the name, with only the fields full name, ORCID, ORCID source, affiliation, affiliation source and e-mail, each a string. A missing file SHALL mean no details, and a file that cannot be read SHALL give no details to the list and an error to every command that writes.

#### Scenario: Entries are read with their fields

- WHEN a file has entries with some empty fields and an entry with none
- THEN empty fields are dropped, and the empty entry counts as an author only to the validation

#### Scenario: Unknown field or wrong type is refused

- WHEN a file is not valid TOML, has an unknown field, has a value that is not a string or has a name that is not a table
- THEN the reader says which, and the list shows no details

#### Scenario: Missing file means no details

- WHEN there is no `authors.toml`
- THEN there is no detail, no error, and `merlit authors dump` creates nothing

#### Scenario: Dump writes the canonical layout

- WHEN `merlit authors dump` rewrites a hand-written file
- THEN it writes the header, the entries sorted by name, the fields in their fixed order, quoted strings, with empty fields and entries left out, and a second dump says `unchanged`

#### Scenario: Dump leaves a malformed file alone

- WHEN the file cannot be read
- THEN the command exits 1 with the reason and the file is not changed

#### Scenario: Validate counts the authors and each error

- WHEN `merlit authors validate` runs
- THEN it prints one `ERROR` line for each error, then the number of authors and of errors, and exits 1 when there is an error

### Requirement: Fetch proposes details from OpenAlex and Crossref

`merlit authors fetch` SHALL ask OpenAlex and Crossref about the DOI of each card and propose ORCIDs, affiliations and full names for the authors whose surname matches, with each proposal's source and paper. It SHALL write no file, send only the DOI and its identification, and never propose an e-mail.

#### Scenario: Proposals carry their source

- WHEN the services know a card's DOI
- THEN each proposal names the author, the field, the current value, the proposed value, the source and the paper

#### Scenario: Fetch writes no file and proposes no e-mail

- WHEN `merlit authors fetch` runs
- THEN no file changes, only the DOIs of the cards are sent to the services, and no proposal is an e-mail

#### Scenario: Crossref ORCID wins

- WHEN both services give an ORCID for an author
- THEN Crossref's is proposed, and OpenAlex's is used when Crossref has none

#### Scenario: Invalid ORCID is ignored

- WHEN a service gives an ORCID with a wrong checksum
- THEN nothing is proposed for it

#### Scenario: Different ORCIDs are a conflict

- WHEN two papers give different ORCIDs for one name
- THEN no ORCID is proposed and the conflict lists each ORCID with its source and papers, and the same ORCID twice is no conflict

#### Scenario: Value already held is not proposed

- WHEN a proposed value equals the current one
- THEN it is not proposed, and a different current value is shown beside the proposal

#### Scenario: Affiliation comes from the most recent paper

- WHEN an author has papers of several years
- THEN the affiliation of the most recent paper that has one is proposed, as institutions with their countries, or as the raw string when there is none

#### Scenario: Full name is proposed only when none is held

- WHEN the entry or the bibliography already gives a full name
- THEN none is proposed, and a service's garbled name falls back to the other service's

#### Scenario: Errors are listed and the run goes on

- WHEN one service fails, a DOI is unknown, or a card has no DOI
- THEN the failure is listed with its service and DOI, the other service and cards are still used, and a card without a DOI is not asked

### Requirement: Edits keep the cards, the file and the database in step

Saving an author's details SHALL validate every field, give a changed ORCID or affiliation the source `manual`, write `authors.toml` canonically and rebuild the records database only. A rename SHALL rewrite the `authors:` line of every card that lists the name, and the three SHALL be written together or put back as they were.

#### Scenario: Bad values are refused naming the field

- WHEN an ORCID has a wrong shape or checksum, an e-mail is not `local@domain.tld`, or a value is not one line
- THEN the save is refused, naming the field, and nothing is written

#### Scenario: Save sets the source and rebuilds the database only

- WHEN valid details are saved
- THEN the ORCID is stored in upper case with its source `manual`, `authors.toml` is written canonically, the database is rebuilt, and the cards, the index and the bibliography are untouched

#### Scenario: Rename rewrites each card

- WHEN an author is renamed
- THEN only the `authors:` line of each card that lists it changes, comments and line endings kept, the entry moves with the name, and the index, the bibliography and the database are rebuilt

#### Scenario: Rename onto an existing author is a merge

- WHEN the new name is another author's
- THEN the user is shown the merge first, the target's non-empty fields win, its empty ones are filled, and different ORCIDs or e-mails refuse the merge whatever the request says

#### Scenario: Entry is deleted unless a card uses it

- WHEN the user deletes an entry whose name a card lists
- THEN it is refused with the number of papers, and an entry no card lists is removed

#### Scenario: Failed rebuild puts everything back

- WHEN a rebuild fails after the files were written
- THEN `authors.toml`, the cards and the database are put back as they were, and a file the save created is removed

#### Scenario: Edits are refused while they would race

- WHEN an Ingest run is live, or `authors.toml` cannot be read
- THEN the edit is refused and nothing is written

#### Scenario: Accepted proposals are written all or nothing

- WHEN the user accepts proposals
- THEN each value is written with its source, a later proposal replaces an earlier value, and one bad proposal (unknown author, bad value, unknown source, the same field twice, or none at all) refuses the whole batch
