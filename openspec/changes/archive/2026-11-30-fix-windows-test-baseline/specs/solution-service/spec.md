# Spec Delta

## ADDED Requirements

### Requirement: Solutions file stores plain paths

Project paths persisted to `balabala.solutions.json` SHALL be stored in
plain form — without the Windows extended-length (`\\?\`) prefix that path
canonicalization produces — and the loader SHALL normalize historical
entries that carry the prefix, so a saved path and its loaded identity
compare equal. The file is user-editable plain JSON whose path values
SHALL round-trip unchanged through save and load.

#### Scenario: Saved path is plain

- **WHEN** a project rooted at a Windows path is added through a flow that
  canonicalizes paths and the solutions file is written
- **THEN** the file contains that path without any `\\?\` prefix

#### Scenario: Historical prefixed entries normalize on load

- **WHEN** an existing solutions file contains a `\\?\`-prefixed path and
  the workspace loads
- **THEN** the loaded project resolves to the same identity as its plain
  form, so submitting the same project again is treated as a no-op rather
  than a duplicate
