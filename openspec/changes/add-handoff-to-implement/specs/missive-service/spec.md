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
`ack_questions`, `handoff_to_implement`, or `default`; a record without a
type (older data) SHALL be treated as `default`. The session identifiers
SHALL be recorded but SHALL NOT influence validation or routing. The
content body SHALL be raw text for `default` and `handoff_to_implement`
records and a structured JSON payload for typed records.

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

#### Scenario: A handoff record round-trips its type and raw content

- **WHEN** a missive is created with type `handoff_to_implement` and a flat
  markdown body, and is then read back
- **THEN** the type is `handoff_to_implement` and the content is the raw
  body unchanged

### Requirement: Content validates against its type

The service SHALL validate a typed record's content against its type's
schema whenever content is written (creation or content update) and SHALL
reject content that does not match with an explicit error, storing
nothing. `default` and `handoff_to_implement` records carry raw text and
SHALL NOT be schema-checked.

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

#### Scenario: Handoff content is stored verbatim

- **WHEN** a missive is created with type `handoff_to_implement` and
  arbitrary markdown text
- **THEN** the text is stored verbatim with no schema check

### Requirement: Published missive rows declare an open action

The service SHALL attach to every missive row it publishes an action
descriptor offering `打开`, marked as executed by the view, with the
display label owned by the service. A row whose type is
`handoff_to_implement` and whose status is `new` SHALL carry one additional
action descriptor offering `转发`, likewise view-executed and label-owned;
no other row carries it. The descriptors SHALL ride the published snapshot
the view already reads, so building a row's menu requires no round trip to
the service. Activating a descriptor SHALL send the service no invoke
message.

#### Scenario: Every published row carries the descriptor

- **WHEN** the service publishes a snapshot containing active and finished
  missives
- **THEN** each row in both sides carries an action descriptor labelled
  `打开` and declared as view-executed

#### Scenario: Only new handoff rows carry the forward descriptor

- **WHEN** the service publishes a snapshot containing a
  `handoff_to_implement` row in `new` and rows of other types or statuses
- **THEN** only the `handoff_to_implement` row in `new` carries the `转发`
  descriptor, and the other rows carry only `打开`

#### Scenario: Menu builds from the snapshot without a round trip

- **WHEN** the view reads the published snapshot to build a row's context
  menu
- **THEN** the descriptors are already present in that snapshot and no
  message is sent to the service to obtain them

#### Scenario: Activating the action sends no invoke

- **WHEN** the view carries out a descriptor's action
- **THEN** no invoke message reaches the missive service
