# Spec Delta

## RENAMED Requirements

- FROM: `### Requirement: Ticket section validates input before dispatch`
- TO: `### Requirement: Missive section validates input before dispatch`
- FROM: `### Requirement: Ticket section surfaces service rejections`
- TO: `### Requirement: Missive section surfaces service rejections`

## MODIFIED Requirements

### Requirement: Missive section validates input before dispatch

The debug builds' missive section SHALL offer structured invocation: the
user picks a missive operation, writes its parameters as raw JSON in a
textbox, and triggers validation-and-call. The input SHALL be validated
against the operation's schema first; on validation failure the section
SHALL display the field-level errors inline and dispatch nothing.

#### Scenario: Invalid input shows errors and sends nothing

- **WHEN** the user submits JSON missing a required field for the chosen
  operation
- **THEN** field-level errors appear in the section and no request reaches
  the missive service

#### Scenario: Valid input passes validation

- **WHEN** the user submits JSON that satisfies the chosen operation's
  schema
- **THEN** validation succeeds and the request is dispatched to the
  corresponding missive verb

### Requirement: Missive section surfaces service rejections

After a successful validation the section SHALL dispatch the typed request
to the corresponding missive verb through the same interface other callers
use. A service rejection (for example a violated invariant) SHALL be
surfaced as a visible error in the section.

#### Scenario: Invariant violation is shown as an error

- **WHEN** the user submits a structurally valid create naming a
  predecessor in `new`
- **THEN** the service rejects it with an explicit error shown in the
  section, and no missive is created

#### Scenario: Success leaves no error

- **WHEN** a dispatched operation is accepted by the service
- **THEN** no error is shown in the section

### Requirement: Section refreshes when async replies arrive

The missive section SHALL reflect a dispatched operation's reply without
the user switching focus or otherwise forcing a redraw, and SHALL likewise
reflect changes the service publishes while the section is open.

#### Scenario: Reply appears without an extra interaction

- **WHEN** the user triggers a call and the service's reply arrives after
  the click
- **THEN** the outcome (accepted or rejected) becomes visible in the section
  on its own, with no focus change or extra click

#### Scenario: Published view stays current while open

- **WHEN** the missive service publishes a new view while the section is open
- **THEN** the section's published-view rows update without a redraw trigger

## REMOVED Requirements

### Requirement: Ticket section manages tickets through validated verbs

**Reason**: 需求头与场景标题同时更名（`Ticket section manages tickets…` →
`Missive section manages missives…`，`Created ticket appears…` →
`Created missive appears…`）；OpenSpec 的 MODIFIED 不允许改场景标题（会判为
场景丢失），故整块按更名后重新签发，行为不变。

**Migration**: 见 ADDED → `Missive section manages missives through validated
verbs`。

## ADDED Requirements

### Requirement: Missive section manages missives through validated verbs

The missive section SHALL let the user create, modify, and delete missives,
and finalize a chain, exclusively through schema-validated dispatch of the
corresponding verbs; the section SHALL NOT mutate missive state through any
other path. After a successful dispatch the affected missives SHALL be
reflected in the service's published view without restarting the
application.

#### Scenario: Created missive appears in the published view

- **WHEN** the user creates a missive through the section
- **THEN** the new missive appears in the published view (and in the
  missive-view panel) without a restart

#### Scenario: Delete cascades through the section

- **WHEN** the user deletes a `Done` tail missive through the section
- **THEN** the missive and all its predecessors are removed from the
  published view
