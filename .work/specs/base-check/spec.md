# Base check

## Purpose

`merlit check` reads the Data root, never a PDF, and reports everything that breaks the rules of the library. This spec says what it expects of the papers, the cards, the tag list, the page markers, the tasks, the issues and the synthesis pages, and how it reports. The rules of `records.yaml` and `figures.yaml` belong to their own specs, and the generated files to `generated-files`; here the check only reports their violations.

## Requirements

### Requirement: Papers live flat and complete

The check SHALL treat each sub-folder of `papers/` as one paper folder holding a `card.md`, a `.lite.md` named after the folder and an `assets/` folder, and SHALL report a missing `papers/` folder, a legacy topic folder, and paper folders placed outside `papers/`.

#### Scenario: Fixture base passes

- WHEN the check runs on a base of one complete paper
- THEN it reports no error and counts one paper

#### Scenario: Missing papers folder

- WHEN the base has no `papers/` folder
- THEN the check reports it and counts no paper

#### Scenario: Legacy topic folder is reported

- WHEN a topic folder sits at the root next to `papers/`
- THEN the check names it as a legacy topic folder

#### Scenario: Paper folder outside papers is reported

- WHEN a paper folder sits in another folder of the root
- THEN the check says it must be under `papers/`

#### Scenario: Text must be named after the folder

- WHEN the `.lite.md` of a paper has another name than its folder
- THEN the check reports the missing text named after the folder

#### Scenario: Missing assets folder is reported

- WHEN a paper has no `assets/` folder
- THEN the check reports it

### Requirement: Cards have their fields

The check SHALL require in each card the fields `key`, `title`, `authors`, `year`, `added`, `doi`, `tags` and `type`, a key of the form `Author_Year` with an optional lowercase letter that no other card uses, and an `added` date that is a real date written YYYY-MM-DD. It SHALL refuse the obsolete `topic` field.

#### Scenario: Missing field is reported

- WHEN a card lacks a required field
- THEN the check names the card and the field

#### Scenario: Empty tag list counts as missing

- WHEN a card gives an empty list of tags
- THEN the check reports the missing field `tags`

#### Scenario: Bad added date is reported

- WHEN `added` is not a real date written YYYY-MM-DD
- THEN the check reports the bad date

#### Scenario: Bad key shape is reported

- WHEN a card key does not have the form `Author_Year`
- THEN the check reports the key shape

#### Scenario: Duplicate key is reported

- WHEN two cards give the same key
- THEN the check reports the duplicate and names the first card

#### Scenario: Obsolete topic is refused

- WHEN a card still has a `topic` field
- THEN the check says the first tag is the Primary tag and the line must go

### Requirement: Tags come from the tag list

Each tag of a card SHALL be one of `tags.toml`, a `[tags]` table of kebab-case names with text descriptions. An empty table SHALL be valid; a missing or malformed list SHALL be reported.

#### Scenario: Unknown tag is reported

- WHEN a card uses a tag that `tags.toml` lacks
- THEN the check names the card and the tag

#### Scenario: Unusable tag list is reported

- WHEN `tags.toml` is missing, is not valid TOML, has a name that is not kebab-case or a description that is not text
- THEN the check reports the file

#### Scenario: Empty tag table is valid

- WHEN `tags.toml` holds an empty `[tags]` table
- THEN the list is accepted, and a card tag it lacks is still an error

### Requirement: Page markers are in order

Each `.lite.md`, and each supplement text `<folder>.si.lite.md`, SHALL carry `<!-- page N -->` markers with N from 1 up, strictly increasing. A supplement text SHALL be named after its folder.

#### Scenario: Missing markers are reported

- WHEN a text has no page marker
- THEN the check reports it and names the rebuild command

#### Scenario: Markers must increase

- WHEN a marker repeats or goes below the one before it
- THEN the check reports that the markers must be strictly increasing

#### Scenario: Gaps are allowed

- WHEN the markers jump from page 1 to page 9
- THEN the check accepts the text

#### Scenario: Malformed marker is rejected

- WHEN a marker is not a number, or is page 0
- THEN the check reports it with its line

#### Scenario: Supplement markers are checked

- WHEN the supplement text has no marker or markers out of order
- THEN the check reports them in the supplement file

#### Scenario: Supplement is named after the folder

- WHEN a supplement text carries another name than its folder
- THEN the check says it must be named after the folder

### Requirement: Tasks and issues follow their format

Each file of `tasks/` and `issues/` other than `README.md` SHALL follow the format of its README. A task needs frontmatter with `status`, `paper`, `allowed`, `done`, an integer `ocr_pages` of 0 or more and a body. An issue needs `status`, `paper` and a body, and may give one `task` and a `severity`. An issue SHALL hold a `## Decision` section only once it is not open.

#### Scenario: Task without frontmatter is reported

- WHEN a task file has no frontmatter
- THEN the check names it

#### Scenario: Task fields are checked

- WHEN a task lacks a field, has a bad status, gives a list field as plain text or a bad `ocr_pages`, or has an empty body
- THEN the check names the task and the field

#### Scenario: Issue without frontmatter is reported

- WHEN an issue file has no frontmatter
- THEN the check names it

#### Scenario: Issue fields are checked

- WHEN an issue lacks `status` or `paper`, has a bad status, a `task` that is not one value, a bad severity or an empty body
- THEN the check names the issue and the field

#### Scenario: Issue statuses are open, decided and done

- WHEN an issue has status open, decided or done
- THEN the check accepts each

#### Scenario: Issue severity is error or warning

- WHEN an issue gives the severity error or warning
- THEN the check accepts each

#### Scenario: Decision on an open issue is refused

- WHEN an open issue holds a `## Decision` section
- THEN the check says the section is on an open issue

#### Scenario: Decision section is one and not empty

- WHEN a decided issue holds an empty `## Decision` section or two of them
- THEN the check reports it

### Requirement: Synthesis pages cite what exists

Each `synthesis/*.md` other than `README.md` SHALL be named `<tag>_<question-slug>.md` with a tag of `tags.toml`, SHALL carry `tag:` (the same tag) and `question:` in its frontmatter, and SHALL cite only papers, records and pages that exist, each in a form of its README. Citations in code are ignored.

#### Scenario: Valid citations pass

- WHEN a page cites a record, an unverified record, a PDF page, the card or a supplement page that exist
- THEN the check reports nothing

#### Scenario: Citations in code are ignored

- WHEN a page shows a citation of an unknown paper in inline or fenced code
- THEN the check reports nothing

#### Scenario: Bad citations are reported

- WHEN a citation names an unknown paper or record, a page with no marker, a bad location, or is malformed
- THEN the check reports that one citation with the reason

#### Scenario: Verified state is marked

- WHEN a page cites an unverified record without the mark, or a verified one with it
- THEN the check says to add or drop `, unverified`

#### Scenario: Supplement citations are checked

- WHEN a page cites a supplement page that has no marker, or cites the supplement of a paper that has none
- THEN the check reports it

#### Scenario: Page name must give tag and question

- WHEN a page is not named `<tag>_<question-slug>.md` in lowercase with hyphens, or its prefix is not a tag
- THEN the check reports the bad name

#### Scenario: Frontmatter is required

- WHEN a page has no frontmatter, lacks `question`, names another tag than its prefix, or has a `topic` field
- THEN the check reports it

### Requirement: Other files are checked and reported under their paper

The check SHALL validate `authors.toml` and warn, without failing, about an author that no card lists. It SHALL report an OneDrive conflict copy of a file, and the errors of a paper's `records.yaml`, `figures.yaml` and `corrections.yaml`, each with its file path, and its line when it has one, under that paper.

#### Scenario: Bad author list is an error

- WHEN `authors.toml` is not valid TOML or gives an ORCID with a wrong checksum
- THEN the check reports it

#### Scenario: Unlisted author is a warning

- WHEN `authors.toml` has an author that no card lists
- THEN the check prints a warning and still passes

#### Scenario: Conflict copy is reported

- WHEN a file has a copy named after this or another machine, with an optional number, next to it
- THEN the check reports the copy, and leaves alone a name that has no original or only a hyphenated word

#### Scenario: Records error names file and line

- WHEN a `records.yaml` does not parse
- THEN the check reports one error under that paper naming the file and the line

#### Scenario: Figures error names file and line

- WHEN a `figures.yaml` breaks its schema
- THEN the check reports one error naming the file and the line

#### Scenario: Unreadable corrections are one failure

- WHEN `corrections.yaml` is not UTF-8
- THEN the check reports one failure that says the corrections were not checked

### Requirement: The report and the exit code

`merlit check` SHALL print one `ERROR` line per violation and then `FAILED: N problem(s) in M papers` with exit 1, or `OK: M papers checked` with exit 0. `--paper` SHALL keep the errors of one paper named by folder or key, `--added-since DATE` those of the papers whose `added` is on or after the date, and `--json` SHALL print the papers, the errors with their paper and kind, and the warnings. A file that is not UTF-8 SHALL be an error and not a stop.

#### Scenario: Clean base exits 0

- WHEN the base has no error
- THEN the check prints `OK` with the paper count and exits 0

#### Scenario: Errors exit 1

- WHEN the base has an error
- THEN the check prints an `ERROR` line for it and a `FAILED` line, and exits 1

#### Scenario: Paper is named by folder or key

- WHEN `--paper` gives a card key, an unknown name, or no value
- THEN the key is accepted, and the others are refused with exit 2

#### Scenario: Added-since keeps the new papers

- WHEN `--added-since` gives a date
- THEN only the errors of the papers added on or after it are reported and counted

#### Scenario: No paper added since the date fails

- WHEN no paper was added on or after the date
- THEN the check fails saying so

#### Scenario: Incompatible options are refused

- WHEN `--added-since` is combined with `--paper`, or is not a date
- THEN the check refuses with exit 2

#### Scenario: Json carries paper and kind

- WHEN the check runs with `--json`
- THEN the output holds the paper count, each error with its paper and kind, and the warnings

#### Scenario: Text that is not UTF-8 is an error

- WHEN a card or a task is not valid UTF-8
- THEN the check reports that file as not UTF-8 and goes on

### Requirement: The collections file is checked

`merlit check` SHALL check `collections.toml` when the Data root has one.

#### Scenario: Invalid collections file is an error

- WHEN the file cannot be parsed, two collections share an id, a parent is missing, smart or inside its own child, or a collection has both papers and filters
- THEN the check fails and names the collection and the reason

#### Scenario: Missing paper is a warning

- WHEN a collection lists a paper folder that does not exist
- THEN the check warns, naming the collection and the folder, and does not fail for it

### Requirement: The Listed references file is checked

`merlit check` SHALL check `references.bib` when the Data root has one.

#### Scenario: Invalid references file is an error

- WHEN the file cannot be parsed, or a key is used twice or by a card
- THEN the check fails and names the key or the line

#### Scenario: Reference that became a paper is a warning

- WHEN a Listed reference has the DOI of a paper
- THEN the check warns, naming both, and does not fail for it
