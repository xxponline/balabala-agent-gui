# Spec Delta

## ADDED Requirements

### Requirement: Agent row rename entry
Right-clicking an agent row in the solution-overview SHALL open a context
menu offering a rename entry alongside no other entry that mutates the
session; activating it SHALL request a rename confirmation for that session
through the dialog flow without changing the active session, the session
state, or its displayed name by itself.

#### Scenario: Rename entry opens the input dialog
- **WHEN** the user right-clicks an agent row and activates the rename entry
- **THEN** the rename input dialog is requested for that session, prefilled
  with its current display name, and the session's active state and name are
  unchanged until the dialog is confirmed

#### Scenario: Right-click does not select the session
- **WHEN** the user right-clicks an agent row that is not the active session
- **THEN** the active session and the main pane are unchanged

## MODIFIED Requirements

### Requirement: Agent item display

Each agent item in the solution-overview SHALL be indented under its parent
project row and SHALL display the session's display name — the custom
display name when one is set, otherwise the prefixed auto name (e.g.
`foo/pi-1`) — a status badge, and a close button visible on hover. The badge
SHALL reflect activity under lifecycle: red for `exited` regardless of the
last observed activity; otherwise yellow while the agent executes (a run is
active — streaming, tool calling, or compaction) and green while waiting for
user input, including a just-created session.

#### Scenario: Waiting session shows green

- **WHEN** a session is alive and its agent is waiting for user input,
  including a session just created that has not begun executing
- **THEN** the sidebar item shows the display name (the prefixed auto name
  when unset) with a green badge

#### Scenario: Renamed session shows the custom display name

- **WHEN** a session's display name is set to `后端重构`
- **THEN** its sidebar item shows `后端重构` in place of the prefixed auto
  name, with its badge unchanged

#### Scenario: Executing session shows yellow

- **WHEN** a session is alive and its agent is streaming, calling tools, or
  compacting
- **THEN** the sidebar item shows a yellow badge, and the badge flips back
  to green when execution ends and the session returns to waiting for input

#### Scenario: Exited session shows red

- **WHEN** a session's `pi` process ends its agent connection
- **THEN** the sidebar item switches its badge to red (`exited`), regardless
  of the activity observed before the exit, and remains in the sidebar until
  the user closes it

#### Scenario: Close button on hover

- **WHEN** the user hovers the pointer over a sidebar agent item
- **THEN** a close button (`x`) becomes visible on that item
