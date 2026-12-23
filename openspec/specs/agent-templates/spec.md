# agent-templates Specification

## Purpose

Workspace-scoped agent templates define reusable session launch recipes — type,
system prompt, tool switches, and trust — with an in-memory Default template
plus operator-authored templates persisted in the workspace and chosen at
session creation.

## Requirements

### Requirement: Template model

An agent template SHALL carry a stable service-assigned id, a unique non-empty
name, a type (`explorer`, `implementer`, `reviewer`, or `customization`), a
main system prompt, per-tool switches, and a trust flag. The type SHALL be a
classification label only. Sessions SHALL NOT record which template created
them.

#### Scenario: A template carries the full launch recipe

- **WHEN** a template is created with a name, type, system prompt, tool
  switches, and trust flag
- **THEN** reading it back returns the same id, name, type, prompt, tool
  switches, and trust flag

#### Scenario: Type is only a label

- **WHEN** a template's type is set to `explorer`
- **THEN** its stored system prompt, tool switches, and trust flag remain
  exactly as set, with no preset applied

#### Scenario: A session does not remember its template

- **WHEN** a session is created from a template and later listed or
  projected
- **THEN** neither the session projection nor its display data names the
  template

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

### Requirement: Custom templates persist in the workspace

The agent service SHALL be the sole writer of custom templates in the
workspace config file `.balabala.agent.json` under the workspace directory,
created lazily on the first accepted save. Default SHALL never be written. A
missing, unreadable, unparseable, or unknown-version file SHALL load as no
custom templates without blocking workspace opening. A write failure SHALL
keep the in-memory change and surface a failure notice without panicking.

#### Scenario: First save creates the workspace file

- **WHEN** a custom template is saved in a workspace that has no template
  config file
- **THEN** `.balabala.agent.json` is created under that workspace and
  contains the custom template but not Default

#### Scenario: Custom templates round-trip

- **WHEN** a workspace with saved custom templates is reopened
- **THEN** the template list contains Default followed by those custom
  templates with their ids, fields, and names preserved

#### Scenario: Unreadable config falls back to Default

- **WHEN** a workspace opens whose template config file is corrupt or
  carries an unknown format version
- **THEN** opening proceeds with Default as the only template and no error
  dialog blocks the open

#### Scenario: Write failure keeps memory and reports

- **WHEN** saving a valid custom template fails because the workspace file
  cannot be written
- **THEN** the in-memory template change remains, the application does not
  panic, and a failure notice is surfaced

### Requirement: Template store binds to the open workspace

On workspace open the agent service SHALL be bound to the workspace directory,
load that workspace's custom templates, and publish the template list to
observers. Template save and delete requests SHALL write to the bound
workspace; when no workspace is bound they SHALL be rejected with a failure
notice and change nothing.

#### Scenario: Binding loads the workspace templates

- **WHEN** the agent service is bound to a workspace directory
- **THEN** it loads that directory's `.balabala.agent.json` and publishes
  Default plus the loaded custom templates

#### Scenario: Save without a bound workspace is rejected

- **WHEN** a template save request arrives before any workspace is bound
- **THEN** the request is rejected with a failure notice naming the
  operation and no template or file changes

### Requirement: Template validation and CRUD

The service SHALL accept create, update, and delete for custom templates.
Create SHALL assign a new stable id; update SHALL preserve the template's id;
name uniqueness SHALL be checked after trimming whitespace. A save whose
trimmed name is empty, equals `Default`, or duplicates another template's name
SHALL be rejected without changing state. Deleting a template SHALL affect
only later session creation, leaving existing sessions untouched.

#### Scenario: Create assigns a new id

- **WHEN** a valid new custom template is saved
- **THEN** it appears in the template list with a service-assigned id that
  differs from Default and all existing templates

#### Scenario: Rename keeps the id

- **WHEN** an existing custom template is saved with a new unique name
- **THEN** its id is unchanged and the new name is reflected in the template
  list

#### Scenario: Invalid names are rejected

- **WHEN** a save has an empty trimmed name, the name `Default`, or a name
  already used by another template
- **THEN** the save is rejected, the failure names the reason, and no
  template is created or modified

#### Scenario: Delete leaves running sessions alone

- **WHEN** a template is deleted while a session created from it is running
- **THEN** the template disappears from the list and the running session
  continues unaffected

### Requirement: Template picker at session creation

Activating the single session entry on a project or worktree row SHALL open a
single-select dialog listing Default first and then every custom template.
Confirming SHALL create the session in that row's location with the selected
template; cancelling or timing out SHALL change nothing. A selected template
that no longer exists when creation runs SHALL fail creation with a notice
naming the failure and create no session.

#### Scenario: Picker lists Default first

- **WHEN** the user activates the session entry while two custom templates
  exist
- **THEN** a single-select dialog lists Default first, followed by the two
  custom templates

#### Scenario: Confirming creates the session with the chosen template

- **WHEN** the user selects a custom template and confirms the picker
- **THEN** exactly one session is created at that row's location using that
  template's launch recipe

#### Scenario: Cancelling or timing out changes nothing

- **WHEN** the user cancels the picker or it times out unanswered
- **THEN** no session is created and no other state changes

#### Scenario: Deleted template fails creation visibly

- **WHEN** the picker's selected template is deleted before creation runs
- **THEN** creation fails with a failure notice naming the operation and no
  session row appears

### Requirement: Chosen template's trust flag selects the launch trust override

A session started from a template SHALL pass `--approve` when the template is
trusted and `--no-approve` when it is untrusted. The override SHALL belong to
that run only and SHALL NOT be written to any trust store.

#### Scenario: Trusted template approves

- **WHEN** a session is created from a template whose trust flag is enabled
- **THEN** its pi process launches with `--approve`

#### Scenario: Untrusted template denies

- **WHEN** a session is created from a template whose trust flag is disabled
- **THEN** its pi process launches with `--no-approve` and not `--approve`

#### Scenario: Nothing is written to the trust store

- **WHEN** sessions are created from trusted and untrusted templates and
  later closed
- **THEN** this application has persisted no trust decision

### Requirement: Non-empty template system prompt replaces pi's default prompt

When a template's system prompt is non-empty, the session SHALL launch with
`--system-prompt` naming a staged temporary file whose contents are exactly
that prompt, and the staged file SHALL be discarded with the session. When the
prompt is empty, no system-prompt flag SHALL be added.

#### Scenario: Empty prompt leaves pi's default in place

- **WHEN** a session is created from a template whose system prompt is empty
- **THEN** the launch arguments contain neither `--system-prompt` nor
  `--append-system-prompt`

#### Scenario: Non-empty prompt is staged and passed

- **WHEN** a session is created from a template with a system prompt
- **THEN** the launch arguments pass `--system-prompt` with a staged file
  whose contents equal the template's prompt text verbatim

#### Scenario: Staged prompt is cleaned up

- **WHEN** a session created with a non-empty prompt is closed
- **THEN** its staged prompt file is removed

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

### Requirement: Agent Templates configuration panel

The application SHALL register an Agent Templates configuration panel in
`View > Settings…`. The panel SHALL list Default read-only and every custom
template, and SHALL let the operator create, edit, and delete custom templates
through service requests. Accepted changes SHALL appear in the panel without
restart; rejected changes SHALL surface a notice naming the operation.

#### Scenario: Default is shown read-only

- **WHEN** the Agent Templates panel is open
- **THEN** Default is listed and offers no edit or delete action

#### Scenario: Custom template lifecycle through the panel

- **WHEN** the user creates, edits, and deletes a custom template in the
  panel
- **THEN** each accepted change is persisted by the service and the list
  reflects it without restarting the application

#### Scenario: Rejected panel change surfaces a notice

- **WHEN** the panel submits a save the service rejects
- **THEN** a failure notice naming the operation appears and the stored
  template list is unchanged
