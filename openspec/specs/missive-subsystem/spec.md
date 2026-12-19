# missive-subsystem Specification

## Purpose

Owns missives as the bus service for handing work between agents and humans:
the missive record, its four-state lifecycle with server-enforced causal-chain
invariants, the contract verbs that manipulate missives, published view
snapshots, and persistence behind a swappable store abstraction.

## Requirements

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

### Requirement: Create validates the predecessor position

When a missive is created with a predecessor, the service SHALL accept it
only if the predecessor exists, its status is `PhaseDone`, and no other
missive already names it as predecessor. Otherwise creation SHALL fail with
an explicit error and no missive SHALL be stored.

#### Scenario: PhaseDone predecessor with no successor is accepted

- **WHEN** a missive is created with a predecessor whose status is
  `PhaseDone` and which has no successor yet
- **THEN** the missive is stored with the predecessor link intact

#### Scenario: Predecessor in `new` is rejected

- **WHEN** a missive is created with a predecessor whose status is `new`
- **THEN** creation fails with an explicit error and no missive is stored

#### Scenario: Predecessor that already has a successor is rejected

- **WHEN** a missive is created with a predecessor that another missive
  already names as its predecessor
- **THEN** creation fails with an explicit error, keeping the chain linear

#### Scenario: Unknown predecessor is rejected

- **WHEN** a missive is created naming a predecessor id that does not exist
- **THEN** creation fails with an explicit error and no missive is stored

### Requirement: Status moves only forward

Missive status SHALL move only forward along
`new → processing → PhaseDone → Done`. A claim operation SHALL move `new`
to `processing`. A complete operation SHALL move `new` or `processing` to
`PhaseDone`, so the human path may skip `processing`. No operation SHALL
move a status backward, and no operation other than finalization SHALL set
`Done`.

#### Scenario: Claim moves a missive to processing

- **WHEN** a claim operation runs on a missive in `new`
- **THEN** the missive's status becomes `processing`

#### Scenario: Complete skips processing on the human path

- **WHEN** a complete operation runs on a missive still in `new`
- **THEN** the missive's status becomes `PhaseDone`

#### Scenario: Backward transition is rejected

- **WHEN** a complete operation runs on a missive already in `Done`
- **THEN** the operation fails with an explicit error and the status is
  unchanged

### Requirement: Finalize closes only the tail missive

The finalize operation SHALL succeed only when the target missive has no
successor and its status is `PhaseDone`. It SHALL set that missive's status
to `Done` and SHALL NOT change any other missive's status.

#### Scenario: Tail in PhaseDone becomes Done

- **WHEN** finalize runs on a `PhaseDone` missive that no missive points to
- **THEN** only that missive's status becomes `Done`

#### Scenario: Finalize rejects a missive with a successor

- **WHEN** finalize runs on a `PhaseDone` missive that another missive names
  as predecessor
- **THEN** the operation fails with an explicit error and no status changes

#### Scenario: Finalize rejects a non-PhaseDone missive

- **WHEN** finalize runs on a missive in `processing`
- **THEN** the operation fails with an explicit error and no status changes

### Requirement: Delete removes a Done missive with its whole chain

The delete operation SHALL succeed only for a missive whose status is `Done`,
and SHALL remove that missive together with every missive reachable from it
through predecessor links. Deleting any other missive SHALL fail with an
explicit error and change nothing.

#### Scenario: Deleting the Done tail removes all predecessors

- **WHEN** delete runs on a `Done` missive that heads a three-missive chain
- **THEN** all three missives are gone and no missive references a removed id

#### Scenario: Deleting a PhaseDone missive is rejected

- **WHEN** delete runs on a missive whose status is `PhaseDone`
- **THEN** the operation fails with an explicit error and the chain is
  untouched

### Requirement: Published view carries active and finished missives

The service SHALL let participants subscribe to view updates and SHALL
publish a complete snapshot whenever either side of the view would differ.
The snapshot SHALL carry two sides: the active side holding every missive
whose status is `new` or `processing`, and the finished side holding every
missive whose status is `PhaseDone` or `Done`. Subscribers SHALL NOT need to
poll to learn the current view.

#### Scenario: A created missive reaches the subscriber

- **WHEN** a missive is created while a participant is subscribed
- **THEN** the subscriber receives a snapshot whose active side contains
  the new missive

#### Scenario: Completed missives move to the finished side

- **WHEN** the last active missive of a chain is completed or finalized
- **THEN** the active side no longer contains any missive of that chain and
  the finished side carries those missives with their current statuses

#### Scenario: Unchanged view publishes nothing

- **WHEN** an operation leaves both the active and the finished sides and
  their content identical
- **THEN** no view message is delivered to subscribers

### Requirement: Storage persists per workspace behind an interface

Missives SHALL be persisted so they survive an application restart, with all
storage access behind an interface that a different backend can implement
without changing service behavior. Storage SHALL be scoped to the currently
open workspace: a different workspace sees a different set of missives.

#### Scenario: Missives survive a restart

- **WHEN** missives are created, the application restarts, and the same
  workspace opens
- **THEN** the previously created missives are present with their ids,
  statuses, and predecessor links intact

#### Scenario: Workspace switch changes the missive set

- **WHEN** the application switches to a different workspace
- **THEN** the view shows only missives belonging to that workspace

### Requirement: Message handler never blocks on storage

Handling a missive operation SHALL NOT block the service's message handler
on storage I/O; the operation completes off the handler thread and its
resulting view update reaches subscribers afterward.

#### Scenario: Slow storage does not stall other requests

- **WHEN** a storage write is slow while another participant sends an
  unrelated request to the service
- **THEN** the other request is handled with normal handler latency rather
  than waiting for the write to finish

### Requirement: Chain reads reply the whole chain in order

The service SHALL answer a chain read naming any missive id with the complete
linear chain containing it: every member's full record, ordered from chain
head to tail. Members SHALL be reported regardless of their status or view
side. A chain read SHALL NOT publish any view update.

#### Scenario: The chain is replied from any member

- **WHEN** a chain read names the middle missive of a three-missive chain
- **THEN** the reply carries all three records ordered head to tail

#### Scenario: A read publishes nothing

- **WHEN** a chain read completes while no missive has changed
- **THEN** no view update is delivered to subscribers

#### Scenario: Mixed-status chains are replied whole

- **WHEN** a chain read names a `new` missive whose predecessors are
  `PhaseDone` and `Done`
- **THEN** the reply carries all three members with their current statuses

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

### Requirement: Chain reads fail explicitly for unknown or unbound targets

A chain read naming an id the service does not hold, or arriving while no
workspace is bound, SHALL reply an explicit error naming the reason. No
partial chain SHALL be replied on failure.

#### Scenario: Unknown id is an explicit error

- **WHEN** a chain read names an id that does not exist
- **THEN** the reply is an explicit error naming the id and no chain

#### Scenario: Unbound workspace is an explicit error

- **WHEN** a chain read arrives while no workspace is bound
- **THEN** the reply is an explicit error and no chain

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
