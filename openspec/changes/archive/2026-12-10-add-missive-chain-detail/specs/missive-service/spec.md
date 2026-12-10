# Spec Delta

> `add-missive-chain-detail`: the service gains one read verb — a chain read
> that replies the whole linear chain around any member, so a view-model can
> hold the chain as a doubly-navigable structure. No storage model change:
> chains stay linear predecessor links.

## ADDED Requirements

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
