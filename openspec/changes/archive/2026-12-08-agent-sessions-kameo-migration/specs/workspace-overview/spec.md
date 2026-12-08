# Spec Delta

## MODIFIED Requirements

### Requirement: Project session creation

The system SHALL provide a `[+ agent]` button at the bottom of each project
row's agent list. Clicking it SHALL create a new agent session inside that
project with the name assigned by the agent session service (naming
semantics live in `agent-service`), display it as `<project>/pi-N`, start
an embedded session driving the `pi` agent process, and make it the
active session in the main pane. If no project exists, no `[+ agent]`
button SHALL render.

#### Scenario: First session

- **WHEN** the user expands a previously empty project `foo` rooted at
  `/Users/me/code/foo` and clicks `[+ agent]`
- **THEN** a new item labelled `foo/pi-1` appears indented under the project,
  the main pane shows that session's output area, and the session's `pi`
  process runs with cwd `/Users/me/code/foo`

#### Scenario: Multiple sessions

- **WHEN** the user clicks `[+ agent]` twice in a row inside project `foo`
- **THEN** the sidebar contains `foo/pi-1` and `foo/pi-2`, and `foo/pi-2` is
  the active session shown in the main pane

#### Scenario: Independent counters per project

- **WHEN** the user creates one agent in project `foo` and one agent in
  project `bar`
- **THEN** the sidebar shows both `foo/pi-1` and `bar/pi-1` as separate items

#### Scenario: No project renders no button

- **WHEN** the workspace has zero projects
- **THEN** no `[+ agent]` button is rendered anywhere in the sidebar

### Requirement: Worktree session creation

The system SHALL provide a `[+ agent]` button at the bottom of each
worktree row's agent list. Clicking it SHALL create a new agent session
rooted at that worktree's path with the name assigned by the agent
session service (naming semantics live in `agent-service`), display it
as `<worktree>/pi-N` indented under the worktree row, and make it the
active session in the main pane. A project whose worktree layer is empty
renders no such button.

#### Scenario: First session in a worktree

- **WHEN** the user expands project `foo`, whose worktree `feat-x` has no
  sessions, and clicks that worktree's `[+ agent]`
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

- **WHEN** a project has agent sessions and one or more worktree
  sessions
- **THEN** the project's agent rows and its `[+ agent]` render
  immediately after the project row, and each worktree row with its
  agent rows and its own `[+ agent]` renders after the project block

#### Scenario: Empty worktree layer renders no button

- **WHEN** the workspace has a project with an empty worktree layer
- **THEN** no worktree-level `[+ agent]` button renders for that project
