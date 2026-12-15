# dock-layout Specification

## Purpose

Owns the window's left and right dock slots: the left dock carries the
solution-overview and can be resized by dragging, while the right dock is a
reservable panel slot that renders by default, can be resized, and can be
closed — restored only by restarting the application — providing the layout
contract the next feature module will fill.

## Requirements

### Requirement: Left dock draggable resize

The left dock SHALL be resizable by dragging its right edge, clamped to a safe
minimum width and a maximum that keeps the center pane usable. The
solution-overview content SHALL reflow into the new width, and the terminal
grid SHALL recompute its columns and rows from the changed available area in
the same step.

#### Scenario: Drag widens the sidebar

- **WHEN** the user drags the left dock's right edge outward while a session is shown
- **THEN** the sidebar becomes wider and the terminal grid recomputes fewer columns from the reduced center area

#### Scenario: Resize clamped at minimum

- **WHEN** the user drags the left dock's right edge inward past the minimum width
- **THEN** the dock stops at the minimum width and the center pane remains visible
### Requirement: Left dock is not closable

The system SHALL NOT offer any control that closes or hides the left dock, so
the left slot's controls (row context menus, session close buttons,
add-solution action) remain reachable at all times.

#### Scenario: No close affordance on left dock

- **WHEN** the user inspects the left dock's edges and header
- **THEN** no close or hide control is present for the left dock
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
### Requirement: Right dock draggable resize

The right dock SHALL be resizable by dragging its left edge, clamped to the
same safe bounds as the left dock, and the terminal grid SHALL recompute from
the changed center area in the same step.

#### Scenario: Drag changes right dock width

- **WHEN** the user drags the right dock's left edge and releases it
- **THEN** the right dock keeps the new width and the terminal grid's column count reflects the new center width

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
