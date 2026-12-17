# Spec Delta

## MODIFIED Requirements

### Requirement: Tag identifies the emitting crate

Each record's `tag` SHALL identify the crate that emitted it, derived from
the record's module path at a single point so the mapping can be refined
without touching call sites.

#### Scenario: Tag names the emitting crate

- **WHEN** the agent-subsystem crate emits a record
- **THEN** the record's tag is `agent-subsystem` while its target remains the
  full module path
