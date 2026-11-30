# Spec Delta

## MODIFIED Requirements

### Requirement: Session working directory

A newly created session's embedded `pi` process SHALL run with its working
directory equal to the root of the container it was created in: the owning
project's root path for sessions created from a project row, or the
worktree's path for sessions created from a worktree row.

#### Scenario: Cwd equals project root

- **WHEN** the user creates a session in project `foo` rooted at
  `/Users/me/code/foo`, a directory outside the workspace
- **THEN** the `pi` process runs with cwd `/Users/me/code/foo`, not the
  workspace directory

#### Scenario: Cwd equals worktree path

- **WHEN** the user creates a session from the worktree row `feat-x`,
  whose path is `/Users/me/ws/.balabala.worktrees/feat-x`
- **THEN** the `pi` process runs with cwd
  `/Users/me/ws/.balabala.worktrees/feat-x`, not the project root and not
  the workspace directory

## ADDED Requirements

### Requirement: Worktree session creation

The system SHALL provide a `[+ agent]` button at the bottom of each
worktree row's agent list. Clicking it SHALL create a new agent session
rooted at that worktree's path, assign a per-worktree auto-incrementing
name `pi-N` (independent of the owning project's counter), display it as
`<worktree>/pi-N` indented under the worktree row, and make it the active
session in the main pane. A project whose worktree layer is empty renders
no such button.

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
