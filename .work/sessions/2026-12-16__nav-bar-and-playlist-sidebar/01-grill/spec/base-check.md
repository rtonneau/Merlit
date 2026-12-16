## ADDED Requirements

### Requirement: The collections file is checked

`merlit check` SHALL check `collections.toml` when the Data root has one.

#### Scenario: Invalid collections file is an error

- WHEN the file cannot be parsed, two collections share an id, a parent is missing, smart or inside its own child, or a collection has both papers and filters
- THEN the check fails and names the collection and the reason

#### Scenario: Missing paper is a warning

- WHEN a collection lists a paper folder that does not exist
- THEN the check warns, naming the collection and the folder, and does not fail for it
