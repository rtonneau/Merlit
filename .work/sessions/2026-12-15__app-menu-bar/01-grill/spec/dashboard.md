## ADDED Requirements

### Requirement: The base is maintained from a view

The Maintenance view SHALL run the check of the base, the rebuild of the generated files, the update of the Vector cache and the update of the template files, one at a time, and SHALL show the progress and the last result of each.

#### Scenario: Check lists its problems

- WHEN the user runs the check
- THEN its errors and warnings are listed, and an error of a paper links to that paper

#### Scenario: Rebuild reports each file

- WHEN the user runs the rebuild
- THEN the index, the bibliography and the records database are built, and a failure is shown with its reason

#### Scenario: Vectors and templates ask first

- WHEN the user starts the update of the Vector cache or of the template files
- THEN the user is asked first, with what it does, and cancelling runs nothing

#### Scenario: Run goes on while the user works elsewhere

- WHEN the user leaves the Maintenance view during a command
- THEN the command goes on, and the view shows its state or result on return

#### Scenario: Second command is refused

- WHEN a Maintenance command is started while another runs
- THEN it is refused, naming the one that runs

#### Scenario: Writing command waits for a live run

- WHEN a Batch or an Ingest run is live and the user starts a Maintenance command other than the check
- THEN it is refused with the reason and nothing is written

#### Scenario: Agent cannot start maintenance

- WHEN an agent asks for a Maintenance command over the Dashboard link
- THEN it is refused and listed
