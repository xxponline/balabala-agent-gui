# Spec Delta

## MODIFIED Requirements

### Requirement: All viewers are read-only

The text viewer, the markdown viewer, and the missive chain viewer SHALL
display content read-only: typed characters SHALL NOT modify the displayed
content, and there SHALL be no save affordance for editing it. The chain
viewer's answer input is an action surface, not an editor: typing in it
SHALL NOT modify the displayed chain, and submitting SHALL record a new
answer rather than edit any displayed record.

#### Scenario: Typing does not modify

- **WHEN** the user types printable characters while a viewer tab is active
- **THEN** the displayed content is unchanged

#### Scenario: Typing in the chain viewer does not modify

- **WHEN** the user types printable characters while a chain tab is active
- **THEN** the held chain and its displayed content are unchanged

## ADDED Requirements

### Requirement: The chain viewer offers an answer box for an unanswered question

While the opened chain holds a missive in `new`, the chain viewer SHALL
render a bottom answer box with a submit control; when the chain holds no
such missive, no answer box SHALL be shown. Submitting SHALL dispatch the
answer text with the unanswered missive's id for recording and delivery
and SHALL leave the held chain unchanged; the viewer SHALL NOT record or
deliver by itself.

#### Scenario: An unanswered question gets an answer box

- **WHEN** a chain tab is open for a chain whose question is in `new`
- **THEN** an answer box with a submit control is rendered below the chain

#### Scenario: An answered chain has no answer box

- **WHEN** the chain holds no missive in `new`
- **THEN** no answer box is rendered in the chain tab

### Requirement: Answer submission is single-flight

While an answer submission is in flight, the submit control SHALL stay
disabled and a further activation SHALL dispatch nothing; the control
SHALL return to its ready state when the outcome lands.

#### Scenario: Submission is single-flight

- **WHEN** a submission is in flight and the user activates submit again
- **THEN** no second dispatch occurs and the control stays disabled until
  the outcome lands

### Requirement: A successful answer refreshes the chain

After a submission is reported successful, the domain SHALL fetch the chain
fresh so the recorded answer member appears with its recorded fields, and
the answer box SHALL be gone because the question is no longer `new`. After
a failed submission the tab SHALL show an error naming the reason and keep
the answer box with its text so the answer can be retried.

#### Scenario: The recorded answer appears

- **WHEN** an answer submission succeeds
- **THEN** the chain tab shows the freshly fetched chain including the
  answer member with its recorded fields, and no answer box remains

#### Scenario: A failed submission keeps the answer for retry

- **WHEN** an answer submission fails
- **THEN** the tab shows an error naming the reason, the answer box keeps
  its text, and the question is still displayed as unanswered
