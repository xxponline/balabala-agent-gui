# op-schema Specification

## Purpose

A neutral structured-operation layer shared by debug tooling and future
agent invocation: every manipulable operation is described by an operation
spec — id, description, and a JSON Schema document — and handwritten JSON
is validated against that spec into a typed request with field-level
errors before anything is dispatched.

## Requirements

### Requirement: Operations are described by a published spec

Each operation SHALL be described by an operation spec carrying a stable
operation id, a human-readable description, and a JSON Schema document
derived from the operation's request type. The spec SHALL be obtainable
without invoking the operation.

#### Scenario: Ticket operations have specs

- **WHEN** a consumer requests the specs of the ticket operations
- **THEN** a spec exists for each exposed operation with its id,
  description, and JSON Schema document

### Requirement: Validation produces typed requests or field errors

Validating an operation's raw JSON input against its spec SHALL either
produce the operation's typed request or a list of field-level errors, each
naming the offending field path and what was wrong. Invalid input SHALL
NEVER be dispatched to the operation's interface.

#### Scenario: Valid input produces a typed request

- **WHEN** handwritten JSON satisfying the schema is validated
- **THEN** the typed request is produced and can be dispatched

#### Scenario: Missing required field reports its path

- **WHEN** JSON omitting a required field is validated
- **THEN** a field-level error naming that field is returned and nothing
  is dispatched

#### Scenario: Wrong type reports its path

- **WHEN** JSON assigning a string to a numeric field is validated
- **THEN** a field-level error naming that field is returned and nothing
  is dispatched

### Requirement: Schema validation is shape-only

Schema validation SHALL check structure and types only; domain invariants
remain the operating service's responsibility. Input that passes validation
but violates a service invariant SHALL be rejected by the service with an
explicit error surfaced back to the caller.

#### Scenario: Invariant violation is caught by the service

- **WHEN** a structurally valid create request names a predecessor in
  `new`, passes schema validation, and is dispatched
- **THEN** the service rejects it with an explicit error and no ticket is
  stored
