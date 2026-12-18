# Spec Delta

## MODIFIED Requirements

### Requirement: A handoff_to_implement tool is available in every agent session

A session whose chosen agent template enables `handoff_to_implement` SHALL
expose a `handoff_to_implement` tool carrying a title and a content string (a
flat markdown task description). Its model-visible description SHALL be
minimal: the tool is invoked explicitly by user-authored skills that pair with
project workflows, not through model-directed guidance. A session whose
template disables `handoff_to_implement` SHALL NOT expose it.

#### Scenario: The session declares the tool

- **WHEN** an agent session starts from a template that enables
  `handoff_to_implement`
- **THEN** the model's tool declarations include `handoff_to_implement`
  with title and content parameters and a minimal description

#### Scenario: Disabled template omits the tool

- **WHEN** an agent session starts from a template that disables
  `handoff_to_implement`
- **THEN** the model's tool declarations contain no `handoff_to_implement`
  entry
