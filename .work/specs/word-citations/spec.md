# Word Citations

## Purpose

Merlit inserts and maintains citations and the bibliography of Word documents from a pane inside desktop Word on Windows, served by a local background service.

## Requirements

### Requirement: The Word pane is turned on and off by the user

`merlit word enable` and the Settings view SHALL install the Word pane for the Windows account without administrator rights, and `merlit word disable` SHALL remove everything enabling added.

#### Scenario: Enabling sets everything up

- WHEN the user turns the Word pane on
- THEN the localhost certificate is made and trusted for this account, the add-in is registered, and the Word service starts now and at each sign-in

#### Scenario: Failed enabling leaves nothing behind

- WHEN a step fails or the user refuses the certificate
- THEN the steps already done are undone and the reason is shown

#### Scenario: Disabling removes everything

- WHEN the user turns the Word pane off
- THEN the certificate, its key, the add-in registration and the sign-in start are gone, and documents are unchanged

#### Scenario: Expiring certificate is renewed

- WHEN the certificate is close to its end date
- THEN Merlit says so and renews it on the user's click

#### Scenario: Doctor reports the Word pane

- WHEN `merlit doctor` runs with the Word pane turned on
- THEN it checks the certificate, the registration and the service, and names the command that repairs each

### Requirement: The Word service answers only the Word pane

The Word service SHALL listen on loopback only, SHALL refuse requests from any other web origin, and SHALL use a certificate that cannot sign others.

#### Scenario: Foreign page is refused

- WHEN a request carries another host or origin
- THEN it is refused and nothing is read or written

#### Scenario: Pane works with the Dashboard closed

- WHEN the Merlit window is closed and the Word service runs
- THEN the pane searches, inserts and updates citations

#### Scenario: Pane opens the paper in Merlit

- WHEN the user clicks Open in Merlit on a paper
- THEN the Merlit window opens, started if needed, on that paper

### Requirement: Citations are inserted and edited from the pane

The Word pane SHALL find papers and Listed references by author, title, year or key, and SHALL insert them at the cursor as one Document citation with an optional page, prefix, suffix and hidden author for each work.

#### Scenario: Several works in one citation

- WHEN the user selects several works and inserts them
- THEN one Document citation holds them all, in the form of the document's style, with one pair of brackets and ranges in the bundled IEEE style

#### Scenario: Works inserted beside a citation join it

- WHEN the cursor is in or touches a Document citation whose text was not changed by hand, and the user inserts works
- THEN they go into that citation, and a work that it holds already is not added twice

#### Scenario: Work is inserted from the search results

- WHEN the user clicks Insert beside a work found
- THEN it is inserted at the cursor, with the works chosen already

#### Scenario: Existing citation is edited

- WHEN the cursor is in a Document citation and the user changes it in the pane
- THEN that citation is replaced and no other text changes

#### Scenario: Citation in a footnote

- WHEN the cursor is in a footnote
- THEN the citation is inserted there and counted in document order

#### Scenario: Missing detail is shown

- WHEN a chosen work lacks a detail that its type needs
- THEN the pane says which, and still lets the user insert it

### Requirement: The document is kept up to date

Merlit SHALL reformat all Document citations and the Document bibliography after each insert or edit while automatic updating is on, and whenever the user clicks Update.

#### Scenario: Moved citations are renumbered

- WHEN citations of a numeric style were moved or deleted and the user clicks Update
- THEN numbers follow document order and the bibliography lists exactly the cited works

#### Scenario: Citations that touch are joined

- WHEN Document citations stand side by side with nothing between, none of them changed by hand, and the document is updated
- THEN they become one citation that holds each work once

#### Scenario: Automatic updating is off

- WHEN the user inserts a citation with automatic updating off
- THEN only that citation is written until Update is clicked

#### Scenario: Changed details reach the document

- WHEN a cited work's details changed in Merlit and the user clicks Update
- THEN the citation and the bibliography show the new details

#### Scenario: Hand-edited citation is not overwritten silently

- WHEN the visible text of a Document citation was changed by hand
- THEN Update asks whether to keep or replace it

#### Scenario: Failed update changes nothing

- WHEN formatting fails
- THEN the document keeps its text and the pane shows the reason

### Requirement: The document is complete without Merlit

Each Document citation SHALL carry the details of its works, and Merlit SHALL leave the citations of other tools unchanged outside a conversion.

#### Scenario: Opened without Merlit

- WHEN the document is opened on a computer without Merlit
- THEN citations and bibliography read and print as they were

#### Scenario: Work unknown to this base

- WHEN a Document citation names a work that is in neither the base nor the Listed references
- THEN Update formats it from the details in the document and the pane offers to add it

### Requirement: The style is chosen for each document

Merlit SHALL offer bundled Citation styles and the CSL files the user added, and SHALL keep the choice in the document.

#### Scenario: Style is switched

- WHEN the user chooses another style
- THEN every Document citation and the bibliography are reformatted in it

#### Scenario: Unusable style file is refused

- WHEN the user adds a file that is not a usable CSL style
- THEN it is refused with the reason and not stored

#### Scenario: Style is missing on this computer

- WHEN the document names a style that Merlit does not have
- THEN the pane asks for another one and changes nothing until then

### Requirement: EndNote citations are converted into a new document

The Word pane SHALL convert the EndNote citations of the open document into Document citations in a new document, after a preview, and SHALL leave the original untouched.

#### Scenario: Preview before converting

- WHEN the user asks for a conversion
- THEN the pane lists the works matched by DOI, else by title and year, the works to add, and the citations it cannot read

#### Scenario: Confirmed conversion

- WHEN the user confirms
- THEN unmatched works are added to the Listed references and a new unsaved document opens with the citations converted, pages, prefixes and suffixes kept

#### Scenario: Cancelled conversion

- WHEN the user cancels the preview
- THEN no document opens and no Listed reference is added

#### Scenario: Unreadable EndNote citation

- WHEN an EndNote citation cannot be read
- THEN it stays as it was in the new document and is listed
