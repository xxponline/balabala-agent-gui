# agent-service Specification

## Purpose

Owns the in-process agent session service's contract: how sessions are
created and named within their container, plus the lifecycle control and
projection surface the GUI drives. Session runtime rendering stays in
`agent-shell`; tree-row affordances and row display stay in
`workspace-overview`.

## Requirements


### Requirement: Per-container session naming

On create, the agent session service SHALL assign the session an
auto-incrementing name `pi-N` within its root container — a project root
and each worktree root are distinct containers — with N starting at 1 and
never reused within a container, yielding the display name
`<root-last-segment>/pi-N`.

#### Scenario: First session in a project

- **WHEN** a session is created for project root `/Users/me/code/foo`
- **THEN** the session is named `foo/pi-1`

#### Scenario: Counters are independent per container

- **WHEN** one session is created for project `foo` and one for its
  worktree `feat-x`
- **THEN** each root counts on its own, so the two sessions are named
  `foo/pi-1` and `feat-x/pi-1`

#### Scenario: Counter is never reused after close

- **WHEN** all sessions rooted at `/p3` are closed and a new session is
  then created for that same root
- **THEN** the new session is named `p3/pi-2`, not `p3/pi-1`

### Requirement: Idle sessions of a project are queryable

The service SHALL answer a query naming a project node id, the worktree
paths registered under that project, and an idle flag with the sessions
rooted at that project or at any of those worktrees whose state is idle —
running and not busy. Each match SHALL be identified by its opaque
composite identity, the same string its missives use as sender id, together
with its display name. Sessions of other projects and their worktrees, or
starting, exited, or busy sessions, SHALL NOT appear. Answering the query
SHALL NOT disturb the sessions.

#### Scenario: Only idle sessions of the named project match

- **WHEN** a query names project `project:///p` with no worktree paths
  while `/p` holds one idle session, one busy session, and one exited
  session, and `/q` holds one idle session
- **THEN** exactly the one idle session of `/p` is returned, identified by
  its composite identity and display name

#### Scenario: Worktree sessions of the same project match

- **WHEN** a query names project `project:///p` with the worktree path
  `/p/.balabala.worktrees/feat` while `/p` holds one idle session, that
  worktree holds one idle session, and `/q` holds one idle session
- **THEN** the idle session of `/p` and the idle session of its worktree
  are returned, and the idle session of `/q` is not

#### Scenario: A forwarded-to identity routes like a sender identity

- **WHEN** a returned composite identity is later used to address that
  session
- **THEN** it matches the session the same way a missive sender id does

#### Scenario: The query is read-only

- **WHEN** the query is answered
- **THEN** no session changes state and no session control operation is
  triggered
