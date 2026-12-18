# Spec Delta

## REMOVED Requirements

### Requirement: Project session creation

**Reason**: The two trust entries retire in favor of one session entry that
opens the agent template picker; the template supplies trust and the rest of
the launch recipe.

**Migration**: Project rows declare the single session entry; activating it
opens the template picker and confirming a template creates the session (see
the added requirement below).

### Requirement: Worktree session creation

**Reason**: The two trust entries retire in favor of one session entry that
opens the agent template picker; the template supplies trust and the rest of
the launch recipe.

**Migration**: Worktree rows declare the same single session entry as project
rows; activating it opens the template picker and confirming a template creates
the session (see the added requirement below).

## ADDED Requirements

### Requirement: Project session creation via the template picker

The system SHALL offer session creation through a project row's context menu
with a single session entry. Activating it SHALL open the agent template
picker; confirming a template SHALL create a session in that project with that
template's recipe, named by the agent session service, displayed as
`<project>/pi-N`, driving an embedded `pi` process, and made the active
session. The project row SHALL NOT render a session-creation button.

#### Scenario: First session

- **WHEN** the user right-clicks an empty project `foo` rooted at
  `/Users/me/code/foo`, activates the session entry, and confirms Default in
  the picker
- **THEN** a new item labelled `foo/pi-1` appears indented under the project,
  the main pane shows that session's output area, and the session's `pi`
  process runs with cwd `/Users/me/code/foo`

#### Scenario: Multiple sessions

- **WHEN** the user activates the project's session entry twice in a row and
  confirms a template each time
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

#### Scenario: Project session entry opens the template picker

- **WHEN** the user right-clicks a project row and activates its session entry
- **THEN** the template picker opens and no session is created until a
  template is confirmed

### Requirement: Worktree session creation via the template picker

The system SHALL offer session creation for a worktree through that worktree
row's context menu with the same single session entry as a project row.
Confirming a template in the picker SHALL create a session rooted at that
worktree's path using the template's recipe, displayed as `<worktree>/pi-N`
indented under the worktree row and made active. The row SHALL NOT render a
session-creation button.

#### Scenario: First session in a worktree

- **WHEN** the user right-clicks the worktree row `feat-x`, which has no
  sessions, activates its session entry, and confirms Default in the picker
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
  while the project row's own session entry remains available
