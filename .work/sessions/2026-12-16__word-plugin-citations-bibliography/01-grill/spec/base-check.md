## ADDED Requirements

### Requirement: The Listed references file is checked

`merlit check` SHALL check `references.bib` when the Data root has one.

#### Scenario: Invalid references file is an error

- WHEN the file cannot be parsed, or a key is used twice or by a card
- THEN the check fails and names the key or the line

#### Scenario: Reference that became a paper is a warning

- WHEN a Listed reference has the DOI of a paper
- THEN the check warns, naming both, and does not fail for it
