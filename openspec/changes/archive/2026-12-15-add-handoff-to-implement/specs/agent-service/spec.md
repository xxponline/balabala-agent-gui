# Spec Delta

## ADDED Requirements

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
