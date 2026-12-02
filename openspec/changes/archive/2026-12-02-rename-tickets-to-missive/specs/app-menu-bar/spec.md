# Spec Delta

## MODIFIED Requirements

### Requirement: View menu carries right-slot panel items

The View menu SHALL carry an `Assets` item and a `Missives` item in all
build profiles. Selecting either item SHALL open the right dock if it is
closed and then show that item's panel, or focus that panel's tab if the
right dock is already open. Each item SHALL be added once the main window
exists; while only the Launcher is open the menu bar SHALL remain valid
without them.

#### Scenario: Items exist alongside the existing View entries

- **WHEN** a user opens the View menu in a release build
- **THEN** it carries `Assets` and `Missives` alongside Theme, Settings…,
  and Logs

#### Scenario: Selecting an item with the right dock closed reopens it

- **WHEN** the user closes the right dock and then selects View > Missives
- **THEN** the right dock reopens and shows the missive-view tab

#### Scenario: Selecting an item with the right dock open switches tabs

- **WHEN** the right dock is open showing the asset tab and the user
  selects View > Missives
- **THEN** the missive-view tab becomes active without duplicating it, and
  no second tab group is created

#### Scenario: Menu items wait for the main window

- **WHEN** the application is sitting at the Launcher with no workspace
  chosen
- **THEN** the menu bar contains no View menu, and after the main window
  opens the View menu carries the new items

#### Scenario: Items survive unrelated menu rebuilds

- **WHEN** the menu bar rebuilds because unrelated content changed (for
  example a debug section was registered)
- **THEN** the View menu still carries Assets and Missives in their original
  positions alongside the other items
