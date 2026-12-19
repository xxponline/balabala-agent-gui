# Spec Delta

## REMOVED Requirements

### Requirement: Row offers a right-click context menu

**Reason**: 场景标题 `Only new handoff rows offer the forward entry` 随动作
描述符扩为「`new` 的 `common` 行也有 `转发` 与 `完成`」而更名；OpenSpec 的
MODIFIED 不允许改场景标题（会判为场景丢失），故按更名后重新签发，并补
`完成` 项场景。

**Migration**: 见 ADDED → `Row menu mirrors the row action descriptors`。

## ADDED Requirements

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

## MODIFIED Requirements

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
