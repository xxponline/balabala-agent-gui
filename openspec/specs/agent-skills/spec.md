# agent-skills Specification

## Purpose

Workspace-scoped skills: the workspace side answers which skill directories
exist for the open workspace, and the agent side injects them into every
session's pi launch arguments so that workspace-shared skills apply to all
sessions launched from that workspace.

## Requirements

### Requirement: Workspace answers its skill directories

The workspace side SHALL answer, for the currently bound workspace, the list
of directories directly under the workspace root whose name equals `skills`
ignoring ASCII case and which are directories. Non-directory entries with a
matching name SHALL be ignored. Multiple matching directories SHALL all be
returned in a deterministic order. An unbound workspace or a workspace with
no match SHALL answer with an empty list and no error.

#### Scenario: Case-insensitive directory name matches

- **WHEN** the open workspace contains a directory named `Skills` (or `SKILLS` or `skills`) at its root
- **THEN** the workspace answers with that directory's path

#### Scenario: No matching directory answers empty

- **WHEN** the open workspace has no root entry named `skills` in any letter case
- **THEN** the workspace answers with an empty list and no error

#### Scenario: Unbound workspace answers empty

- **WHEN** no workspace is bound
- **THEN** the workspace answers with an empty list and no error

#### Scenario: Non-directory entry is ignored

- **WHEN** the workspace root contains a regular file named `skills`
- **THEN** the workspace answers with an empty list

#### Scenario: Multiple matching directories are all answered

- **WHEN** the workspace root contains both a `skills` directory and a `Skills` directory
- **THEN** the workspace answers with both paths in a deterministic order

### Requirement: Skill lookup is workspace-level and fresh per session

The skills answer SHALL be derived from the open workspace root, independent
of the session's working directory (project root or worktree path). The
lookup SHALL run on every session creation with no caching across sessions, so
a skills directory added or removed after the workspace was opened is
reflected in the next created session.

#### Scenario: Lookup follows the workspace root, not the session directory

- **WHEN** a session is created at a project root or worktree path that has no `skills` directory of its own, while the open workspace root has one
- **THEN** the workspace still answers with the workspace root's `skills` directory

#### Scenario: Directory added after workspace open is picked up

- **WHEN** a `skills` directory is created in the workspace root after the workspace was opened and then a session is created
- **THEN** that session's launch arguments include the new skills directory

### Requirement: Session launch injects skill directories

When the workspace answers one or more skill directories, session creation
SHALL pass each directory to the pi process as `--skill <dir>` in its launch
arguments, alongside the existing template-driven launch arguments (tool
allowlist, staged system prompt, trust flag). When the answer is empty, no
`--skill` argument SHALL be passed. A missing skills directory, an unbound
workspace, or an unreachable workspace answer SHALL NOT block session
creation.

#### Scenario: Skills directory is injected

- **WHEN** a session is created while the workspace root has a `skills` directory
- **THEN** the pi launch arguments contain `--skill` followed by that directory's path

#### Scenario: No skills directory means no flag

- **WHEN** a session is created while the workspace root has no matching skills directory
- **THEN** the pi launch arguments contain no `--skill` and the session is created normally

#### Scenario: Skill injection preserves existing launch arguments

- **WHEN** a session is created with a template that enables tools and carries a system prompt, and the workspace has a skills directory
- **THEN** the launch arguments still carry the tool allowlist, the staged `--system-prompt`, and the template trust flag, in addition to `--skill`

#### Scenario: Unreachable workspace answer does not block creation

- **WHEN** the workspace side cannot be reached while creating a session
- **THEN** the session is still created with no `--skill` argument
