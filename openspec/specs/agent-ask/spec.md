# agent-ask Specification

## Purpose

Lets an agent session ask the operator for a decision as a durable, visible
missive: the model-visible `ask_user` contract, one missive per asking
event, the idle-until-answered turn end, and the answer/delivery outcomes
that close the loop.

## Requirements

### Requirement: ask_user is available in every agent session

When the chosen agent template enables `ask_user`, the session SHALL expose
an `ask_user` tool taking a title, optional shared context, and a questions
array of items with optional index label, one-line title, detailed body, and
optional string suggestions; its description SHALL state when to ask
(operator decision needed) and how to batch: coupled questions in one call,
independent questions in separate calls. A template that disables it SHALL
expose no `ask_user`.

#### Scenario: The model sees the tool

- **WHEN** an agent session starts from a template that enables `ask_user`
- **THEN** the model's tool declarations include `ask_user` with title,
  context, and questions parameters and a description of when to ask

#### Scenario: Disabled template omits the tool

- **WHEN** an agent session starts from a template that disables `ask_user`
- **THEN** the model's tool declarations contain no `ask_user` entry

#### Scenario: Batch guidance is part of the surface

- **WHEN** the model reads the tool's prompt guidance
- **THEN** it states that coupled questions are batched into one call as
  one questions array and independent questions are asked in separate calls

### Requirement: Injected tool names never collide with reserved names

An injected tool name that equals a pi built-in tool name SHALL be rejected
before the session starts, SHALL NOT reach the model, and SHALL be logged with
the rejection reason; the session SHALL start without that tool. The `mcp__`
prefix SHALL be reserved to the MCP subsystem: an `mcp__<server>__<tool>` name
contributed by the MCP subsystem SHALL be accepted, while any other injected
tool carrying that prefix SHALL be rejected on the same terms.

#### Scenario: A reserved name never reaches the model

- **WHEN** a non-MCP injected tool name collides with a built-in name or
  carries the `mcp__` prefix
- **THEN** the host rejects that entry with a named reason, the session
  starts without it, and the rejection is logged

#### Scenario: MCP subsystem names are accepted

- **WHEN** the MCP subsystem contributes a tool named
  `mcp__blender__get_scene_info`
- **THEN** the name is accepted into the injected manifest and reaches the
  model

### Requirement: One asking event records one missive

A successful `ask_user` call SHALL create exactly one missive: sender is
the calling session (agent), recipient is the operator (user), status is
`new`, it has no predecessor (each asking event starts a new chain), its
type is `ask_questions`, and its content is the structured questions
payload (optional shared context plus the question items) stored as
authored. The creation SHALL reach the published panel like any other
missive creation.

#### Scenario: A single question becomes one missive

- **WHEN** the model calls ask_user with one question
- **THEN** exactly one missive exists carrying that title and the
  one-question payload, with agent sender, user recipient, status `new`,
  no predecessor, and type `ask_questions`

#### Scenario: Several coupled questions stay in one missive

- **WHEN** the model calls ask_user with three coupled questions in one
  questions array
- **THEN** exactly one missive is stored carrying all three question items
  and no additional missives exist

#### Scenario: The panel shows the new question

- **WHEN** the creation succeeds while the missive panel is open
- **THEN** the new row appears in the active side of the panel without any
  refresh action

#### Scenario: A failed creation stores nothing and says why

- **WHEN** the call fails because no workspace is bound, the service is
  unavailable, or the operation times out
- **THEN** no missive is stored and the model receives an error result
  naming the reason

### Requirement: Asking ends the turn and the session waits

On a successful call the tool result SHALL name the new missive id and
state that the session now waits for the operator's answer, and the session
SHALL become idle without generating a further model turn. On a failed call
the result SHALL be an error and the session SHALL NOT end its turn on
that account.

#### Scenario: Success idles the session

- **WHEN** ask_user succeeds
- **THEN** the tool result names the missive id, the session becomes idle,
  and no further model generation starts until an answer arrives

#### Scenario: Failure leaves the turn to the model

- **WHEN** ask_user fails
- **THEN** the model receives an error result and may continue its turn
  normally instead of going idle

### Requirement: A submitted answer records a successor missive

Submitting an answer SHALL deliver first and record second: after the reply
reaches the asking session, the question moves `new → PhaseDone` and an
answer missive (sender operator, recipient the asking session, predecessor
the question) is created and immediately completed. Its type SHALL mirror
the question's type and its content SHALL follow that type's answer form.
At most one answer SHALL be recorded per question.

#### Scenario: A successful answer completes the pair

- **WHEN** the operator submits an answer for an `ask_questions` question
  whose asking session is live
- **THEN** the reply reaches the session first, the question is `PhaseDone`,
  and a completed `ack_questions` answer missive with the question as
  predecessor exists in the same chain

#### Scenario: A racing second submission records one answer

- **WHEN** two submissions for the same question race
- **THEN** only one answer missive exists, the second submission fails
  with an explicit state-machine error, and a duplicated delivery is
  tolerated (the model may see the reply twice)

#### Scenario: A failed delivery records nothing

- **WHEN** injecting the reply into a live session fails
- **THEN** no record changes occur, the question stays `new`, and the
  answering surface remains available for retry

### Requirement: The reply is injected as correlated feedback

Delivery SHALL inject the operator's reply into the asking session as a
prompt whose message carries the `[反馈 <missive-id>]` prefix followed by
the flat question/answer reconciliation text, so the model can correlate
which questions are being answered; the prompt SHALL queue while the
session is busy and start a new turn when it is idle.

#### Scenario: An idle session resumes with the answer

- **WHEN** the asking session is idle and the reply is delivered
- **THEN** it receives a prompt starting with `[反馈 <missive-id>]` and the
  reconciliation text, and the session resumes

#### Scenario: A busy session queues the answer

- **WHEN** the asking session is still running when the reply is delivered
- **THEN** the reply is queued and reaches the model after the current run

### Requirement: Dead-session answers are recorded with an undelivered notice

When the sender of the question is not a live session (closed, exited, or
unknown), delivery SHALL be skipped without attempting injection, the
answer SHALL still be recorded by the normal record sequence, and a notice
SHALL surface stating that the answer was recorded but not delivered,
naming the session.

#### Scenario: An exited session still gets the record

- **WHEN** the question's asking session has exited while the question is
  still `new` and the operator answers
- **THEN** no delivery is attempted, the question and answer missive are
  recorded normally, and a notice names the session as not delivered

#### Scenario: An unknown sender is treated the same

- **WHEN** the question's sender no longer exists in the session registry
- **THEN** the answer is recorded, delivery is skipped, and the notice
  states the answer was not delivered

### Requirement: Answer content follows the question's type

An `ask_questions` answer's content SHALL be a flat text reconciliation
carrying, for every question item, the item's index and title followed by
the submitted answer text, with the shared context excluded. A `common`
answer's content SHALL be the submitted text verbatim.

#### Scenario: An ack_questions answer lists every question with its answer

- **WHEN** the operator answers an `ask_questions` question with multiple
  items
- **THEN** the recorded `ack_questions` answer lists every item's index and
  title followed by its answer text and carries no shared context

#### Scenario: A common question's answer is recorded verbatim

- **WHEN** the operator submits a free-text answer for an unanswered
  `common` question
- **THEN** a completed `common` answer missive is recorded in the same
  chain with the submitted text stored verbatim as its content
