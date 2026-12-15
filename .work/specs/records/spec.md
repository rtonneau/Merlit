# Records

## Purpose

`records.yaml` holds the numbers a paper reports as structured records, each anchored to a PDF page. This spec owns its schema: the file layout, the ids, the fields of each type, the quantities, the page anchors, and how a file is written and upgraded. `merlit check` reports a violation as `base-check` says.

## Requirements

### Requirement: A records file has a version and a list

A `records.yaml` SHALL open with `schema_version: 2` and a `records:` list, written in a strict subset of YAML. Every error SHALL carry its line number and a file SHALL report all of its errors together.

#### Scenario: Missing version is reported

- WHEN the file has no `schema_version`, or no `records:` list
- THEN the check names what is missing

#### Scenario: Version one points to the migration

- WHEN the file says `schema_version: 1`
- THEN it is refused with a hint to run `merlit build migrate`

#### Scenario: Other versions are refused

- WHEN the version is 0 or 3
- THEN the file is refused as unsupported, and a newer one asks to update the tools

#### Scenario: Empty list is valid

- WHEN the file says `records: []` or leaves the list empty
- THEN it is valid

#### Scenario: Syntax errors carry their line

- WHEN the file has an unclosed flow map, a tab in the indentation, a key given twice, a block map, an unknown top-level key or a record outside the list
- THEN each error names its line

#### Scenario: List may be unindented

- WHEN the list items are not indented, or the file has Windows line ends
- THEN the file is valid

#### Scenario: All errors are reported together

- WHEN a file has several errors
- THEN every one is reported, not only the first

### Requirement: Each record has an id

A record SHALL have an `id` of the form `<Key>#<type>-<N>`, where Key is the card key, the type is the record's own and N is a positive integer without leading zeros, and no id SHALL appear twice in a file.

#### Scenario: Id names card key and type

- WHEN an id starts with another key, or says another type than the record, or does not have the form
- THEN the file is refused for that record

#### Scenario: Unknown or missing type is refused

- WHEN `type` is missing or is none of rate, gvalue, beam, amount, finding
- THEN the file is refused for that record

#### Scenario: Duplicate id is refused

- WHEN two records share an id
- THEN the second is reported with the line of the first

### Requirement: Fields follow the type

A record SHALL give the fields its type requires and no others: `reaction` and `k` for a rate, `species` and `g` for a gvalue, `particle` and an optional `energy` for a beam, `species` and `amount` for an amount, `statement` for a finding. A reaction SHALL be `A + B -> C` with at least one species on each side, and a text SHALL NOT be empty.

#### Scenario: Required and unknown fields

- WHEN a record lacks a required field or has a key its type does not take
- THEN the file is refused, naming the record's type

#### Scenario: Amount needs species and amount

- WHEN an amount record gives only one of the two
- THEN the file is refused

#### Scenario: Reaction has two sides

- WHEN a reaction has no arrow, two arrows, or an empty side
- THEN the file is refused

#### Scenario: Empty text is refused

- WHEN a note or other text is empty
- THEN the file is refused

### Requirement: Quantities carry a value and a unit

Every quantity SHALL be `{value: <number>, unit: <text>}` in the paper's own units, and the conditions `dose`, `dose_rate`, `dpp`, `pulse_length`, `frequency`, `o2`, `ph`, `temperature` and `time` SHALL be quantities too. No other condition key SHALL be accepted.

#### Scenario: Quantity is complete

- WHEN a quantity lacks the value or the unit, has another key, a value that is not a number or a unit that is not text
- THEN the file is refused

#### Scenario: Condition is a quantity

- WHEN a condition is a bare number or lacks its unit
- THEN the file is refused naming the condition

### Requirement: Pages anchor to the text

Each record SHALL give a `page` that is a PDF page index of 1 or more with a `<!-- page N -->` marker in the paper's text, in the supplement text when `source` is `si`. A `verified` mark SHALL be `{date, page}` with a real date and a page that has a marker, and `figure` SHALL be `{name, file}` with a `.json` or `.csv` file name.

#### Scenario: Page has a marker

- WHEN a page is missing, is not an integer of 1 or more, or has no marker in the text
- THEN the file is refused for that record

#### Scenario: Source decides which text

- WHEN a record has source `si`, or no source
- THEN its pages are looked up in the supplement text, or in the main text, and any other source is refused

#### Scenario: Verified mark is complete

- WHEN `verified` has an impossible date, an extra key, no page or a page with no marker
- THEN the file is refused

#### Scenario: Figure names a data file

- WHEN `figure` lacks the name or the file, has an empty name, or a file that is not a plain `.json` or `.csv` name
- THEN the file is refused

### Requirement: The writer is canonical

The writer SHALL give the same text for the same records, in the key order of the schema, with strings in double quotes, and a file read back from it SHALL give the same text again. Line separator characters in a text SHALL be written as escapes.

#### Scenario: Written file reads back the same

- WHEN a record with source, page and figure is written and read again
- THEN the second text equals the first

#### Scenario: Line separators are escaped

- WHEN a note holds the characters U+0085, U+2028 or U+2029
- THEN the written text holds escapes, and reading it gives the note back

### Requirement: Old files are migrated and one file is validated

`merlit build migrate` SHALL upgrade every `records.yaml` of an older version to the current one and rewrite it canonically, and SHALL write nothing when one file cannot be migrated. `merlit records validate` SHALL print one line for each error of the files it is given.

#### Scenario: Version one files are upgraded

- WHEN the base holds version one files and `migrate` runs
- THEN each becomes version 2 with the same records, and a second run finds nothing to do

#### Scenario: Current files are left alone

- WHEN a file is at the current version, or at a version the tool cannot migrate
- THEN the first is not rewritten and the second is reported with exit 1

#### Scenario: One failure stops every write

- WHEN one file cannot be migrated
- THEN no file is written and the failing paper is named

#### Scenario: Validate prints one line for each error

- WHEN `records validate` gets a good file and a bad one
- THEN it prints nothing for the first and one `ERROR` line for each error of the second
