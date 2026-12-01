# Spec Delta

## ADDED Requirements

### Requirement: Ticket section validates input before dispatch

The debug builds' ticket section SHALL offer structured invocation: the
user picks a ticket operation, writes its parameters as raw JSON in a
textbox, and triggers validation-and-call. The input SHALL be validated
against the operation's schema first; on validation failure the section
SHALL display the field-level errors inline and dispatch nothing.

#### Scenario: Invalid input shows errors and sends nothing

- **WHEN** the user submits JSON missing a required field for the chosen
  operation
- **THEN** field-level errors appear in the section and no request reaches
  the ticket service

#### Scenario: Valid input passes validation

- **WHEN** the user submits JSON that satisfies the chosen operation's
  schema
- **THEN** validation succeeds and the request is dispatched to the
  corresponding ticket verb

### Requirement: Ticket section surfaces service rejections

After a successful validation the section SHALL dispatch the typed request
to the corresponding ticket verb through the same interface other callers
use. A service rejection (for example a violated invariant) SHALL be
surfaced as a visible error in the section.

#### Scenario: Invariant violation is shown as an error

- **WHEN** the user submits a structurally valid create naming a
  predecessor in `new`
- **THEN** the service rejects it with an explicit error shown in the
  section, and no ticket is created

#### Scenario: Success leaves no error

- **WHEN** a dispatched operation is accepted by the service
- **THEN** no error is shown in the section

### Requirement: Section refreshes when async replies arrive

The ticket section SHALL reflect a dispatched operation's reply without the
user switching focus or otherwise forcing a redraw, and SHALL likewise
reflect changes the service publishes while the section is open.

#### Scenario: Reply appears without an extra interaction

- **WHEN** the user triggers a call and the service's reply arrives after
  the click
- **THEN** the outcome (accepted or rejected) becomes visible in the section
  on its own, with no focus change or extra click

#### Scenario: Published view stays current while open

- **WHEN** the ticket service publishes a new view while the section is open
- **THEN** the section's published-view rows update without a redraw trigger

### Requirement: Ticket section manages tickets through validated verbs

The ticket section SHALL let the user create, modify, and delete tickets,
and finalize a chain, exclusively through schema-validated dispatch of the
corresponding verbs; the section SHALL NOT mutate ticket state through any
other path. After a successful dispatch the affected tickets SHALL be
reflected in the service's published view without restarting the
application.

#### Scenario: Created ticket appears in the published view

- **WHEN** the user creates a ticket through the section
- **THEN** the new ticket appears in the published view (and in the
  ticket-view panel) without a restart

#### Scenario: Delete cascades through the section

- **WHEN** the user deletes a `Done` tail ticket through the section
- **THEN** the ticket and all its predecessors are removed from the
  published view
