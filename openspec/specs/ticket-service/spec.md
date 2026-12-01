# ticket-service Specification

## Purpose

Owns tickets as the bus service for handing work between agents and humans:
the ticket record, its four-state lifecycle with server-enforced causal-chain
invariants, the contract verbs that manipulate tickets, published view
snapshots, and persistence behind a swappable store abstraction.

## Requirements

### Requirement: Ticket record shape

The service SHALL store each ticket as a record carrying a monotonic
identifier, a title, a content body, a sender, a recipient, a status, the
solution and project it belongs to, an optional predecessor identifier, and
creation/update timestamps. Sender and recipient SHALL each carry a type
(`agent` or `user`) and an identifier string the service treats as opaque.
The solution and project SHALL be recorded but SHALL NOT influence which
tickets any view shows.

#### Scenario: Created ticket round-trips all fields

- **WHEN** a ticket is created with title, content, sender, recipient,
  solution, project, and no predecessor, and is then read back
- **THEN** every provided field is present unchanged, a monotonic id and
  timestamps are assigned, and status is `new`

#### Scenario: Sender and recipient ids are opaque

- **WHEN** two tickets are created with sender ids of unrelated string
  formats
- **THEN** both are stored verbatim without parsing or validation of the id
  content

### Requirement: Create validates the predecessor position

When a ticket is created with a predecessor, the service SHALL accept it
only if the predecessor exists, its status is `PhaseDone`, and no other
ticket already names it as predecessor. Otherwise creation SHALL fail with
an explicit error and no ticket SHALL be stored.

#### Scenario: PhaseDone predecessor with no successor is accepted

- **WHEN** a ticket is created with a predecessor whose status is
  `PhaseDone` and which has no successor yet
- **THEN** the ticket is stored with the predecessor link intact

#### Scenario: Predecessor in `new` is rejected

- **WHEN** a ticket is created with a predecessor whose status is `new`
- **THEN** creation fails with an explicit error and no ticket is stored

#### Scenario: Predecessor that already has a successor is rejected

- **WHEN** a ticket is created with a predecessor that another ticket
  already names as its predecessor
- **THEN** creation fails with an explicit error, keeping the chain linear

#### Scenario: Unknown predecessor is rejected

- **WHEN** a ticket is created naming a predecessor id that does not exist
- **THEN** creation fails with an explicit error and no ticket is stored

### Requirement: Status moves only forward

Ticket status SHALL move only forward along
`new → processing → PhaseDone → Done`. A claim operation SHALL move `new`
to `processing`. A complete operation SHALL move `new` or `processing` to
`PhaseDone`, so the human path may skip `processing`. No operation SHALL
move a status backward, and no operation other than finalization SHALL set
`Done`.

#### Scenario: Claim moves a ticket to processing

- **WHEN** a claim operation runs on a ticket in `new`
- **THEN** the ticket's status becomes `processing`

#### Scenario: Complete skips processing on the human path

- **WHEN** a complete operation runs on a ticket still in `new`
- **THEN** the ticket's status becomes `PhaseDone`

#### Scenario: Backward transition is rejected

- **WHEN** a complete operation runs on a ticket already in `Done`
- **THEN** the operation fails with an explicit error and the status is
  unchanged

### Requirement: Finalize closes only the tail ticket

The finalize operation SHALL succeed only when the target ticket has no
successor and its status is `PhaseDone`. It SHALL set that ticket's status
to `Done` and SHALL NOT change any other ticket's status.

#### Scenario: Tail in PhaseDone becomes Done

- **WHEN** finalize runs on a `PhaseDone` ticket that no ticket points to
- **THEN** only that ticket's status becomes `Done`

#### Scenario: Finalize rejects a ticket with a successor

- **WHEN** finalize runs on a `PhaseDone` ticket that another ticket names
  as predecessor
- **THEN** the operation fails with an explicit error and no status changes

#### Scenario: Finalize rejects a non-PhaseDone ticket

- **WHEN** finalize runs on a ticket in `processing`
- **THEN** the operation fails with an explicit error and no status changes

### Requirement: Delete removes a Done ticket with its whole chain

The delete operation SHALL succeed only for a ticket whose status is `Done`,
and SHALL remove that ticket together with every ticket reachable from it
through predecessor links. Deleting any other ticket SHALL fail with an
explicit error and change nothing.

#### Scenario: Deleting the Done tail removes all predecessors

- **WHEN** delete runs on a `Done` ticket that heads a three-ticket chain
- **THEN** all three tickets are gone and no ticket references a removed id

#### Scenario: Deleting a PhaseDone ticket is rejected

- **WHEN** delete runs on a ticket whose status is `PhaseDone`
- **THEN** the operation fails with an explicit error and the chain is
  untouched

### Requirement: Published view carries active and finished tickets

The service SHALL let participants subscribe to view updates and SHALL
publish a complete snapshot whenever either side of the view would differ.
The snapshot SHALL carry two sides: the active side holding every ticket
whose status is `new` or `processing`, and the finished side holding every
ticket whose status is `PhaseDone` or `Done`. Subscribers SHALL NOT need to
poll to learn the current view.

#### Scenario: A created ticket reaches the subscriber

- **WHEN** a ticket is created while a participant is subscribed
- **THEN** the subscriber receives a snapshot whose active side contains
  the new ticket

#### Scenario: Completed tickets move to the finished side

- **WHEN** the last active ticket of a chain is completed or finalized
- **THEN** the active side no longer contains any ticket of that chain and
  the finished side carries those tickets with their current statuses

#### Scenario: Unchanged view publishes nothing

- **WHEN** an operation leaves both the active and the finished sides and
  their content identical
- **THEN** no view message is delivered to subscribers

### Requirement: Storage persists per workspace behind an interface

Tickets SHALL be persisted so they survive an application restart, with all
storage access behind an interface that a different backend can implement
without changing service behavior. Storage SHALL be scoped to the currently
open workspace: a different workspace sees a different set of tickets.

#### Scenario: Tickets survive a restart

- **WHEN** tickets are created, the application restarts, and the same
  workspace opens
- **THEN** the previously created tickets are present with their ids,
  statuses, and predecessor links intact

#### Scenario: Workspace switch changes the ticket set

- **WHEN** the application switches to a different workspace
- **THEN** the view shows only tickets belonging to that workspace

### Requirement: Message handler never blocks on storage

Handling a ticket operation SHALL NOT block the service's message handler
on storage I/O; the operation completes off the handler thread and its
resulting view update reaches subscribers afterward.

#### Scenario: Slow storage does not stall other requests

- **WHEN** a storage write is slow while another participant sends an
  unrelated request to the service
- **THEN** the other request is handled with normal handler latency rather
  than waiting for the write to finish
