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
