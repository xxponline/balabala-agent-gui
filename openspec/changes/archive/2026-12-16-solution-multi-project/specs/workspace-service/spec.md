# Spec Delta

## MODIFIED Requirements

### Requirement: Create and configure operations are idempotent

Operations that create or configure a solution SHALL be idempotent: re-sending
the same create request for an existing solution SHALL NOT duplicate it, and
re-applying the same configuration SHALL leave state unchanged and SHALL NOT
re-trigger handoffs. The service SHALL expose these idempotent checks as
shared utilities that view layers use for the same guarantees before sending.
All user-initiated solution writes SHALL travel through a single invoke
message carrying the action id, the target node, and any arguments; a
configure request SHALL carry every flag value the caller specifies in that
one message, with an unspecified value left unchanged, and MAY carry the full
project-path list, which SHALL replace the stored list by value in the listed
order — an omitted list leaves the stored paths untouched. A configure
operation's target SHALL be resolved from that node rather than supplied
separately, and an unresolvable node or unknown action id SHALL be rejected
without changing state.

#### Scenario: Re-adding an existing solution changes nothing

- **WHEN** a create request repeats a solution already in the workspace by
  name
- **THEN** the solution set is unchanged and no duplicate project or
  handoff results

#### Scenario: Re-applying the same configuration is a no-op

- **WHEN** a configure request repeats the solution's current flag values
- **THEN** state, the persisted file, and the handoff tree are unchanged

#### Scenario: One request sets both flags

- **WHEN** a configure request carries a value for each of the two flags and
  either differs from the solution's current value
- **THEN** the solution ends up carrying both requested values and a single
  resulting snapshot is published to watchers

#### Scenario: Unspecified flag stays untouched

- **WHEN** a configure request carries a value for one flag and omits the
  other
- **THEN** only the named flag changes and the omitted one keeps its stored
  value

#### Scenario: Paths list replaces by value

- **WHEN** a configure request supplies a project-path list differing from
  the stored one
- **THEN** the persisted item carries exactly the supplied paths in the
  supplied order, one project per path, and a single resulting snapshot is
  published

#### Scenario: Omitted paths list stays untouched

- **WHEN** a configure request carries flag values and no paths list
- **THEN** the stored project paths and their projects are unchanged

#### Scenario: Target comes from the invoke node

- **WHEN** the view invokes a configuration action naming a solution node
- **THEN** the configuration applies to that node's solution, with no
  separate target field in the message

#### Scenario: Unknown action id changes nothing

- **WHEN** an invoke message carries an action id the service did not
  declare
- **THEN** no state or file changes and the failure is reported

### Requirement: Solution load failures surface as structured errors

When loading fails — the solutions file cannot be parsed, an item declares an
unknown `SolutionType`, any of a `simple` item's project paths does not exist
on disk, or the file repeats a solution name or a project path — the service
SHALL reply with the failure reason and SHALL NOT return partial project
state. Every load boundary (workspace open chosen at startup, explicit
reload) SHALL present the error dialog and SHALL NOT open the workspace.

#### Scenario: Corrupt file at startup

- **WHEN** the user chooses a workspace at startup whose
  `balabala.solutions.json` contains invalid JSON
- **THEN** the load reply carries the parse failure, an error dialog
  describes it, and the workspace is not opened

#### Scenario: Failed load yields no partial tree

- **WHEN** one item's project path is missing on disk and others are valid
- **THEN** the reply is the failure only — no partial project tree is
  returned or cached

#### Scenario: Duplicate identity fails the load

- **WHEN** the file repeats a solution name or a project path
- **THEN** the load reply carries the duplicate's name or path as the
  failure reason and no partial project tree is returned

## ADDED Requirements

### Requirement: Path removal requires no session under the project

A configure request whose supplied project-path list omits a currently stored
path SHALL be rejected while any session of any status — including exited —
anchors under the removed project's root or one of its registered worktree
paths; the rejection SHALL name the blocking session and leave state
unchanged. With no anchoring session, the removal SHALL apply. Hand-edited
files are not gated at load: this gate covers the configuration operation.

#### Scenario: Removal blocked by a running session

- **WHEN** a configure request removes a path under whose root a running
  session anchors
- **THEN** the request is rejected, the rejection names that session, and
  the stored paths are unchanged

#### Scenario: Removal blocked by an exited session

- **WHEN** the only session under the removed root has exited
- **THEN** the request is still rejected until that session no longer
  anchors there

#### Scenario: Worktree sessions block removal of their project

- **WHEN** a session anchors under one of the removed project's registered
  worktree paths
- **THEN** the request is rejected and names that session

#### Scenario: Sessions of other projects do not block

- **WHEN** sessions anchor under other projects' roots or worktrees and none
  under the removed project
- **THEN** the removal applies and only that path's project leaves the tree

### Requirement: Project membership changes preserve worktree registrations

Removing a project path from a solution SHALL NOT delete or forget its
registered worktrees: their registrations remain keyed by the project root.
Adding the same path again — to any solution — SHALL restore the project's
worktree rows from those registrations without re-registering them.

#### Scenario: Re-adding a path restores its worktrees

- **WHEN** a path with two registered worktrees is removed and later added
  again
- **THEN** its project row reappears with the same two worktree rows

#### Scenario: Removal deletes nothing on disk

- **WHEN** a path is removed from a solution
- **THEN** its worktree directories and their registrations remain intact
