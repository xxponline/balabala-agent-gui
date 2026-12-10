# Spec Delta

## MODIFIED Requirements

### Requirement: Observed subprocess exit

When a session's `pi` process ends its agent connection — on its own (e.g.
the user runs `/exit` inside `pi`) or because the system acted on a host
quit intent (`/quit`, a double ctrl+c within 500ms, or ctrl+d on empty
input) — the system SHALL mark the session as `exited`, keep the session's
conversation content visible in the main pane, show a disconnect notice on
that console surface, and keep the item in the solution-overview until the
user explicitly closes it. Acting on a quit intent SHALL end only that
session's process: the application SHALL NOT exit, and a quit intent
arriving while the agent is not idle SHALL pass through the same
interruption confirmation as closing a busy session.

#### Scenario: Subprocess exits on its own

- **WHEN** the active session's `pi` process closes its agent connection
- **THEN** the badge becomes `exited`, the conversation content remains
  visible with a disconnect notice, and the sidebar item is still present

#### Scenario: Quit intent ends the session, not the application

- **WHEN** the user triggers a quit intent in a session console (`/quit`,
  double ctrl+c, or empty-input ctrl+d) and the system shuts that session's
  `pi` process down
- **THEN** the process ends, the badge becomes `exited`, the sidebar item
  and conversation remain with a disconnect notice, and the application
  itself does not exit

#### Scenario: Quit intent on a busy session confirms first

- **WHEN** a quit intent arrives while the session's agent is executing
- **THEN** the interruption confirmation is shown before anything ends: on
  confirmation the run is interrupted and the session ends as `exited`; on
  cancellation the session keeps running and nothing about the sidebar or
  the application changes

#### Scenario: Quit intent on an idle session needs no prompt

- **WHEN** a quit intent arrives while the session's agent is waiting for
  user input
- **THEN** no confirmation is shown and the session's `pi` process shuts
  down gracefully

#### Scenario: User closes an exited session

- **WHEN** the user clicks the close button on an `exited` item
- **THEN** the item is removed from the sidebar (no `pi` process left to
  terminate)
