# Spec Delta

## REMOVED Requirements

### Requirement: Project and worktree nodes declare session entries

**Reason**: The plain and trusted session entries retire; a single session
entry opens the agent template picker, and the chosen template supplies trust
and tool settings rather than a second hardcoded entry.

**Migration**: Project and worktree nodes declare one view-executed session
entry (see the added requirement below); the service still executes no
session action and rejects an invoke naming the entry id.

## ADDED Requirements

### Requirement: Project and worktree nodes declare a session entry

The workspace service SHALL declare one session entry on every project and
worktree node it publishes, executed by the view, since starting a session is
not this service's operation. The entry's id and label stay owned by the
declaring service and the descriptor carries no toggle value; an invoke naming
its id is rejected without changing state. The entry opens the agent template
picker; trust and tools come from the template.

#### Scenario: Both row kinds carry the session entry

- **WHEN** the view reads a snapshot with a git-managed project and one of its
  worktrees
- **THEN** the project node and the worktree node each carry the single
  session entry with the service's label

#### Scenario: A declared session entry is executed by the view

- **WHEN** the view renders the menu of a project or worktree node
- **THEN** the session entry appears there while the view still sends this
  service no invoke message for it

#### Scenario: The session entry is not a toggle

- **WHEN** the view reads the session descriptor
- **THEN** it carries no current value, so the menu renders no checked state
  for it

#### Scenario: Invoking a session entry changes nothing

- **WHEN** an invoke message names the session entry id against this service
- **THEN** no state, file, or handoff changes and the failure names that
  action id
