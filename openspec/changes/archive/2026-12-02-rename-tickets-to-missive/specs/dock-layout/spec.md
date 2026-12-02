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
