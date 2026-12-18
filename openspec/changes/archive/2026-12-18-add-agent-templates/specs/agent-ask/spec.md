# Spec Delta

## MODIFIED Requirements

### Requirement: ask_user is available in every agent session

When the chosen agent template enables `ask_user`, the session SHALL expose
an `ask_user` tool taking a title, optional shared context, and a questions
array of items with optional index label, one-line title, detailed body, and
optional string suggestions; its description SHALL state when to ask
(operator decision needed) and how to batch: coupled questions in one call,
independent questions in separate calls. A template that disables it SHALL
expose no `ask_user`.

#### Scenario: The model sees the tool

- **WHEN** an agent session starts from a template that enables `ask_user`
- **THEN** the model's tool declarations include `ask_user` with title,
  context, and questions parameters and a description of when to ask

#### Scenario: Disabled template omits the tool

- **WHEN** an agent session starts from a template that disables `ask_user`
- **THEN** the model's tool declarations contain no `ask_user` entry

#### Scenario: Batch guidance is part of the surface

- **WHEN** the model reads the tool's prompt guidance
- **THEN** it states that coupled questions are batched into one call as
  one questions array and independent questions are asked in separate calls
