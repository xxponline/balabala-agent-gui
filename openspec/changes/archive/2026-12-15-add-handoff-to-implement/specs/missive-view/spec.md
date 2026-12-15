# Spec Delta

## MODIFIED Requirements

### Requirement: Row offers a right-click context menu

Right-clicking a missive row — on the active side and on the finished side
alike — SHALL open a context menu whose items come from the action
descriptors the missive service attached to that row in the published
view, with no message sent to the service to build the menu. The menu
SHALL offer `打开` on every row, and SHALL additionally offer `转发` on
exactly those rows whose descriptors carry it.

#### Scenario: Right-click opens the menu on an active row

- **WHEN** the user right-clicks an active missive row
- **THEN** a context menu appears offering the item `打开`

#### Scenario: Right-click opens the menu on a finished row

- **WHEN** the finished toggle is enabled and the user right-clicks a
  finished missive row
- **THEN** the same context menu with the single item `打开` appears

#### Scenario: Menu builds with no round trip

- **WHEN** the user right-clicks a missive row
- **THEN** the menu appears without any message being sent to the service
  first

#### Scenario: Only new handoff rows offer the forward entry

- **WHEN** the user right-clicks a `handoff_to_implement` row in `new`
- **THEN** the menu offers both `打开` and `转发`

## ADDED Requirements

### Requirement: The forward entry opens an agent selection

Activating `转发` SHALL open a selection popup listing the candidates the
agent query returns for the missive's project — the idle sessions of that
project, shown by display name. When no candidate exists the popup SHALL
list nothing and SHALL offer no session-creation entry.

#### Scenario: The popup lists the idle agents of the project

- **WHEN** the user activates `转发` on a handoff row whose project holds
  two idle sessions
- **THEN** a popup lists exactly those two sessions by display name

#### Scenario: No available agent lists nothing

- **WHEN** the user activates `转发` while the project holds no idle
  session
- **THEN** the popup lists no candidates and offers no creation entry

### Requirement: Selecting a candidate submits the forward

Selecting a candidate SHALL dispatch the forward of that handoff missive to
the chosen session and close the popup. The view SHALL NOT deliver or
record by itself; the resulting row state — retryable `new`, or
`PhaseDone` with the chosen recipient — arrives through the published
snapshots like every other status change.

#### Scenario: Selection dispatches one forward

- **WHEN** the user selects a candidate in the popup
- **THEN** one forward dispatch naming the missive and the chosen session
  is submitted and the popup closes

#### Scenario: A failed forward leaves the row forwardable

- **WHEN** a dispatched forward fails to deliver
- **THEN** the row still shows the handoff in `new` and `转发` remains
  available for retry
