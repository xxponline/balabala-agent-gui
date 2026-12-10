# Spec Delta

> `add-missive-chain-detail`: a new center-tab family for missive chain
> detail, opened by anchor missive id through its own entry point (the debug
> section's id-direct shape, not the file-object backend).

## ADDED Requirements

### Requirement: Missive chain tabs open through the chain entry point

The system SHALL provide a center-tab entry point for missive chain detail,
separate from the file-object backend, that accepts an anchor missive id and
opens the chain viewer as a center tab appended after the console. Its dedup
identity SHALL be the anchor id in its own namespaced family, independent of
file paths and section ids. Chain tabs SHALL be closable, and closing one
SHALL remove its dedup entry so the same anchor can be opened again later.

#### Scenario: Chain tab opens after the console

- **WHEN** a missive chain detail is opened while only the console tab exists
- **THEN** the chain tab appears after the console and becomes active, and
  the console remains unclosable

#### Scenario: Chain identity is namespaced from file paths

- **WHEN** a missive anchor id string equals an open file path
- **THEN** a separate chain tab is created; no file tab is focused or
  replaced

#### Scenario: Closing a chain tab removes its dedup entry

- **WHEN** a chain tab is closed and the same anchor missive is opened again
- **THEN** a fresh chain tab opens rather than an error or a focus of a
  removed tab
