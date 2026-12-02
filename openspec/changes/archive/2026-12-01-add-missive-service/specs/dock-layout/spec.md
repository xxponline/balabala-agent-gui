# Spec Delta

## MODIFIED Requirements

### Requirement: Right dock renders by default

On startup the right dock SHALL be visible and render a tab group carrying
the asset-overview panel and the missive-view panel, with the asset-overview
tab active. Each panel SHALL keep its own header chrome (panel title plus
its controls, such as the asset refresh control) and its empty or populated
body. Both panels SHALL register through the dock's standard panel path so
resize and close mechanics apply to them unchanged.

#### Scenario: Right dock visible on startup

- **WHEN** the application window opens for the first time in a session
- **THEN** the right dock occupies its slot at the window's right edge
  showing a tab group whose tabs are the asset-overview and missive-view
  panels, with asset-overview active

#### Scenario: Header chrome present

- **WHEN** the user inspects the active panel's header in the right dock
- **THEN** it shows that panel's title and its own controls, including the
  asset refresh control when the asset tab is active

#### Scenario: Tabs switch panels within the right dock

- **WHEN** the user activates the other tab in the right dock
- **THEN** the corresponding panel replaces the visible body without
  affecting the center pane or the dock's width

## REMOVED Requirements

### Requirement: Right dock close
**Reason**: Replaced by a close-and-reopen requirement — the View menu now
reopens a closed right dock in-session, so the old restart-only rule and
its "No reopen control" scenario no longer hold.
**Migration**: See the new "Right dock closes and reopens in-session"
requirement, which keeps the close behavior and adds the View-menu reopen
path.

## ADDED Requirements

### Requirement: Right dock closes and reopens in-session

A close control on the right dock SHALL close the dock: it renders at zero
width (no panel content visible), the center pane expands into the freed
space, and the terminal grid recomputes. A closed right dock SHALL be
reopenable within the same session through the View menu's right-slot
items; reopening SHALL restore the dock with its tab group and both panels.
Restarting the application SHALL also restore the right dock at its default
width.

#### Scenario: Close expands the center pane

- **WHEN** the user clicks the right dock's close button
- **THEN** the right dock disappears, the terminal area widens, and the
  grid recomputes its columns

#### Scenario: View menu reopens a closed right dock

- **WHEN** the right dock is closed and the user selects View > Assets
- **THEN** the right dock reopens showing its tab group with the
  asset-overview tab active

#### Scenario: Restart restores the right dock

- **WHEN** the user closes the right dock and then restarts the
  application
- **THEN** the right dock is visible again at its default width with both
  tabs present
