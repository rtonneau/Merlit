# Figure digitisation

## Purpose

A figure of a paper becomes records in two routes: `merlit digitise` reads a WebPlotDigitizer export, and `merlit figures` tags the figures, prepares a digiplot project and imports its result. This spec says how points become unverified records, how the Figure list describes each digitisation, and what the check reads. The schema of a record belongs to `records`.

## Requirements

### Requirement: An export becomes unverified records

`merlit digitise` SHALL copy a WebPlotDigitizer JSON or CSV export into the paper's `digitised/` folder and append one record per curve point, in the next free ids, with the figure, the x value in the named condition and the y value in the quantity of the type. The records SHALL NOT be verified.

#### Scenario: Points become unverified records

- WHEN a calibrated JSON export is imported as gvalue records
- THEN the records are appended in canonical form with ids from 1, the export is copied unchanged, and no record is verified

#### Scenario: Numbers continue after the existing ones

- WHEN the paper already has records of that type
- THEN the new ones take the numbers after the highest

#### Scenario: Retired numbers are not taken again

- WHEN `figures.yaml` lists retired ids above the highest record
- THEN the new records are numbered above the retired ones, and an invalid list stops the command

#### Scenario: CSV export gives amount records

- WHEN a CSV export is imported as amount records
- THEN each point becomes a record and the file is copied under its name

#### Scenario: Repeating an import adds nothing

- WHEN the same export is imported again
- THEN no record is added and the records file is unchanged

#### Scenario: Snap moves near points

- WHEN `--snap-x` names a value and a point lies within 1 % of the x range from it
- THEN the point is recorded at that value and the move is noted, and a far point is left as read

### Requirement: A refused import writes nothing

`merlit digitise` SHALL refuse an export without axis calibration, a page with no marker, an unknown dataset, several files at once, a file name that is not a plain `.json` or `.csv` name, and a records file of version 1, and SHALL write nothing then. An existing export with other content SHALL be replaced only with `--force`.

#### Scenario: Export without calibration is refused

- WHEN the export has no axis calibration
- THEN the command fails and writes nothing

#### Scenario: Page must have a marker

- WHEN `--page` has no marker in the paper's text
- THEN the command fails naming the marker and writes nothing

#### Scenario: Unknown dataset or several files

- WHEN `--dataset` names no dataset with points, or two files are given
- THEN the command fails and writes nothing

#### Scenario: Other content needs force

- WHEN `digitised/` holds an export of that name with other content
- THEN the command asks for `--force` and keeps the file

#### Scenario: Version one records are refused

- WHEN `records.yaml` is at version 1
- THEN the command says to run `merlit build migrate` first

### Requirement: A digitised record must match its file

For each record with a `figure`, `merlit check` SHALL require the export under `digitised/`, and a point of it that has the record's value within a relative 1e-6 and its x condition equal or within 1 % of the x range of the file.

#### Scenario: Imported file checks clean

- WHEN a file was imported by the command
- THEN the check reports nothing

#### Scenario: Missing file is one error per record

- WHEN the export is removed
- THEN the check reports each of its records as missing the file

#### Scenario: Moved point is reported

- WHEN no point of the file matches the record's value and x
- THEN the check reports that record

#### Scenario: Tolerance is relative

- WHEN a value differs from its point by 5e-7 of itself, or by 5e-6
- THEN the first passes and the second is reported

#### Scenario: Uncalibrated file is reported

- WHEN the file has no axis calibration
- THEN the check reports the record as without calibration

### Requirement: The Figure list follows its schema

`figures.yaml` SHALL hold `schema_version: 1`, a `figures:` list, an optional `screened` date and an optional `retired` list of record ids, in the same strict YAML subset as records. Each figure SHALL give an image id, a page, a name, a kind and a hint; each digitisation block SHALL give its four file names, method, author, tool, date, axes and the records it produced.

#### Scenario: Syntax errors carry their line

- WHEN the list has a tab in the indentation, a key given twice or an unclosed list
- THEN each error names its line

#### Scenario: Top level is checked

- WHEN the version is missing or not 1, a key is unknown, `screened` is not a real date or `retired` holds a bad id, a duplicate or another paper's id
- THEN the list is refused

#### Scenario: Figure is checked

- WHEN a figure has a bad kind, hint, source, page or id, an empty name, a repeated panel or an unknown key
- THEN the list is refused

#### Scenario: Block is checked

- WHEN a block has a bad method, a file name with a directory, a missing field, an impossible date, a bad axis, a condition that is not a quantity, a record listed twice or both listed and retired
- THEN the list is refused

#### Scenario: Panel must be listed by the figure

- WHEN a block names a panel that its figure does not list
- THEN the list is refused, and a block with no panel is the whole figure

#### Scenario: Records start with the card key

- WHEN a block lists a record of another card key
- THEN the list is refused

### Requirement: The check follows the list into the files

`merlit check` SHALL require each listed image under `assets/`, each page among the text's markers, the four files of each block under `digitised/`, and each listed record in `records.yaml` with a `figure.file` equal to the block's export. A digitised record that no block lists SHALL stay valid.

#### Scenario: Good list passes

- WHEN the list, its images, files and records agree
- THEN the check reports nothing

#### Scenario: Image, page and files are required

- WHEN an image, a page marker or one of the four files is missing
- THEN the check reports it under the figure

#### Scenario: Listed records match the export

- WHEN a listed record is absent, has another figure file or has no figure
- THEN the check reports the record and the export

#### Scenario: Legacy records and empty lists are valid

- WHEN a paper has no list, an empty list, or a digitised record that no block lists
- THEN the check reports nothing

### Requirement: Figures are listed and tagged

`merlit figures list` SHALL show each image of the paper with its page, size, nearest caption and tag. `merlit figures tag` SHALL add or update the entry of an image, or set `screened`, and SHALL refuse a tag the list would not accept without changing the file.

#### Scenario: List shows caption and tag

- WHEN a paper has OCR images and one is tagged
- THEN each image is listed with its caption, and the tag of the tagged one, and `--json` gives the same

#### Scenario: Captions come from the text without OCR

- WHEN the OCR responses are missing
- THEN the captions are read from the text

#### Scenario: Tag adds, updates and screens

- WHEN an image is tagged, tagged again with a new kind, a supplement image is tagged and `--screened` is given
- THEN the list holds each entry, the panels stay, `screened` is set and the check passes

#### Scenario: Bad tags are refused

- WHEN the image is unknown, the source is wrong for it, the kind is unknown, the hint is missing, a panel is repeated or nothing is asked
- THEN the command fails and the list is unchanged

### Requirement: A working project is prepared for digiplot

`merlit figures prepare` SHALL make a digiplot project with one figure for each tagged image, or each panel, cropped at 300 dpi from the PDF page and filled with the page, source, name and record type. A rerun SHALL add only the missing figures and keep every edit.

#### Scenario: One figure for each panel

- WHEN a paper has tagged images, one with two panels
- THEN the project holds a figure for each panel and image, cropped to the OCR box, with its metadata

#### Scenario: Missing PDF falls back to the OCR image

- WHEN the PDF is not available
- THEN the OCR image is used and a warning says so

#### Scenario: Rerun keeps edits

- WHEN the user edited a figure and `prepare` runs again
- THEN the edited figure is kept, only missing ones are added, and nothing missing writes nothing

#### Scenario: Unknown figure is refused

- WHEN a figure id names no tagged image
- THEN the command fails naming it

#### Scenario: Staging copy reads the source

- WHEN the command runs in a copy that lacks the PDF and OCR response
- THEN it reads them from the source Data root and writes nothing of them into the copy

### Requirement: A digitisation is imported and verified

`merlit figures import` SHALL store the export, overlay, figure file and crop of a saved figure in `digitised/`, append its points as unverified records when its metadata names a record type, and write the block, then rebuild the database. A repeat SHALL change nothing; a changed one SHALL replace the block and retire its old ids. Nothing SHALL be written unless the result is valid. A digitisation SHALL be marked verified only through the Dashboard.

#### Scenario: Import stores files, records and block

- WHEN a digitised figure is imported
- THEN the four files, the unverified records and the block are written and the check passes

#### Scenario: Repeat changes nothing

- WHEN the same points are imported again
- THEN no file changes and a verified mark and an old date are kept

#### Scenario: Changed import retires old numbers

- WHEN a point moved and the figure is imported again
- THEN the old ids go to `retired`, the new records are numbered above them and the numbers keep rising

#### Scenario: Verified or cited records need force

- WHEN a record of the block is verified or cited by a synthesis page
- THEN the import is refused without `--force` and nothing is written

#### Scenario: Figure without a record type gives no records

- WHEN the metadata names no record type
- THEN the files and the block are written, with the x axis named by `--x`, and no record

#### Scenario: Import that cannot be made writes nothing

- WHEN the figure has no calibration, no points, no page, source or x unit, a panel is missing or unknown, or no project exists
- THEN the command fails with the reason and writes nothing

#### Scenario: Legacy file needs force

- WHEN `digitised/` holds a file of another figure under the export's name
- THEN the import asks for `--force` and keeps the file

#### Scenario: Mark verified sets block and records

- WHEN the Dashboard marks a digitisation verified
- THEN the block and its records get today's date, a second mark is refused and the command line cannot verify
