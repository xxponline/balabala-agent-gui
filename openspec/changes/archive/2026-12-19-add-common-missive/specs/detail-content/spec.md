# Spec Delta

## MODIFIED Requirements

### Requirement: The chain viewer offers an answer box for an unanswered question

While the opened chain holds a missive in `new`, the chain viewer SHALL
render an answering surface for it branching by the missive's type: for
`ask_questions` the structured question form, for `common` a bottom answer
box with a submit control, and for `handoff_to_implement` no answering
surface — its action surface is the missive panel's forward entry. When the
chain holds no missive in `new`, no answering surface SHALL be shown.
Submitting SHALL dispatch the answer with the unanswered missive's id for
recording and delivery and SHALL leave the held chain unchanged; the
viewer SHALL NOT record or deliver by itself.

#### Scenario: An unanswered question gets an answer box

- **WHEN** a chain tab is open for a chain whose unanswered `common`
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

## REMOVED Requirements

### Requirement: Chain members render by a per-type branch

**Reason**: 渲染分支名随体裁更名（`default` → `common`），场景标题
`A default member renders as markdown` / `Unparsable typed content falls back
to the default branch` 随之更名；OpenSpec 的 MODIFIED 不允许改场景标题，故按
更名后重新签发，行为语义不变。

**Migration**: 见 ADDED → `Chain members render through type-specific
branches`。

## ADDED Requirements

### Requirement: Chain members render through type-specific branches

The chain viewer SHALL render each chain member through a rendering branch
selected by the member's type: `ask_questions`, `ack_questions`, and
`common` each have their own branch, and any member whose type has no
dedicated branch SHALL render through the `common` branch, which shows the
raw text body as markdown. Members with unparsable typed content SHALL also
render through the `common` branch instead of failing.

#### Scenario: An ask_questions member renders its question form

- **WHEN** a chain member has type `ask_questions`
- **THEN** that member renders through the question form branch

#### Scenario: An ack_questions member renders its reconciliation text

- **WHEN** a chain member has type `ack_questions`
- **THEN** its flat question/answer text is rendered as markdown

#### Scenario: A common member renders as markdown

- **WHEN** a chain member has type `common` or carries older untyped data
- **THEN** its raw text body is rendered as markdown

#### Scenario: Unparsable typed content falls back to the common branch

- **WHEN** a typed member's content fails its type's schema at render time
- **THEN** the member renders through the `common` branch showing the raw
  content text, and no error state is shown
