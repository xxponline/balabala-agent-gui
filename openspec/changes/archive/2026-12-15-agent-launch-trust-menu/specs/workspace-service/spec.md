# Spec Delta

## ADDED Requirements

### Requirement: Project and worktree nodes declare session entries

The workspace service SHALL declare two session entries on every project and
worktree node it publishes — a plain one, and one stating that project-local
files are trusted for the session's run — each executed by the view, since
starting a session is not this service's operation. Ids and labels stay owned by
the declaring service and the descriptors carry no toggle value; an invoke naming
either id is rejected without changing state.

#### Scenario: Both row kinds carry both entries

- **WHEN** the view reads a snapshot with a git-managed project and one of its
  worktrees
- **THEN** the project node and the worktree node each carry the plain session
  entry and the trusted variant, with the service's labels

#### Scenario: A declared session entry is executed by the view

- **WHEN** the view renders the menu of a project or worktree node
- **THEN** both session entries appear there while the view still sends this
  service no invoke message for them

#### Scenario: Session entries are not toggles

- **WHEN** the view reads either session descriptor
- **THEN** it carries no current value, so the menu renders no checked state
  for it

#### Scenario: Invoking a session entry changes nothing

- **WHEN** an invoke message names either session id against this service
- **THEN** no state, file, or handoff changes and the failure names that
  action id
