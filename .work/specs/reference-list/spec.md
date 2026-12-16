# Reference List

## Purpose

Listed references are the works the user cites that have no paper in the base. This spec says how they are added, kept apart from the papers and edited.

## Requirements

### Requirement: Works without a paper are kept as Listed references

Merlit SHALL keep Listed references in `references.bib` of the Data root, each with a unique key that no card uses, and SHALL never write them to `library.bib`.

#### Scenario: Added by DOI

- WHEN the user enters a DOI
- THEN the details from Crossref are shown and saved on confirmation

#### Scenario: Found by title

- WHEN the user searches Crossref by title or author
- THEN candidates are listed and the chosen one is saved

#### Scenario: Typed by hand

- WHEN the user fills the form for a work without DOI
- THEN it is saved once its type's required details are given

#### Scenario: Imported from a file

- WHEN the user imports a BibTeX or RIS file
- THEN a preview lists new, duplicate and unreadable entries, and only the confirmed new ones are saved

#### Scenario: Crossref cannot be reached

- WHEN a lookup fails
- THEN the reason is shown, nothing is saved, and typing by hand stays possible

### Requirement: A work is listed once

Merlit SHALL refuse to add a Listed reference that matches a paper or another Listed reference by DOI, and SHALL warn about one with the same title and year.

#### Scenario: Paper already in the base

- WHEN the DOI belongs to a paper of the base
- THEN nothing is added and the paper is shown instead

#### Scenario: Ingested paper takes over

- WHEN a paper with the DOI of a Listed reference enters the base
- THEN citations use the paper's details from the next Update, and the References view offers to remove the Listed reference

### Requirement: Listed references have their own view

The Dashboard SHALL show Listed references in a References view, where the user adds, edits, imports and removes them, and SHALL keep them out of the Library.

#### Scenario: Removal asks first

- WHEN the user removes a Listed reference
- THEN Merlit asks first and says that documents citing it keep their own copy

#### Scenario: Change made elsewhere is not overwritten

- WHEN `references.bib` changed on disk since the view read it
- THEN saving is refused, the new content is shown and the user's input is kept
