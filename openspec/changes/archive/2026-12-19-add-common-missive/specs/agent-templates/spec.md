# Spec Delta

## MODIFIED Requirements

### Requirement: Tool switch vocabulary

Template tool switches SHALL cover the pi built-in tools `read`, `bash`,
`powershell`, `edit`, `write`, `grep`, `find`, `ls` and the externally
injected tools `ask_user`, `handoff_to_implement`, and `common_missive`,
each independently enabled or disabled.

#### Scenario: Every switch round-trips

- **WHEN** a template is saved with an arbitrary on/off combination across
  all eleven switches
- **THEN** reading it back preserves every built-in and injected switch
  value individually

### Requirement: Built-in Default template

The agent service SHALL always provide an in-memory Default template with
reserved id 0 and name `Default`. It SHALL have type `customization`, an empty
system prompt, `read`/`bash`/`edit`/`write` plus `ask_user`,
`handoff_to_implement`, and `common_missive` enabled, the remaining built-in
tools disabled, and trust enabled. Default SHALL NOT be persisted, edited,
renamed, or deleted, and no custom template SHALL take the name `Default`.

#### Scenario: Default exists in a fresh workspace

- **WHEN** a workspace with no template config file is opened
- **THEN** the template list contains Default with id 0, type
  `customization`, empty prompt, trust enabled, and the default tool recipe

#### Scenario: Default is read-only

- **WHEN** an update or delete request names the Default template
- **THEN** the request is rejected, no state or file changes, and Default
  remains unchanged

#### Scenario: The reserved name cannot be reused

- **WHEN** a custom template is saved with the name `Default`
- **THEN** the save is rejected and no template is created or modified
