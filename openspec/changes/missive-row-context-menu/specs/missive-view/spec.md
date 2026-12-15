# Spec Delta

## ADDED Requirements

### Requirement: Row offers a right-click context menu

Right-clicking a missive row — on the active side and on the finished side
alike — SHALL open a context menu whose items come from the action
descriptors the missive service attached to that row in the published
view, with no message sent to the service to build the menu. The menu
SHALL offer exactly one item, `打开`, in this version.

#### Scenario: Right-click opens the menu on an active row

- **WHEN** the user right-clicks an active missive row
- **THEN** a context menu appears offering the single item `打开`

#### Scenario: Right-click opens the menu on a finished row

- **WHEN** the finished toggle is enabled and the user right-clicks a
  finished missive row
- **THEN** the same context menu with the single item `打开` appears

#### Scenario: Menu builds with no round trip

- **WHEN** the user right-clicks a missive row
- **THEN** the menu appears without any message being sent to the service
  first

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
