# Spec Delta

## REMOVED Requirements

### Requirement: The answer is recorded as a successor missive

**Reason**: 场景标题里的 `default` 随体裁更名（`MissiveType::Default` →
`MissiveType::Common`）；OpenSpec 的 MODIFIED 不允许改场景标题（会判为场景
丢失），故整块按更名后重新签发，并按「记录后继」与「按体裁的内容形态」拆成
两条。

**Migration**: 见 ADDED → `A submitted answer records a successor missive`
与 `Answer content follows the question's type`。

## ADDED Requirements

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
