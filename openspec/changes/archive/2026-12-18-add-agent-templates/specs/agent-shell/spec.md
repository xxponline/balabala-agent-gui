# Spec Delta

## REMOVED Requirements

### Requirement: Agent sessions start with the trust choice made at the entry

**Reason**: The plain and trusted session entries retire; trust is now a field
of the agent template chosen in the creation picker, and the template sets an
explicit `--approve` or `--no-approve` override instead of the plain entry's
"no flag" behavior.

**Migration**: Sessions are created from the single session entry plus the
template picker; the chosen template's trust flag decides between `--approve`
and `--no-approve` (see the added requirement below and `agent-templates`).

## ADDED Requirements

### Requirement: Agent sessions start with the chosen template's trust flag

A session created from a project or worktree row SHALL start its `pi` process
with the trust flag of the agent template chosen in the creation picker:
trusted templates pass `--approve`, untrusted templates pass `--no-approve`.
The override SHALL belong to that run only, SHALL NOT be persisted by this
application, and SHALL NOT change how any other session starts.

#### Scenario: Trusted template trusts project-local files for this run

- **WHEN** a session is created from a template whose trust flag is enabled
- **THEN** its `pi` process starts with `--approve`, and that session's trust
  report reads trusted

#### Scenario: Untrusted template denies trust

- **WHEN** a session is created from a template whose trust flag is disabled
  in a directory the agent has previously trusted
- **THEN** its `pi` process starts with `--no-approve`, ignoring the agent's
  own store for this run

#### Scenario: The choice does not leak between sessions

- **WHEN** a trusted session exists and the user then creates a session from
  an untrusted template in the same directory
- **THEN** the second process carries `--no-approve`, both sessions stay
  open, and each keeps its own outcome

#### Scenario: Nothing is written to the trust store

- **WHEN** sessions are created from trusted and untrusted templates and
  later closed
- **THEN** this application has persisted no trust decision, and revoking or
  saving trust remains the agent's own command

#### Scenario: Only the override differs between templates

- **WHEN** two templates differ only in their trust flag and the same row is
  used for both
- **THEN** naming, working directory, activation and console attachment are
  identical, and only the launched process's trust override differs
