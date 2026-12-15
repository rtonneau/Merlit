# Paper conversion

## Purpose

`merlit ocr` turns a scientific PDF into a paper folder with its Markdown text, without paying twice for a page and without adding a paper that is already in the base. `merlit build lite` rebuilds the text from the saved response and the Corrections.

## Requirements

### Requirement: Convert a PDF into a paper folder

`merlit ocr` SHALL write, for each PDF, a folder holding the lite Markdown text with page markers and the raw OCR response, and SHALL move the original PDF into the folder's `not_to_use/`.

#### Scenario: Text keeps its page markers

- WHEN a PDF is converted
- THEN the paper folder holds the lite text with one marker per page and the saved OCR response

#### Scenario: Original PDF is kept

- WHEN a PDF is converted
- THEN the original PDF is in `not_to_use/` of the paper folder

#### Scenario: Converted paper passes the check

- WHEN a converted paper gets its card and the generated files are rebuilt
- THEN `check` reports no problem

### Requirement: Stop on a paper already in the base

Before a full conversion in `papers/`, `merlit ocr` SHALL read the first three pages and stop with the duplicate exit code when the paper is already in the base. Otherwise it SHALL read only the remaining pages, so no page is paid for twice.

#### Scenario: Duplicate stops after three pages

- WHEN the first pages show a paper that is in the base
- THEN only three pages are billed and the exit code says duplicate
- THEN the PDF stays where it was and no folder is made

#### Scenario: New paper pays each page once

- WHEN the first pages show a new paper
- THEN the rest of the pages are converted in a second request and the saved response holds every page once

#### Scenario: Short paper needs one request

- WHEN the paper has three pages or fewer
- THEN one request converts it

#### Scenario: Allowed duplicate converts in one request

- WHEN the user passes the flag that allows duplicates
- THEN the whole paper is converted in one request with no check

#### Scenario: Chosen pages switch the check off

- WHEN the user picks the pages to convert
- THEN the duplicate check is not run

#### Scenario: Unknown page count only warns

- WHEN the page count of the PDF cannot be read
- THEN the check is skipped with a warning and the paper is converted

### Requirement: Never repeat a paid conversion

A PDF that is already converted SHALL NOT be converted again unless forced, and a dry run SHALL show the plan without any network call or write. A saved response SHALL let a failed conversion be rebuilt without a new call.

#### Scenario: Second run does nothing

- WHEN `ocr` runs on a PDF whose folder is already converted
- THEN it says the paper is already converted and makes no upload

#### Scenario: Dry run writes nothing

- WHEN `ocr` runs with the dry-run flag
- THEN it lists what it would do, makes no upload and writes no file

#### Scenario: Failure after the OCR names the rebuild command

- WHEN the conversion fails after the paid response came back
- THEN the response is saved next to the PDF and the error names the command that rebuilds from it without a new call

#### Scenario: Staging copy reads the saved response of the source

- WHEN a Batch's Staging copy lacks the saved response of a paper and the source Data root has it
- THEN the PDF is reported as already converted and the Staging copy is not given the response

### Requirement: Convert a supplement into its paper's folder

`merlit ocr --si` SHALL convert a supplement into the folder of its paper, as its own text and response and with its own figure names, and SHALL NOT change the paper's main text.

#### Scenario: Supplement text sits beside the main text

- WHEN a supplement is converted from a saved response
- THEN the paper folder gains the supplement text with page markers and its saved response
- THEN the main text is unchanged and a rebuild gives the same supplement text

#### Scenario: Supplement figures get their own names

- WHEN a supplement has figures
- THEN they are saved with an `si-` prefix and the main figures are unchanged

#### Scenario: Supplement is not overwritten without force

- WHEN the supplement was already converted and is converted again without the force flag
- THEN the command refuses and says to use the force flag

#### Scenario: Supplement needs a paper folder

- WHEN the supplement PDF is not inside an existing paper folder
- THEN the command fails and says where the PDF must be

#### Scenario: Supplement dry run writes nothing

- WHEN a supplement is converted with the dry-run flag
- THEN the files it would write are listed and none is written

### Requirement: Refuse unusable input before any billing

`merlit ocr` SHALL check that the PDF is a real, non-empty file of at most 50 MiB before it is sent for OCR.

#### Scenario: Oversized or non-PDF file is refused

- WHEN the file is empty, larger than 50 MiB or has no PDF header
- THEN the command fails with the reason and nothing is uploaded

### Requirement: Rebuild the text with its Corrections

`merlit build lite` SHALL rebuild a paper's lite text from the saved OCR response and apply every Correction on each rebuild. It SHALL NOT overwrite a hand edit, and a Correction that cannot be applied once SHALL block the rebuild.

#### Scenario: Rebuild applies the Correction

- WHEN a Correction is recorded and the text is rebuilt
- THEN the text holds the corrected words and the saved response is unchanged

#### Scenario: Rebuilding again changes nothing

- WHEN the text is rebuilt a second time
- THEN the file is unchanged

#### Scenario: Unmatched Correction blocks the rebuild

- WHEN a Correction's wrong text is not on its page
- THEN the rebuild reports that it was not found and the text is not changed

#### Scenario: Ambiguous Correction blocks the rebuild

- WHEN a Correction's wrong text appears more than once on its page
- THEN the rebuild reports how many times it was found and the text is not changed

#### Scenario: Hand edit is refused

- WHEN the text differs from the rebuild by more than page markers and Corrections
- THEN the rebuild refuses and leaves the text as it is

#### Scenario: Retracting a Correction needs force

- WHEN a Correction is removed from the list
- THEN the rebuild refuses without the force flag and applies it with the force flag

#### Scenario: Missing response skips the rebuild

- WHEN the paper has no saved OCR response
- THEN the rebuild of its text is skipped
