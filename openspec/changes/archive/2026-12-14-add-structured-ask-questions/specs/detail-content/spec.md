# Spec Delta

## MODIFIED Requirements

### Requirement: All viewers are read-only

The text viewer, the markdown viewer, and the missive chain viewer SHALL
display content read-only: typed characters SHALL NOT modify the displayed
content, and there SHALL be no save affordance for editing it. The chain
viewer's answer inputs (the bottom answer box and the question form's
answer fields) are action surfaces, not editors: typing in them SHALL NOT
modify the displayed chain or any displayed record, and submitting SHALL
record a new answer rather than edit any displayed record.

#### Scenario: Typing does not modify

- **WHEN** the user types printable characters while a viewer tab is active
- **THEN** the displayed content is unchanged

#### Scenario: Typing in the chain viewer does not modify

- **WHEN** the user types printable characters while a chain tab is active
- **THEN** the held chain and its displayed content are unchanged

### Requirement: The chain viewer offers an answer box for an unanswered question

While the opened chain holds a missive in `new`, the chain viewer SHALL
render an answering surface for it branching by the missive's type: for
`ask_questions` the structured question form, for `default` a bottom answer
box with a submit control. When the chain holds no missive in `new`, no
answering surface SHALL be shown. Submitting SHALL dispatch the answer with
the unanswered missive's id for recording and delivery and SHALL leave the
held chain unchanged; the viewer SHALL NOT record or deliver by itself.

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

#### Scenario: An answered chain has no answer box

- **WHEN** the chain holds no missive in `new`
- **THEN** no answering surface is rendered in the chain tab

### Requirement: A successful answer refreshes the chain

After a submission is reported successful, the domain SHALL fetch the chain
fresh so the recorded answer member appears with its recorded fields, and
the answering surface SHALL be gone because the question is no longer `new`.
After a failed submission the tab SHALL show an error naming the reason and
keep the answering surface with its entered text so the answer can be
retried.

#### Scenario: The recorded answer appears

- **WHEN** an answer submission succeeds
- **THEN** the chain tab shows the freshly fetched chain including the
  answer member with its recorded fields, and no answering surface remains

#### Scenario: A failed submission keeps the answer for retry

- **WHEN** an answer submission fails
- **THEN** the tab shows an error naming the reason, the answering surface
  keeps its entered text, and the question is still displayed as unanswered

## ADDED Requirements

### Requirement: Chain members render by a per-type branch

The chain viewer SHALL render each chain member through a rendering branch
selected by the member's type: `ask_questions`, `ack_questions`, and
`default` each have their own branch, and any member whose type has no
dedicated branch SHALL render through the `default` branch, which shows the
raw text body as markdown. Members with unparsable typed content SHALL also
render through the `default` branch instead of failing.

#### Scenario: An ask_questions member renders its question form

- **WHEN** a chain member has type `ask_questions`
- **THEN** that member renders through the question form branch

#### Scenario: An ack_questions member renders its reconciliation text

- **WHEN** a chain member has type `ack_questions`
- **THEN** its flat question/answer text is rendered as markdown

#### Scenario: A default member renders as markdown

- **WHEN** a chain member has type `default` or carries older untyped data
- **THEN** its raw text body is rendered as markdown

#### Scenario: Unparsable typed content falls back to the default branch

- **WHEN** a typed member's content fails its type's schema at render time
- **THEN** the member renders through the `default` branch showing the raw
  content text, and no error state is shown

### Requirement: Chain members are visually separated

The chain viewer SHALL place a visible divider between consecutive rendered
chain members so each member's block is distinguishable from the next.

#### Scenario: Consecutive members are separated

- **WHEN** a chain of three members is rendered
- **THEN** a divider is visible between the first and second members and
  between the second and third members

### Requirement: The question form renders one answer group per question

For an `ask_questions` member, its branch SHALL render the shared context
once (when present) before the items, then per question item: the index and
title on one line, the item body in multi-line rendered form, one
single-choice preset per suggestion, and a multi-line answer field. The
answer field is the single source of truth: activating a preset SHALL
replace the field's text with that suggestion's text, and editing the field
afterwards SHALL stand as the answer regardless of presets.

#### Scenario: The shared context renders once above the items

- **WHEN** the payload carries a shared context and multiple question items
- **THEN** the context is rendered once before the first item and is not
  repeated inside any item

#### Scenario: Activating a preset fills the answer field

- **WHEN** the user activates a suggestion preset
- **THEN** that question's answer field text becomes the suggestion's text

#### Scenario: Edited field text stands as the answer

- **WHEN** the user edits an answer field after activating a preset
- **THEN** the edited text is the submitted answer for that question

### Requirement: The question form submits a complete answer set

Activating submit on the question form SHALL first verify every question
item's answer field is non-empty; if any is empty, nothing SHALL be
dispatched and the form SHALL name the questions lacking an answer. When
all are non-empty, the form SHALL dispatch one answer text that is a flat
reconciliation of the items in order: each item's index and title followed
by its answer field's text; the shared context SHALL NOT be included.

#### Scenario: A complete form dispatches the reconciliation

- **WHEN** every answer field is non-empty and the user activates submit
- **THEN** one answer is dispatched whose text lists each question's index
  and title with its answer text, and no shared context

#### Scenario: An empty field blocks submission and is named

- **WHEN** one answer field is empty and the user activates submit
- **THEN** no answer is dispatched and the form names that question as
  lacking an answer

#### Scenario: Preset-filled fields count as answered

- **WHEN** every answer field was filled by activating a preset and the
  user activates submit
- **THEN** the submission proceeds as a complete form
