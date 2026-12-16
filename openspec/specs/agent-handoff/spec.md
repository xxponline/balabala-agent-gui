# agent-handoff Specification

## Purpose
Lets an agent hand implementation work to another agent through a durable
missive the operator forwards: the handoff tool, the missive it records,
and the forward delivery loop that injects the work into the target.

## Requirements

### Requirement: A handoff_to_implement tool is available in every agent session

Every agent session SHALL expose a `handoff_to_implement` tool carrying a
title and a content string (a flat markdown task description). Its
model-visible description SHALL be minimal: the tool is invoked explicitly
by user-authored skills that pair with project workflows, not through
model-directed guidance.

#### Scenario: The session declares the tool

- **WHEN** an agent session starts with the tool injected
- **THEN** the model's tool declarations include `handoff_to_implement`
  with title and content parameters and a minimal description

### Requirement: A handoff call records one missive

A successful call SHALL create exactly one missive: type
`handoff_to_implement`, sender the calling session, recipient the operator,
status `new`, no predecessor, the content stored verbatim as raw text, and
the calling session's project recorded.

#### Scenario: A handoff call records one missive

- **WHEN** a session rooted at a project calls the tool with a title and a
  markdown body
- **THEN** exactly one missive exists carrying that title and body
  verbatim, with the session as sender, the operator as recipient, status
  `new`, no predecessor, type `handoff_to_implement`, and the project
  recorded

#### Scenario: The recorded handoff reaches the panel

- **WHEN** the creation succeeds while the missive panel is open
- **THEN** the new row appears on the active side of the panel without any
  refresh action

#### Scenario: A failed call stores nothing and says why

- **WHEN** the call fails because no workspace is bound, the service is
  unavailable, or the operation times out
- **THEN** no missive is stored and the model receives an error result
  naming the reason

### Requirement: A successful handoff call ends the turn

On a successful call the tool result SHALL name the new missive id and
state that the work has been handed off, and the session SHALL become idle
without generating a further model turn. On a failed call the result SHALL
be an error and the session SHALL NOT end its turn on that account.

#### Scenario: Success idles the session

- **WHEN** the handoff call succeeds
- **THEN** the tool result names the missive id, the session becomes idle,
  and no further model generation starts

#### Scenario: Failure leaves the turn to the model

- **WHEN** the handoff call fails
- **THEN** the model receives an error result and may continue its turn
  normally

### Requirement: Forward delivery requires an idle target

Before injecting, the forward flow SHALL confirm the chosen session is
idle — running and not busy — on fresh evidence, and SHALL NOT queue the
handoff onto a session that is not idle. When the target is not idle, or
idleness cannot be established, the delivery SHALL fail before any record
change.

#### Scenario: A busy target rejects the delivery

- **WHEN** the chosen session became busy after it was listed as available
- **THEN** delivery fails, nothing is recorded, and the handoff missive
  stays `new`

#### Scenario: An unestablishable idleness rejects the delivery

- **WHEN** the idleness probe times out or reports that idleness cannot be
  answered
- **THEN** delivery fails before any record change and the handoff missive
  stays `new`

### Requirement: Forwarding delivers first and records second

After a successful injection of `[交付 <missive-id>]` followed by the
handoff content verbatim into the target session, the forward flow SHALL
record: the handoff missive's recipient SHALL be rewritten to the chosen
session and its status SHALL move `new → PhaseDone`. No successor missive
SHALL be created and the chain SHALL NOT be finalized automatically.

#### Scenario: A successful forward closes the handoff

- **WHEN** the content is injected into the chosen idle session
- **THEN** the handoff missive names that session as recipient, its status
  is `PhaseDone`, and no new missive exists in the chain

#### Scenario: The delivered prompt carries the correlated handoff

- **WHEN** the target session receives the delivered prompt
- **THEN** its message starts with `[交付 <missive-id>]` followed by the
  handoff content verbatim, with no additional preamble

#### Scenario: The chain is left for manual finalization

- **WHEN** a forward succeeds and the operator takes no further action
- **THEN** the handoff missive remains `PhaseDone` and is deleted only
  through manual finalization and deletion like any other chain

### Requirement: A failed forward records nothing

When injection fails or the delivery channel is missing, the forward flow
SHALL record nothing: the handoff missive stays `new` with its recipient
unchanged and remains available for retry.

#### Scenario: A failed injection keeps the handoff retryable

- **WHEN** injecting into the target session fails
- **THEN** no record changes occur, the handoff missive stays `new`, and
  forwarding can be retried

### Requirement: A dead target still records with an undelivered notice

When the chosen session is no longer live (exited or unknown) at delivery
time, delivery SHALL be skipped, the record SHALL still be made (recipient
rewritten to the chosen session, status `new → PhaseDone`), and a notice
SHALL surface stating that the handoff was recorded but not delivered,
naming the session.

#### Scenario: An exited target gets the record but not the content

- **WHEN** the chosen session exited between selection and delivery
- **THEN** the handoff missive is rewritten and completed normally, no
  injection is attempted, and a notice names the session as not delivered

### Requirement: Racing forwards record exactly one handoff

When two forwards of the same handoff race, only one record SHALL be made —
the second record attempt fails with an explicit state-machine error —
while a duplicated injection is tolerated.

#### Scenario: A racing second forward records nothing

- **WHEN** two forwards of the same handoff missive race
- **THEN** only one recipient rewrite and status transition exist, and the
  second record attempt fails with an explicit state-machine error
