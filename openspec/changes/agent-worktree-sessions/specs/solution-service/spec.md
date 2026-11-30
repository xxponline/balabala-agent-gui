# Spec Delta

## MODIFIED Requirements

### Requirement: Worktree deletion requires no running agent and git's own cleanliness check

Deleting a worktree SHALL be refused while any agent session — in any
state, including exited — is rooted in the owning project's root or that
worktree's path, so deletion clears the session list first. Otherwise it
SHALL run the system git worktree remove without force, so git's own
cleanliness check decides: a worktree with modified or untracked files
stays in place, with the refusal surfaced as the action's failure notice.
A successful deletion removes the working copy and its git worktree
metadata.

#### Scenario: Running agent blocks deletion

- **WHEN** the user deletes a worktree of a project that has a session in
  the starting or running state
- **THEN** deletion is refused with a notice and the worktree is untouched

#### Scenario: Exited session in the worktree blocks deletion

- **WHEN** the user deletes a worktree whose only session has exited
- **THEN** deletion is refused with a notice naming the session, and the
  worktree is untouched

#### Scenario: Exited session in the owning project blocks deletion

- **WHEN** the user deletes a worktree of a project whose only session has
  exited
- **THEN** deletion is refused with a notice naming the session, and the
  worktree is untouched

#### Scenario: Dirty worktree is refused by git's check

- **WHEN** the user deletes a worktree that contains an uncommitted file
- **THEN** git's cleanliness check refuses the removal, the directory and
  its metadata remain, and the failure is surfaced as the action's notice

#### Scenario: Clean idle worktree is removed

- **WHEN** the user deletes a clean worktree of a project with no agent
  sessions at all
- **THEN** the working copy and its git worktree metadata are removed and
  the snapshot no longer lists it
