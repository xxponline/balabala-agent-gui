# Spec Delta

## MODIFIED Requirements

### Requirement: Tool switch vocabulary

Template tool switches SHALL cover the pi built-in tools `read`, `bash`,
`powershell`, `edit`, `write`, `grep`, `find`, `ls`, the externally injected
tools `ask_user`, `handoff_to_implement`, and `common_missive`, and the pi
extension tool `codemode`, each independently enabled or disabled.

#### Scenario: Every switch round-trips

- **WHEN** a template is saved with an arbitrary on/off combination across
  all twelve switches
- **THEN** reading it back preserves every built-in, injected, and extension
  switch value individually

#### Scenario: A legacy config without the extension switch loads

- **WHEN** a workspace config file written before the `codemode` switch
  existed is loaded
- **THEN** loading succeeds and the missing switch reads as disabled, with
  all other switch values preserved

#### Scenario: The extension switch is independent of the built-ins

- **WHEN** a template enables `codemode` while every built-in tool is
  disabled
- **THEN** reading it back returns `codemode` enabled and all built-in
  switches disabled, with no preset applied either way

### Requirement: Built-in Default template

The agent service SHALL always provide an in-memory Default template with
reserved id 0 and name `Default`. It SHALL have type `customization`, an empty
system prompt, `read`/`bash`/`edit`/`write` plus `ask_user`,
`handoff_to_implement`, and `common_missive` enabled, the remaining built-in
tools and the `codemode` extension tool disabled, and trust enabled. Default
SHALL NOT be persisted, edited, renamed, or deleted, and no custom template
SHALL take the name `Default`.

#### Scenario: Default exists in a fresh workspace

- **WHEN** a workspace with no template config file is opened
- **THEN** the template list contains Default with id 0, type
  `customization`, empty prompt, trust enabled, `codemode` disabled, and the
  default tool recipe

#### Scenario: Default is read-only

- **WHEN** an update or delete request names the Default template
- **THEN** the request is rejected, no state or file changes, and Default
  remains unchanged

#### Scenario: The reserved name cannot be reused

- **WHEN** a custom template is saved with the name `Default`
- **THEN** the save is rejected and no template is created or modified

### Requirement: Tool switches drive the tool allowlist and injected manifest

On launch the service SHALL pass the names of all enabled pi built-in tools,
the enabled `codemode` extension tool when enabled, and enabled injected
tools as the `--tools` allowlist, SHALL omit disabled injected tools from the
injected tool manifest, and SHALL pass `--no-builtin-tools` when no tool is
enabled. MCP tools SHALL remain unaffected (no `mcp__` entry is added).

#### Scenario: Enabled tools form the allowlist

- **WHEN** a template enables `read`, `grep`, and `ask_user` only
- **THEN** the launch arguments carry `--tools` naming exactly `read`,
  `grep`, and `ask_user`

#### Scenario: The extension switch reaches the allowlist

- **WHEN** a template enables `codemode` together with `read` and `bash`
- **THEN** the launch arguments carry `--tools` naming `read`, `bash`, and
  `codemode`

#### Scenario: The extension switch alone replaces the whole selection

- **WHEN** a template enables only `codemode` and disables every other
  switch
- **THEN** the launch arguments carry `--tools` naming exactly `codemode`,
  with no `--no-builtin-tools` flag

#### Scenario: Disabled extension tool is absent from the allowlist

- **WHEN** a template disables `codemode` while enabling other tools
- **THEN** the launch arguments' `--tools` list contains no `codemode` entry

#### Scenario: Disabled injected tool is absent from the manifest

- **WHEN** a template disables `ask_user`
- **THEN** the injected tool manifest contains no `ask_user` and the model
  receives no `ask_user` declaration

#### Scenario: No tools enabled

- **WHEN** a template disables every built-in, injected, and extension tool
- **THEN** the launch arguments carry `--no-builtin-tools`, the injected
  manifest contains no tools, and no `mcp__` entry is added
