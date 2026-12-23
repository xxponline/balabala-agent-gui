# Spec Delta

## MODIFIED Requirements

### Requirement: Tool switches drive the tool allowlist and injected manifest

On launch the service SHALL pass the names of all enabled pi built-in tools,
the enabled `codemode` extension tool when enabled, and enabled injected
tools as the `--tools` allowlist, SHALL omit disabled injected tools from the
injected tool manifest, and SHALL pass `--no-builtin-tools` only when neither
these switches nor the MCP subsystem yield any tool name. MCP tool names SHALL
be added to the `--tools` allowlist by the MCP subsystem according to the
templates each server reverse-selects, independent of the template's tool
switches.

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
  and no MCP server reverse-selects it
- **THEN** the launch arguments carry `--no-builtin-tools` and the injected
  manifest contains no tools

#### Scenario: MCP entries are independent of template switches

- **WHEN** a server reverse-selects a template that enables no tool at all
- **THEN** the launch arguments carry `--tools` naming exactly that server's
  `mcp__` tool names, with no `--no-builtin-tools` flag
