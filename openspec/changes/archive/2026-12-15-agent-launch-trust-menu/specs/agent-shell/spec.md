# Spec Delta

## ADDED Requirements

### Requirement: Agent sessions start with the trust choice made at the entry

A session created from a project or worktree row SHALL start its `pi` process
under the trust choice that entry states: the plain entry passes no trust
override, leaving the decision to the agent's own trust store, and the trusted
variant runs that process with project-local files trusted for this run only.
The choice SHALL belong to the session, SHALL NOT be persisted by this
application, and SHALL NOT change how any other session starts.

#### Scenario: Plain entry passes no override

- **WHEN** a session is created from the plain entry in a directory the agent
  has not trusted
- **THEN** its `pi` process starts with no trust override, and the session is
  usable under whatever the agent's own store decides

#### Scenario: Trusted variant trusts project-local files for this run

- **WHEN** a session is created from the trusted entry in that same directory
- **THEN** its `pi` process starts with project-local files trusted for this
  run, and that session's trust report reads trusted

#### Scenario: The choice does not leak between sessions

- **WHEN** a trusted session exists and the user then creates a plain session
  in the same directory
- **THEN** the second process carries no trust override, both sessions stay
  open, and each keeps its own outcome

#### Scenario: Nothing is written to the trust store

- **WHEN** either kind of session is created and later closed
- **THEN** this application has persisted no trust decision, and revoking or
  saving trust remains the agent's own command

#### Scenario: Only the override differs between the two entries

- **WHEN** the same row is used for both entries
- **THEN** naming, working directory, activation and console attachment are
  identical, and only the launched process's trust override differs

### Requirement: Every pi launch reports its project trust state

Every `pi` process this application starts SHALL additionally load the
engine's trust-report extension, alongside any tool-bridge extension, so that an
untrusted session is visible in the console instead of being inferred. If that
extension cannot be staged the session SHALL still start and trust SHALL remain
unknown: unknown and trusted report no hint, and this application SHALL NOT
claim trust state in its own chrome.

#### Scenario: The report extension rides on every session

- **WHEN** any session starts, whether or not it carries an injected tool
  bridge
- **THEN** its launch arguments include the trust-report extension as an
  additional extension argument, next to the tool bridge's own

#### Scenario: An untrusted session says so in the console

- **WHEN** a session's process reports the directory untrusted
- **THEN** the console shows the engine's untrusted hint inside its status
  area, naming the agent's own trust command as the way out

#### Scenario: Staging failure degrades instead of failing

- **WHEN** the report extension cannot be written before a session starts
- **THEN** the session still starts normally, the reason is logged, and no
  hint is shown because the state is unknown rather than untrusted

#### Scenario: The interface layer makes no trust claim

- **WHEN** the user inspects session rows, badges, or the status bar
- **THEN** none of them state a trust outcome, since the only reported place
  is the console's own status area

## MODIFIED Requirements

### Requirement: Session control failure feedback

Session control requests initiated from the solution-overview — selecting,
creating, or closing a session — SHALL give visible feedback when a request
fails or times out before taking effect: session state, active selection, and
displayed content SHALL remain as they were, and a notice SHALL name the
failed action. Input injection (keystrokes, wheel, clicks) is
fire-and-forget and SHALL NOT emit failure notices.

#### Scenario: Failed close keeps the session

- **WHEN** the user closes a session but the control request fails or times
  out before the session is closed
- **THEN** the session remains in the sidebar list, the active session and
  console tab content are unchanged, and a notice names the failed close

#### Scenario: Failed selection keeps the active session

- **WHEN** the user clicks a different sidebar session item but the
  selection request fails or times out before it takes effect
- **THEN** the previously active session remains active and keeps receiving
  keystrokes, and a notice names the failed selection

#### Scenario: Failed create shows a notice without a new row

- **WHEN** the user activates a session entry from a row's menu but creating
  the session fails (for example the `pi` binary cannot be started)
- **THEN** no new session row appears and a notice names the failed creation
