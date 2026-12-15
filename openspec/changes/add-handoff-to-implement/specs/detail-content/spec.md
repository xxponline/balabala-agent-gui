# Spec Delta

## MODIFIED Requirements

### Requirement: The chain viewer offers an answer box for an unanswered question

While the opened chain holds a missive in `new`, the chain viewer SHALL
render an answering surface for it branching by the missive's type: for
`ask_questions` the structured question form, for `default` a bottom answer
box with a submit control, and for `handoff_to_implement` no answering
surface — its action surface is the missive panel's forward entry. When the
chain holds no missive in `new`, no answering surface SHALL be shown.
Submitting SHALL dispatch the answer with the unanswered missive's id for
recording and delivery and SHALL leave the held chain unchanged; the
viewer SHALL NOT record or deliver by itself.

#### Scenario: An unanswered question gets an answer box

- **WHEN** a chain tab is open for a chain whose unanswered `default`
  question is in `new`
- **THEN** a bottom answer box with a submit control is rendered below the
  chain

#### Scenario: An unanswered ask_questions missive gets the question form

- **WHEN** a chain tab is open for a chain whose unanswered `ask_questions`
  missive is in `new`
- **THEN** the question form is rendered in that member's rendering branch
  and no bottom answer box is rendered

#### Scenario: An unanswered handoff gets no answer box

- **WHEN** a chain tab is open for a chain whose unanswered
  `handoff_to_implement` missive is in `new`
- **THEN** no answering surface is rendered in the chain tab

#### Scenario: An answered chain has no answer box

- **WHEN** the chain holds no missive in `new`
- **THEN** no answering surface is rendered in the chain tab
