# Spec Delta

## ADDED Requirements

### Requirement: View menu lists configuration panels

The View menu SHALL carry a Settings… item whose contents are the titles
of the configuration panels registered at assembly time, in registration
order. The item SHALL exist in release builds. Selecting a panel SHALL
open it as a center tab after the console, or focus the existing tab if it
is already open. The Settings… item SHALL be added once the main window
exists; while only the Launcher is open the menu bar SHALL remain valid
without it.

#### Scenario: Settings lists registered panels

- **WHEN** the user opens View > Settings… with two configuration panels
  registered
- **THEN** the submenu shows both panel titles in registration order

#### Scenario: Selecting a panel opens its center tab

- **WHEN** the user selects a panel title whose tab is not open
- **THEN** the panel opens as a new center tab after the console and
  becomes active

#### Scenario: Settings appears with the main window

- **WHEN** the application is sitting at the Launcher with no workspace
  chosen
- **THEN** the menu bar contains no Settings… item, and after the main
  window opens the View menu carries it

#### Scenario: Settings survives unrelated menu rebuilds

- **WHEN** the menu bar rebuilds because unrelated content changed (for
  example a debug section was registered)
- **THEN** the View menu still carries Settings… with its registered
  panel list intact, and all menus and items remain in their original
  order
