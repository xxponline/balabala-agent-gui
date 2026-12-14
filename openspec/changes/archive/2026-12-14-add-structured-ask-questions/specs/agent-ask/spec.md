# Spec Delta

## MODIFIED Requirements

### Requirement: ask_user is available in every agent session

Every agent session SHALL expose an `ask_user` tool to the model with a
title, an optional shared context, and a questions array whose items carry
an optional index label, a one-line title, a detailed body, and optional
string suggestions, and its model-visible description SHALL state when to
ask (a decision from the operator is needed) and how to batch: coupled
questions in one call as one questions array, independent questions in
separate calls.

#### Scenario: The model sees the tool

- **WHEN** an agent session starts with the tool injected
- **THEN** the model's tool declarations include `ask_user` with title,
  context, and questions parameters and a description of when to ask

#### Scenario: Batch guidance is part of the surface

- **WHEN** the model reads the tool's prompt guidance
- **THEN** it states that coupled questions are batched into one call as
  one questions array and independent questions are asked in separate calls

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

### Requirement: The answer is recorded as a successor missive

Submitting an answer SHALL deliver first and record second: after the
reply is injected into the asking session, the question moves
`new → PhaseDone` and an answer missive (sender operator, recipient the
asking session, predecessor the question) is created and immediately
completed, its type mirroring the question's type: an `ask_questions`
question records an `ack_questions` answer whose content is a flat text
reconciliation carrying, for every question item, the item's index and
title followed by the submitted answer text (the shared context SHALL NOT
appear in it), and a `default` question records a `default` answer whose
content is the submitted text verbatim. At most one answer SHALL be
recorded per question.

#### Scenario: A successful answer completes the pair

- **WHEN** the operator submits an answer for an `ask_questions` question
  whose asking session is live
- **THEN** the reply reaches the session first, the question is `PhaseDone`,
  and a completed `ack_questions` answer missive with the question as
  predecessor exists in the same chain, its content listing every question
  with the submitted answer text

#### Scenario: A default question's answer is recorded verbatim

- **WHEN** the operator submits a free-text answer for an unanswered
  `default` question
- **THEN** a completed `default` answer missive is recorded in the same
  chain with the submitted text stored verbatim as its content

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
