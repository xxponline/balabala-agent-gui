# Spec Delta

## MODIFIED Requirements

### Requirement: Schema validation is shape-only

Schema validation SHALL check structure and types only; domain invariants
remain the operating service's responsibility. Input that passes validation
but violates a service invariant SHALL be rejected by the service with an
explicit error surfaced back to the caller.

#### Scenario: Invariant violation is caught by the service

- **WHEN** a structurally valid create request names a predecessor in
  `new`, passes schema validation, and is dispatched
- **THEN** the service rejects it with an explicit error and no missive is
  stored

## REMOVED Requirements

### Requirement: Operations are described by a published spec

**Reason**: 场景标题 `Ticket operations have specs` 需更名为 `Missive
operations have specs`；OpenSpec 的 MODIFIED 不允许改场景标题（会判为场景
丢失），故整块按更名后的需求头重新签发，内容与行为不变。

**Migration**: 见 ADDED → `Each operation has a published spec`。

## ADDED Requirements

### Requirement: Each operation has a published spec

Each operation SHALL be described by an operation spec carrying a stable
operation id, a human-readable description, and a JSON Schema document
derived from the operation's request type. The spec SHALL be obtainable
without invoking the operation.

#### Scenario: Missive operations have specs

- **WHEN** a consumer requests the specs of the missive operations
- **THEN** a spec exists for each exposed operation with its id,
  description, and JSON Schema document
