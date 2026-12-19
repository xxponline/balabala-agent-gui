# Spec Delta

## REMOVED Requirements

### Requirement: Missive record shape

**Reason**: 体裁词表更名（`default` → `common`）且未知旧类型归为 `common`，
场景标题随之更名；OpenSpec 的 MODIFIED 不允许改场景标题（会判为场景丢失），
故按更名后重新签发，并拆为「记录字段」与「体裁词表」两条。

**Migration**: 见 ADDED → `Missive record carries its full field set` 与
`Missive type vocabulary and legacy fallback`。

### Requirement: Content validates against its type

**Reason**: 场景标题 `Default content is stored verbatim` 随体裁更名需改为
`Common content is stored verbatim`；MODIFIED 不允许改场景标题，故重新签发。

**Migration**: 见 ADDED → `Content is validated against its type`。

### Requirement: Published missive rows declare an open action

**Reason**: 行动作描述符扩为「`new` 的 `common` 行也有 `转发`，并新增
`完成`」，场景标题随之更名；MODIFIED 不允许改场景标题，故按更名后重新签发。

**Migration**: 见 ADDED → `Published missive rows carry action descriptors`。

## ADDED Requirements

### Requirement: Missive record carries its full field set

Each missive record SHALL carry a monotonic id, title, content, sender,
recipient, status, type, solution, project, optional source/target session
ids, optional predecessor id, and timestamps. Sender and recipient SHALL be
a type (`agent` or `user`) plus an opaque id string. Solution, project, and
session ids SHALL be recorded without influencing validation, routing, or
view selection.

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

#### Scenario: Session identifiers do not influence views

- **WHEN** missives carry different source session identifiers
- **THEN** every view still shows exactly the missives its workspace and
  status rules define, unchanged by the session identifiers

### Requirement: Missive type vocabulary and legacy fallback

The type SHALL be one of `ask_questions`, `ack_questions`,
`handoff_to_implement`, or `common`. A record without a type (older data) or
carrying any unrecognized legacy type string SHALL be read as `common`. The
content body SHALL be raw text for `common` and `handoff_to_implement`
records and a structured JSON payload for typed records.

#### Scenario: Type and session identifiers round-trip

- **WHEN** a missive is created with type `ask_questions` and both session
  identifiers set, and is then read back
- **THEN** the type and both session identifiers are present unchanged

#### Scenario: Older records without a type are treated as common

- **WHEN** a record stored before the type field existed is read
- **THEN** it is reported with type `common` and its content is raw text

#### Scenario: Unrecognized legacy type strings are treated as common

- **WHEN** a stored record carries a type string the service does not
  recognize, or the legacy string `default`
- **THEN** it is reported with type `common` and its content is raw text

#### Scenario: A handoff record round-trips its type and raw content

- **WHEN** a missive is created with type `handoff_to_implement` and a flat
  markdown body, and is then read back
- **THEN** the type is `handoff_to_implement` and the content is the raw
  body unchanged

### Requirement: Content is validated against its type

The service SHALL validate a typed record's content against its type's
schema whenever content is written (creation or content update) and SHALL
reject content that does not match with an explicit error, storing
nothing. `common` and `handoff_to_implement` records carry raw text and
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

#### Scenario: Common content is stored verbatim

- **WHEN** a missive is created with type `common` and arbitrary text
- **THEN** the text is stored verbatim with no schema check

#### Scenario: Handoff content is stored verbatim

- **WHEN** a missive is created with type `handoff_to_implement` and
  arbitrary markdown text
- **THEN** the text is stored verbatim with no schema check

### Requirement: Published missive rows carry action descriptors

The service SHALL attach to every published missive row an action
descriptor offering `打开`. A `new` row of type `handoff_to_implement` or
`common` SHALL also carry `转发`; a `new` `common` row SHALL also carry
`完成`. Every descriptor SHALL be view-executed with its label owned by the
service. Descriptors SHALL ride the published snapshot so building a menu
needs no round trip, and activating one SHALL send the service no invoke
message.

#### Scenario: Every published row carries the descriptor

- **WHEN** the service publishes a snapshot containing active and finished
  missives
- **THEN** each row in both sides carries an action descriptor labelled
  `打开` and declared as view-executed

#### Scenario: Forward and complete descriptors follow type and status

- **WHEN** the service publishes a snapshot containing new and finished
  rows of type `common`, `handoff_to_implement`, and other types
- **THEN** only rows in `new` status of type `handoff_to_implement` or
  `common` carry `转发`, and only `new` `common` rows carry `完成`, while
  every other row carries only `打开`

#### Scenario: Menu builds from the snapshot without a round trip

- **WHEN** the view reads the published snapshot to build a row's context
  menu
- **THEN** the descriptor is already present in that snapshot and no
  message is sent to the service to obtain it

#### Scenario: Activating the action sends no invoke

- **WHEN** the view carries out a descriptor's action
- **THEN** no invoke message reaches the missive service
