# Library setup

## Purpose

Let the user choose the folder that holds the library (the Data root) when installing Merlit, through the MSI wizard, the source install scripts or `merlit setup`, without risk to the files already in that folder.

## ADDED Requirements

### Requirement: Ask for the library folder

Setup SHALL ask for the library folder on every interactive run, starting from the folder currently set, if any.

#### Scenario: First run asks for the folder

- WHEN setup runs interactively and no library folder is set
- THEN it asks for the library folder

#### Scenario: Current folder is filled in

- WHEN setup runs interactively and a library folder is already set
- THEN it asks again with that folder filled in

### Requirement: Make a library in a new or empty folder

Setup SHALL make a Data root in a chosen folder that is missing or empty, and set it as the library folder of the current user.

#### Scenario: Missing folder becomes a library

- WHEN the chosen folder does not exist
- THEN setup creates it as a Data root and sets it as the library folder

#### Scenario: Empty folder becomes a library

- WHEN the chosen folder exists and is empty
- THEN setup makes it a Data root and sets it as the library folder

### Requirement: Use an existing library unchanged

Setup SHALL set an existing Data root as the library folder without changing any file in it.

#### Scenario: Existing library is chosen

- WHEN the chosen folder is already a Data root
- THEN setup sets it as the library folder and leaves its files unchanged

### Requirement: Protect other files

Setup SHALL NOT change the files of a chosen folder that is neither empty nor a Data root, and SHALL offer a `Merlit-data` subfolder in it instead.

#### Scenario: Subfolder is accepted

- WHEN the chosen folder holds other files and the user accepts the `Merlit-data` subfolder
- THEN setup uses that subfolder as the library folder and leaves the other files unchanged

#### Scenario: Subfolder is declined

- WHEN the chosen folder holds other files and the user declines the subfolder
- THEN setup changes nothing and asks for the folder again

### Requirement: Cancelling is safe

Cancelling the folder choice SHALL keep the previous setting and SHALL NOT make the installation fail.

#### Scenario: Cancelled with no library set

- WHEN the user cancels and no library folder is set
- THEN the installation finishes and the user is told the command that sets the folder later

#### Scenario: Cancelled with a library set

- WHEN the user cancels and a library folder is already set
- THEN the installation finishes and that folder stays set

### Requirement: Run without questions

Setup SHALL NOT ask when the folder is given as a parameter, and a silent installation SHALL NOT ask at all.

#### Scenario: Given folder is used

- WHEN setup is given a folder that is missing, empty or already a Data root
- THEN it sets that folder as the library folder without asking

#### Scenario: Given folder is unusable

- WHEN setup is given a folder that holds other files and is not a Data root
- THEN it fails with the reason and changes neither the folder nor the setting

#### Scenario: Silent install without a folder

- WHEN the MSI is installed silently with no folder given
- THEN the installation finishes without asking and the current setting is kept
