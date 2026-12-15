# Spec Delta

## MODIFIED Requirements

### Requirement: Project session creation

The system SHALL offer session creation through a project row's context menu, declaring two entries: one under the default project-trust policy, one with the project's local files trusted for that run. Activating either SHALL create a session in that project, named by the agent session service (naming semantics live in `agent-service`), displayed as `<project>/pi-N`, driving an embedded `pi` process, and made the active session. The project row SHALL NOT render a session-creation button.

#### Scenario: First session

- **WHEN** the user right-clicks an empty project `foo` rooted at
  `/Users/me/code/foo` and activates the session entry
- **THEN** a new item labelled `foo/pi-1` appears indented under the project,
  the main pane shows that session's output area, and the session's `pi`
  process runs with cwd `/Users/me/code/foo`

#### Scenario: Multiple sessions

- **WHEN** the user activates the project's session entry twice in a row
- **THEN** the sidebar contains `foo/pi-1` and `foo/pi-2`, and `foo/pi-2` is
  the active session shown in the main pane

#### Scenario: Independent counters per project

- **WHEN** the user creates one agent in project `foo` and one agent in
  project `bar`
- **THEN** the sidebar shows both `foo/pi-1` and `bar/pi-1` as separate items

#### Scenario: No button remains where the project block is

- **WHEN** the user expands a project that already has agent sessions
- **THEN** the block renders its agent rows and no session-creation button,
  and starting another session goes through the project row's menu

#### Scenario: No project renders no button

- **WHEN** the workspace has zero projects
- **THEN** no `[+ agent]` button is rendered anywhere in the sidebar, and
  with no project row there is also no project session entry to activate

#### Scenario: Both entries offered on a project row

- **WHEN** the user right-clicks a project row
- **THEN** the menu offers the plain session entry and the trusted variant,
  and activating either creates exactly one session in that project

### Requirement: Worktree session creation

The system SHALL offer session creation for a worktree through that worktree
row's context menu, with the same two entries as a project row, creating a
session rooted at that worktree's path with the name assigned by the agent
session service and displaying it as `<worktree>/pi-N` indented under the
worktree row, making it the active session in the main pane. A worktree row
SHALL carry these entries whether or not it already has sessions, and SHALL NOT
render a session-creation button.

#### Scenario: First session in a worktree

- **WHEN** the user right-clicks the worktree row `feat-x`, which has no
  sessions, and activates its session entry
- **THEN** an item labelled `feat-x/pi-1` appears indented under the
  worktree row `feat-x`, and the session's `pi` process runs with cwd
  `/Users/me/ws/.balabala.worktrees/feat-x`

#### Scenario: Counters are independent per container

- **WHEN** the user creates one session in project `foo` and one session
  in its worktree `feat-x`
- **THEN** the sidebar shows `foo/pi-1` under the project row and
  `feat-x/pi-1` under the worktree row as separate items

#### Scenario: Worktree session renders under its worktree row

- **WHEN** a session exists with a root equal to a registered worktree
  path while the owning project also has its own sessions
- **THEN** the worktree's session renders beneath the worktree row, not
  among the project-level agent rows

#### Scenario: Project block precedes worktree blocks

- **WHEN** a project has agent sessions and one or more worktree rows with
  agent sessions
- **THEN** the project's agent rows render immediately after the project row,
  and each worktree row with its agent rows renders after the project block

#### Scenario: Empty worktree layer renders no button

- **WHEN** the workspace has a project with an empty worktree layer
- **THEN** no worktree row renders, so no worktree-level session entry exists,
  while the project row's own session entries remain available
