# Draft review

## Purpose

`merlit review` helps an agent check a Markdown draft against the base: it lists the `[@...]` citations, resolves each against the cards, records and page texts, and searches the base for candidates. The `/review-draft` skill uses these commands and its template holds the rules the agent follows. The citation forms are those of the synthesis pages, checked as `base-check` says.

## Requirements

### Requirement: Citations are listed

`merlit review extract` SHALL print the citations of a draft as JSON with their raw text, key, record, suffix, line and the sentence that holds them, and SHALL ignore citations inside fenced or inline code. It SHALL read the draft only, with no Data root.

#### Scenario: Forms are listed with line and sentence

- WHEN a draft cites records, pages, the card and proposals
- THEN each citation appears in order with its key, record, suffix, line and sentence

#### Scenario: Malformed citation has no key

- WHEN a bracket is never closed
- THEN it is listed with a null key

#### Scenario: Citations in code are ignored

- WHEN a citation sits in inline or fenced code
- THEN it is not listed

#### Scenario: Draft may lie outside the base

- WHEN the draft is in another folder than the Data root
- THEN `extract` and `resolve` both read it

### Requirement: Citations are resolved against the base

`merlit review resolve` SHALL add to each citation the paper folder and card path, the page and its text for a `PDF p. N` suffix, and the record with its type, text field, page, quantities, conditions, verified mark and note, and SHALL list its problems in `errors`.

#### Scenario: Record, page and card citations resolve

- WHEN a draft cites a record, a PDF page and the card
- THEN the record gives its data and verified mark, the page gives its text, and the card gives neither

#### Scenario: Rate record gives quantities and conditions

- WHEN a rate record is cited
- THEN its reaction, its `k`, its conditions and its page are given

#### Scenario: Unresolvable citation carries errors

- WHEN a citation has an unknown key, an unknown record, a missing page or is malformed
- THEN its `errors` say which, and the draft is not changed

#### Scenario: Base comes from the Data root

- WHEN no folder is given
- THEN the Data root of `MERLIT_DATA` is used, and keys it lacks are unknown

### Requirement: The base is searched for candidates

`merlit review search` SHALL print the records and the cards that contain the terms, by case-insensitive substring, ranked by the number of terms matched and then by id or key, capped by `--limit` (20 by default).

#### Scenario: Record hit

- WHEN terms match two records
- THEN both are listed with paper, type, text, verified state and matched count, best first

#### Scenario: Card hit and limit

- WHEN terms match a card, and `--limit 1` is given
- THEN the card gives key, folder, title and the matching lines, and a list is cut to one

#### Scenario: No hit

- WHEN no record or card has the terms
- THEN both lists are empty

#### Scenario: Terms may hold symbols

- WHEN the terms hold a `+` and `--limit` follows them
- THEN they are matched as given and the limit applies

### Requirement: Unusable input is refused

The commands SHALL exit with status 2 when the draft cannot be read or `search` gets no term.

#### Scenario: Missing draft exits 2

- WHEN the draft does not exist
- THEN `extract` and `resolve` exit with 2

#### Scenario: Search without terms exits 2

- WHEN `search` gets no term
- THEN it exits with 2

### Requirement: The skill edits the draft only to propose

The `/review-draft` skill SHALL change a draft only by inserting `[@Key, proposed]` after an uncited claim that the base supports, and never rewrite its prose. It SHALL mark a record verified only after reading the PDF page, file one open issue for each mismatch and write one report in `notes/`.

#### Scenario: Only proposals are inserted

- WHEN a claim has no citation and a paper supports it
- THEN `[@Key, proposed]` is inserted before the closing punctuation, and nothing else of the draft changes

#### Scenario: Verification needs the page

- WHEN a record matches the text but the PDF page cannot be read
- THEN the record is left unverified and the report says so

#### Scenario: One issue for each mismatch

- WHEN a citation does not match its source
- THEN one open issue is filed for it, and never a decided one

#### Scenario: Report is written and checked

- WHEN the review ends
- THEN a dated report is written in `notes/` and `merlit check` runs until it reports no error that the review caused
