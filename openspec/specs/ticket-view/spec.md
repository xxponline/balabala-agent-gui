# ticket-view Specification

## Purpose

The right slot's ticket panel: it displays the workspace's active tickets
(`new` and `processing`) exactly as the ticket service publishes them, with
an opt-in view of finished tickets (`PhaseDone` and `Done`), giving the
operator a live view of work in flight and its recent history alongside the
asset tree.

## Requirements

### Requirement: Panel shows active tickets by default

The ticket view SHALL display every ticket whose status is `new` or
`processing` as published by the ticket service. Tickets in `PhaseDone` or
`Done` SHALL remain hidden while the finished toggle is off. Each row SHALL
show at minimum the ticket's title, sender, recipient, and status.

#### Scenario: Active tickets are listed

- **WHEN** the workspace holds one `new` ticket and one `processing` ticket
- **THEN** the panel shows both rows with their titles, senders,
  recipients, and statuses

#### Scenario: Completed tickets are hidden by default

- **WHEN** the service publishes a `PhaseDone` or `Done` ticket and the
  finished toggle has not been enabled
- **THEN** no row for that ticket is shown

### Requirement: Finished tickets are revealed on demand

The panel header SHALL carry a toggle that shows and hides the finished
tickets. While it is enabled the panel SHALL additionally display every
ticket whose status is `PhaseDone` or `Done`, under a visible finished
section, with those statuses shown on the rows. The toggle SHALL NOT change
what the service publishes.

#### Scenario: Enabling the toggle shows finished tickets

- **WHEN** the user enables the finished toggle while the service publishes
  a `PhaseDone` ticket and a `Done` ticket
- **THEN** both rows appear with their title, sender, recipient, and
  `PhaseDone` / `Done` status

#### Scenario: Disabling the toggle hides them again

- **WHEN** the user disables the finished toggle
- **THEN** the finished rows disappear and the active rows remain unchanged

#### Scenario: Finished rows follow published changes

- **WHEN** a finished ticket's status changes from `PhaseDone` to `Done`
  while the toggle is enabled
- **THEN** that row shows the new status without a restart or refresh action

### Requirement: View is scoped to the workspace with no filtering

The ticket view SHALL show the current workspace's tickets without
filtering by solution, project, sender, or recipient. The finished toggle
is a visibility mode over status, not a content filter. The view SHALL
reflect published changes without requiring a refresh action or a restart.

#### Scenario: Changes reach the open panel

- **WHEN** a ticket is created while the ticket view is open
- **THEN** the new row appears in the panel without any user refresh

#### Scenario: No filter controls present

- **WHEN** the user inspects the ticket view
- **THEN** no solution, project, sender, or recipient filter is offered

### Requirement: Empty state

With no visible rows the ticket view SHALL render an empty state rather
than a blank or erroring body. When no ticket is active but the finished
toggle is enabled and finished tickets exist, the panel SHALL show those
rows instead of the empty state.

#### Scenario: Empty workspace shows empty state

- **WHEN** the workspace has no tickets at all
- **THEN** the panel renders its empty state instead of ticket rows

#### Scenario: Empty active side with history enabled

- **WHEN** the workspace has no active tickets, the finished toggle is
  enabled, and finished tickets exist
- **THEN** the panel shows the finished rows and not the empty state
