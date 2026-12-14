# Spec Delta

## MODIFIED Requirements

### Requirement: Missive record shape

The service SHALL store each missive as a record carrying a monotonic
identifier, a title, a content body, a sender, a recipient, a status, a
type, the solution and project it belongs to, optional source and target
session identifiers, an optional predecessor identifier, and
creation/update timestamps. Sender and recipient SHALL each carry a type
(`agent` or `user`) and an identifier string the service treats as opaque.
The solution and project SHALL be recorded but SHALL NOT influence which
missives any view shows. The type SHALL be one of `ask_questions`,
`ack_questions`, or `default`; a record without a type (older data) SHALL
be treated as `default`. The session identifiers SHALL be recorded but
SHALL NOT influence validation or routing. The content body SHALL be raw
text for `default` records and a structured JSON payload for typed
records.

#### Scenario: Created missive round-trips all fields

- **WHEN** a missive is created with title, content, sender, recipient,
  solution, project, and no predecessor, and is then read back
- **THEN** every provided field is present unchanged, a monotonic id and
  timestamps are assigned, and status is `new`

#### Scenario: Sender and recipient ids are opaque

- **WHEN** two missives are created with sender ids of unrelated string
  formats
- **THEN** both are stored verbatim without parsing or validation of the id
  content

#### Scenario: Type and session identifiers round-trip

- **WHEN** a missive is created with type `ask_questions` and both session
  identifiers set, and is then read back
- **THEN** the type and both session identifiers are present unchanged

#### Scenario: Older records without a type are treated as default

- **WHEN** a record stored before the type field existed is read
- **THEN** it is reported with type `default` and its content is raw text

#### Scenario: Session identifiers do not influence views

- **WHEN** missives carry different source session identifiers
- **THEN** every view still shows exactly the missives its workspace and
  status rules define, unchanged by the session identifiers

## ADDED Requirements

### Requirement: Content validates against its type

The service SHALL validate a typed record's content against its type's
schema whenever content is written (creation or content update) and SHALL
reject content that does not match with an explicit error, storing
nothing. `default` records carry raw text and SHALL NOT be schema-checked.

#### Scenario: A well-formed questions payload is accepted

- **WHEN** a missive is created with type `ask_questions` and content
  carrying a questions payload whose items each have a title and a body
- **THEN** the missive is stored with the payload intact

#### Scenario: Typed content failing its schema is rejected

- **WHEN** a missive is created with type `ask_questions` and content that
  is not a valid questions payload
- **THEN** creation fails with an explicit error naming the offending part
  and no missive is stored

#### Scenario: A typed content update is rejected on the same rule

- **WHEN** a content update would replace an `ack_questions` record's
  content with text that fails its type's schema
- **THEN** the update fails with an explicit error and the record is
  unchanged

#### Scenario: Default content is stored verbatim

- **WHEN** a missive is created with type `default` and arbitrary text
- **THEN** the text is stored verbatim with no schema check
