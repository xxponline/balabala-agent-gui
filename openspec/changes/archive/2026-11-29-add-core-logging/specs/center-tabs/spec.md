# Spec Delta

## ADDED Requirements

### Requirement: Log viewer tab opens through its own entry point

The system SHALL provide a center-tab entry point for the log viewer,
separate from both the file-object backend and the debug-section entry
point, and it SHALL work in release builds. Its dedup identity SHALL be a
fixed viewer id independent of file paths and section ids. Selecting it
SHALL append the viewer after the console and activate it; while the viewer
tab is open, re-selection SHALL focus it instead of opening a second tab;
the tab SHALL be closable and SHALL reopen fresh after closing.

#### Scenario: Viewer opens after the console

- **WHEN** the log viewer entry point is selected while only the console
  tab exists
- **THEN** the viewer tab appears at index 1 after the console and becomes
  active, and the console remains unclosable

#### Scenario: Re-selection focuses the single viewer tab

- **WHEN** the viewer tab is open and its entry point is selected again
- **THEN** the existing viewer tab becomes active and exactly one viewer
  tab exists

#### Scenario: Closing the viewer allows a fresh reopen

- **WHEN** the user closes the viewer tab and later activates its entry
  point again
- **THEN** a fresh viewer tab opens rather than an error or a focus of a
  removed tab

#### Scenario: Entry point is independent of the debug-section registry

- **WHEN** a release build opens the log viewer
- **THEN** the tab opens through this entry point with no debug-section
  registry involved
