# Spec Delta

## ADDED Requirements

### Requirement: Sessions record their location at creation
On create, the service SHALL record each session's location — solution identity when created from a workspace entry, owning project node id, optional worktree path, and working directory — and SHALL carry it in the session projection for the session's lifetime. Closing the session SHALL discard it. The recorded location SHALL NOT alter the session's composite identity.

#### Scenario: Session created at a project root
- **WHEN** a session is created from project `project:///p` under solution `solution://s` with no worktree
- **THEN** the projection shows solution `solution://s`, project `project:///p`, no worktree, and the project root as its working directory

#### Scenario: Session created at a worktree
- **WHEN** a session is created from worktree `/p/.balabala.worktrees/feat` of project `project:///p` under solution `solution://s`
- **THEN** the projection shows solution `solution://s`, project `project:///p`, worktree `/p/.balabala.worktrees/feat`, and that worktree path as its working directory

#### Scenario: Session created without workspace context
- **WHEN** a session is created for root `/p` without solution or worktree information
- **THEN** the projection shows project `project:///p`, no solution, no worktree, and `/p` as its working directory

#### Scenario: Location travels with session lifetime
- **WHEN** the session is closed
- **THEN** its recorded location disappears with it and is not reused by later sessions

## MODIFIED Requirements

### Requirement: Idle sessions of a project are queryable
The service SHALL answer a query naming a project node id and an idle flag with the sessions whose recorded owning project is that project and whose state is idle — running and not busy. Sessions created at that project's root or at any of its worktrees belong to that project. Each match SHALL be identified by its opaque composite identity, the same string its missives use as sender id, together with its display name (the custom display name when set, otherwise the auto name). Sessions of other projects, or starting, exited, or busy sessions, SHALL NOT appear. Answering the query SHALL NOT disturb the sessions.

#### Scenario: Only idle sessions of the named project match

- **WHEN** a query names project `project:///p` while `/p` holds one idle session, one busy session, and one exited session, and `/q` holds one idle session
- **THEN** exactly the one idle session of `/p` is returned, identified by its composite identity and display name

#### Scenario: Worktree sessions of the same project match

- **WHEN** a query names project `project:///p` while `/p` holds one idle session created at the project root, a session created at the project's worktree `/p/.balabala.worktrees/feat` is idle, and `/q` holds one idle session
- **THEN** the idle session of `/p` and the idle session created at its worktree are returned, and the idle session of `/q` is not

#### Scenario: A forwarded-to identity routes like a sender identity

- **WHEN** a returned composite identity is later used to address that session
- **THEN** it matches the session the same way a missive sender id does

#### Scenario: Renamed session reports its display name

- **WHEN** a query matches a session whose display name was set to `后端重构`
- **THEN** that session is returned with its unchanged composite identity and the display name `后端重构`

#### Scenario: The query is read-only

- **WHEN** the query is answered
- **THEN** no session changes state and no session control operation is triggered
