## ADDED Requirements

### Requirement: Merlit has an app icon

An installed copy SHALL have an icon that starts the app: a Start menu entry on Windows, `Merlit.app` in the user's `Applications` folder on macOS. Creating it SHALL need no rights beyond those of the install.

#### Scenario: MSI adds the Start menu entry

- WHEN the MSI installs `merlit`
- THEN the Start menu has a Merlit entry that starts the app

#### Scenario: MSI uninstall removes its entry

- WHEN the user uninstalls the MSI copy
- THEN its Start menu entry is gone

#### Scenario: Setup adds the Windows entry

- WHEN `merlit setup` runs for a copy that the MSI did not install
- THEN the user's Start menu has a Merlit entry that starts that copy

#### Scenario: Setup adds the macOS app

- WHEN `merlit setup` runs on macOS
- THEN `~/Applications/Merlit.app` starts that copy

#### Scenario: Setup again makes no duplicate

- WHEN `merlit setup` runs again
- THEN there is still one Merlit icon, and it starts the current copy

#### Scenario: Icon failure keeps the install

- WHEN the icon cannot be created
- THEN setup warns, and the install and the library folder are kept
