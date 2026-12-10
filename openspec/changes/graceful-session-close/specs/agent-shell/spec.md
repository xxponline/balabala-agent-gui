# Spec Delta

## MODIFIED Requirements

### Requirement: Manual session close

The user SHALL be able to close a session by clicking its close button in
the solution-overview. Closing SHALL request a graceful shutdown —
interrupting a run in flight and discarding queued messages — bounded by a
timeout after which the session is terminated immediately. The item SHALL be
removed from the solution-overview when the close takes effect, and if the
closed session was active the main pane SHALL switch to the next remaining
session or display an empty placeholder if none remain.

#### Scenario: Closing a non-active session

- **WHEN** the user clicks the close button on an inactive sidebar item
- **THEN** that item disappears from the sidebar and the active session is
  unchanged

#### Scenario: Closing the active session

- **WHEN** the user closes the currently active session
- **THEN** the next sidebar item becomes active and the main pane renders
  it; if no items remain, the main pane shows an empty placeholder

#### Scenario: Graceful shutdown times out and falls back to termination

- **WHEN** the user closes a session that does not exit on its own before the
  timeout
- **THEN** the session is terminated immediately, its item is removed from the
  sidebar, and no failure notice is shown because the close took effect

## ADDED Requirements

### Requirement: Interrupt confirmation before closing a busy session

When the user closes a session whose agent is not idle, the system SHALL
confirm the interruption before acting: it SHALL ask whether to interrupt the
run, close the session only on confirmation, and leave the session and the
active selection untouched on cancellation.

#### Scenario: Confirming interrupts and closes

- **WHEN** the user closes a session whose agent is running and confirms the
  interruption prompt
- **THEN** the run is interrupted, the session shuts down, and its item
  disappears from the solution-overview

#### Scenario: Cancelling keeps the session

- **WHEN** the user closes a session whose agent is running and declines the
  interruption prompt
- **THEN** the session keeps running, its item stays in the solution-overview,
  and the active session is unchanged

#### Scenario: Idle session closes without a prompt

- **WHEN** the user closes a session whose agent is idle
- **THEN** no interruption prompt is shown and the session shuts down
  gracefully
