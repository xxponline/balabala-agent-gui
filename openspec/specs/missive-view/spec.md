# missive-view Specification

## Purpose

The right slot's missive panel: it displays the workspace's active missives
(`new` and `processing`) exactly as the missive service publishes them, with
an opt-in view of finished missives (`PhaseDone` and `Done`), giving the
operator a live view of work in flight and its recent history alongside the
asset tree.

## Requirements

### Requirement: Panel shows active missives by default

The missive view SHALL display every missive whose status is `new` or
`processing` as published by the missive service. Missives in `PhaseDone` or
`Done` SHALL remain hidden while the finished toggle is off. Each row SHALL
show at minimum the missive's title, sender, recipient, and status.

#### Scenario: Active missives are listed

- **WHEN** the workspace holds one `new` missive and one `processing` missive
- **THEN** the panel shows both rows with their titles, senders,
  recipients, and statuses

#### Scenario: Completed missives are hidden by default

- **WHEN** the service publishes a `PhaseDone` or `Done` missive and the
  finished toggle has not been enabled
- **THEN** no row for that missive is shown

### Requirement: Finished missives are revealed on demand

The panel header SHALL carry a toggle that shows and hides the finished
missives. While it is enabled the panel SHALL additionally display every
missive whose status is `PhaseDone` or `Done`, under a visible finished
section, with those statuses shown on the rows. The toggle SHALL NOT change
what the service publishes.

#### Scenario: Enabling the toggle shows finished missives

- **WHEN** the user enables the finished toggle while the service publishes
  a `PhaseDone` missive and a `Done` missive
- **THEN** both rows appear with their title, sender, recipient, and
  `PhaseDone` / `Done` status

#### Scenario: Disabling the toggle hides them again

- **WHEN** the user disables the finished toggle
- **THEN** the finished rows disappear and the active rows remain unchanged

#### Scenario: Finished rows follow published changes

- **WHEN** a finished missive's status changes from `PhaseDone` to `Done`
  while the toggle is enabled
- **THEN** that row shows the new status without a restart or refresh action

### Requirement: View is scoped to the workspace with no filtering

The missive view SHALL show the current workspace's missives without
filtering by solution, project, sender, or recipient. The finished toggle
is a visibility mode over status, not a content filter. The view SHALL
reflect published changes without requiring a refresh action or a restart.

#### Scenario: Changes reach the open panel

- **WHEN** a missive is created while the missive view is open
- **THEN** the new row appears in the panel without any user refresh

#### Scenario: No filter controls present

- **WHEN** the user inspects the missive view
- **THEN** no solution, project, sender, or recipient filter is offered

### Requirement: Empty state

With no visible rows the missive view SHALL render an empty state rather
than a blank or erroring body. When no missive is active but the finished
toggle is enabled and finished missives exist, the panel SHALL show those
rows instead of the empty state.

#### Scenario: Empty workspace shows empty state

- **WHEN** the workspace has no missives at all
- **THEN** the panel renders its empty state instead of missive rows

#### Scenario: Empty active side with history enabled

- **WHEN** the workspace has no active missives, the finished toggle is
  enabled, and finished missives exist
- **THEN** the panel shows the finished rows and not the empty state

### Requirement: Activating a row opens the missive chain detail

Every missive row — on the active side and on the finished side alike — SHALL
act as an affordance that submits an open intent for that missive's chain
detail. Row activation SHALL NOT change the panel's own display: the rows
shown, the finished toggle state, and the panel's content SHALL be unchanged
by the activation itself.

#### Scenario: Clicking an active row opens the chain detail

- **WHEN** the user activates a `new` or `processing` row
- **THEN** an open intent naming that missive is submitted and the panel's
  row list is unchanged

#### Scenario: Finished rows open the same way

- **WHEN** the finished toggle is enabled and the user activates a
  `PhaseDone` or `Done` row
- **THEN** the same open intent naming that missive is submitted

### Requirement: Row activation performs no service operation

Activating a row SHALL NOT submit any missive operation: no claim, complete,
finalize, delete, or update SHALL be triggered, and the missive's status and
content SHALL be unchanged by the activation.

#### Scenario: Activation leaves status untouched

- **WHEN** the user activates a row whose missive is in `new`
- **THEN** no operation is submitted to the missive service and the row still
  shows the `new` status afterwards

### Requirement: Row menu mirrors the row action descriptors

Right-clicking a missive row — active or finished — SHALL open a context
menu built from the action descriptors the service attached to that row in
the published view, with no round trip to the service. Each descriptor
SHALL appear as one item carrying its service-owned label.

#### Scenario: Right-click opens the menu on an active row

- **WHEN** the user right-clicks an active missive row whose descriptors
  carry only `打开`
- **THEN** a context menu appears offering the item `打开`

#### Scenario: Right-click opens the menu on a finished row

- **WHEN** the finished toggle is enabled and the user right-clicks a
  finished missive row
- **THEN** the same context menu with the single item `打开` appears

#### Scenario: Menu builds with no round trip

- **WHEN** the user right-clicks a missive row
- **THEN** the menu appears without any message being sent to the service
  first

#### Scenario: Forwardable new rows offer the forward entry

- **WHEN** the user right-clicks a `handoff_to_implement` or `common` row in
  `new`
- **THEN** the menu offers `打开` and `转发`

#### Scenario: New common rows offer the complete entry

- **WHEN** the user right-clicks a `common` row in `new`
- **THEN** the menu offers `打开`, `转发`, and `完成`

#### Scenario: Finish and non-forwardable rows carry only the open entry

- **WHEN** the user right-clicks a `common` row outside `new` or a row of
  another type
- **THEN** the menu offers only `打开`

### Requirement: Menu open entry behaves exactly like row activation

Activating the `打开` menu entry SHALL submit the same open intent for
that missive's chain detail as activating the row by left click, SHALL
leave the panel's display unchanged, and SHALL NOT submit any missive
operation — matching the guarantees already held by row activation.

#### Scenario: Menu entry opens the chain detail

- **WHEN** the user right-clicks a missive row and activates `打开`
- **THEN** an open intent naming that missive is submitted, identical to
  the one a left click would submit, and the panel's row list is unchanged

#### Scenario: Menu entry performs no service operation

- **WHEN** the user activates `打开` from the context menu
- **THEN** no missive operation is submitted and the missive's status and
  content are unchanged

#### Scenario: Left click behavior is unchanged

- **WHEN** the user left-clicks a missive row after this change
- **THEN** the open intent is submitted exactly as before, with no menu
  involved

### Requirement: The complete entry submits a complete operation

Activating the `完成` menu entry SHALL submit one complete operation for that
missive through the panel's host seam; the view SHALL NOT change the row's
status locally and SHALL leave the row list to update from the published
snapshots. A failed completion SHALL leave the row unchanged and surface the
failure as a notice.

#### Scenario: Activating complete submits one complete operation

- **WHEN** the user activates `完成` on a `common` row in `new`
- **THEN** exactly one complete request naming that missive is submitted and
  the row still shows its snapshot status until a new snapshot arrives

#### Scenario: Complete activation performs no other action

- **WHEN** the user activates `完成` on a `common` row in `new`
- **THEN** no open intent and no forward request is submitted for that row

#### Scenario: Completed row moves to the finished side

- **WHEN** the complete operation succeeds and the service publishes the new
  snapshot
- **THEN** the row leaves the active side, appears on the finished side with
  status `PhaseDone`, and its menu offers only `打开`

### Requirement: The forward entry requests a forward from the missive domain
Activating `转发` SHALL submit a forward request naming that missive to the missive domain. The view SHALL NOT query agents, list candidates, or present any in-panel selection popup; any selection or notification dialog SHALL be presented by the dialog module overlay. The view SHALL NOT deliver or record by itself; the resulting row state arrives through the published snapshots.

#### Scenario: Activation submits one forward request
- **WHEN** the user activates `转发` on a `handoff_to_implement` row in `new`
- **THEN** one forward request naming that missive is submitted and no in-panel popup is opened

#### Scenario: No candidate list in the panel
- **WHEN** the user activates `转发` while the project holds two idle sessions
- **THEN** the panel itself lists no candidates and offers no session-creation entry

#### Scenario: A failed or cancelled forward leaves the row forwardable
- **WHEN** a requested forward ends without delivery
- **THEN** the row still shows the handoff in `new` and `转发` remains available for retry

#### Scenario: Activation on a new common row submits one forward request
- **WHEN** the user activates `转发` on a `common` row in `new`
- **THEN** one forward request naming that missive is submitted and no in-panel popup is opened
