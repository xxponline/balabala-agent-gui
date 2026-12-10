# Spec Delta

> `add-missive-chain-detail`: rows of the missive panel gain one interaction —
> activating a row opens that missive's chain detail elsewhere in the
> workbench. The panel's own display semantics (two sides, finished toggle,
> no filtering) are unchanged.

## ADDED Requirements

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
