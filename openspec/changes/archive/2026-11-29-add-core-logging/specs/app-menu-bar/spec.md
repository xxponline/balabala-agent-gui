# Spec Delta

## ADDED Requirements

### Requirement: View menu carries a Logs item

The View menu SHALL carry a Logs item in all build profiles, including
release builds. Selecting it SHALL open the log viewer as a center tab
appended after the console, or focus the existing tab if the viewer is
already open. The item SHALL be added once the main window exists; while
only the Launcher is open the menu bar SHALL remain valid without it.

#### Scenario: Logs item exists in release builds

- **WHEN** the user runs a release build and opens the View menu
- **THEN** the View menu contains the Logs item alongside Theme and
  Settings…

#### Scenario: Selecting Logs opens or focuses the viewer tab

- **WHEN** the user selects View > Logs while the viewer tab is closed,
  and later selects it again while the tab is open
- **THEN** the first selection opens the log viewer as a new center tab
  after the console, and the second selection focuses that same tab without
  creating a duplicate

#### Scenario: Logs item waits for the main window

- **WHEN** the application is sitting at the Launcher with no workspace
  chosen
- **THEN** the menu bar contains no View menu, and after the main window
  opens the View menu carries the Logs item
