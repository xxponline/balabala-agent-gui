# mcp Specification

## Purpose

Owns external tool-server access for agent sessions: workspace-configured MCP
servers, protocol adaptation, per-session tool exposure and leases with a
call-time gate, the right-dock MCP panel, and keeping pi's built-in MCP
support switched off.

## Requirements

### Requirement: Workspace MCP server configuration

The MCP service SHALL own a workspace-scoped server configuration file
(`.balabala.mcp.json`) written only by the service, carrying a list of servers
where each server has a unique id, a transport, a mode (`shared` or
`exclusive`), and the list of agent templates that see its tools. A missing,
unreadable, corrupt, or unknown-version file SHALL resolve to an empty server
list without blocking startup, and panel edits SHALL be persisted by the
service.

#### Scenario: Absent configuration means no servers

- **WHEN** a workspace without `.balabala.mcp.json` is opened
- **THEN** the server list is empty and the panel shows no servers

#### Scenario: Unreadable configuration degrades to empty

- **WHEN** the configuration file is corrupt or carries an unknown version
- **THEN** the service starts with no servers and records the failure in the log

#### Scenario: Panel edits persist through the service

- **WHEN** the user changes a server's reverse-selected templates in the panel
- **THEN** the service writes the workspace configuration and the change
  survives reopening the workspace

### Requirement: First-cut server transports

The service SHALL connect servers over MCP `stdio`, MCP `streamable-http`,
and a native `blender-lab` socket adapter, with the last expressed as the
server's own transport rather than an external bridge process. A server that
fails to connect or names an unsupported transport SHALL be reported as
failed while every other server keeps its own state.

#### Scenario: Standard transports connect and list tools

- **WHEN** a `stdio` server and a `streamable-http` server are configured and
  reachable
- **THEN** each connects and contributes its advertised tools

#### Scenario: The Blender adapter converts the lab socket protocol

- **WHEN** a `blender-lab` server is configured and the Blender lab MCP
  plugin is listening on its socket
- **THEN** the service exposes Blender tools (arbitrary Python execution,
  scene overview, object listing, object detail) without any external
  bridge script, and a closed Blender port is reported as a connection
  failure of that server only

### Requirement: Servers reverse-select templates

Which sessions see a server's tools SHALL be declared on the server (a list of
template ids checked in the MCP panel), not on agent templates; templates SHALL
carry no MCP fields. A selection change SHALL affect only sessions created
after the change.

#### Scenario: A ticked template sees the server's tools

- **WHEN** a server reverse-selects template T and a session is created from T
- **THEN** that session's tool declarations include the server's tools

#### Scenario: An unticked template sees nothing

- **WHEN** a session is created from a template the server does not
  reverse-select
- **THEN** none of that server's tools appear in the session's declarations

#### Scenario: Open sessions keep their manifest

- **WHEN** the server's template selection changes while a session is open
- **THEN** that session's tool declarations stay as they were at its creation

### Requirement: MCP tools are namespaced and allowlisted

Tools contributed by the service SHALL be named `mcp__<server-id>__<tool>` and
SHALL be added to the session's launch `--tools` allowlist independently of
the template's tool switches, so they reach the model even when the template
enables no built-in tool.

#### Scenario: Names reach the launch allowlist

- **WHEN** a session's template is reverse-selected by server `blender`
- **THEN** the session's launch arguments carry an allowlist containing its
  `mcp__blender__...` tool names

#### Scenario: MCP tools survive an all-off template

- **WHEN** a session is created from a template with every tool switch off and
  server `weather` reverse-selects it
- **THEN** the launch still adds the `mcp__weather__...` names while built-in
  tools remain disabled

### Requirement: Visibility and lease are separate layers

A server's tools SHALL appear in a session's declarations whenever the server
reverse-selects the session's template, whether or not the session holds a
lease; whether a call is allowed SHALL be decided at call time by the lease
gate, which SHALL reject a call without a valid lease without contacting the
upstream server.

#### Scenario: Calling a leased-less stateful server is refused

- **WHEN** a session calls a tool of an exclusive server it holds no lease for
- **THEN** the call is rejected and the model receives an error stating it has
  no lease and must request user access

#### Scenario: The refused call never reaches the server

- **WHEN** the lease gate rejects a call
- **THEN** no request is sent to the upstream server

### Requirement: Shared servers default to a lease

For a `shared` server, every session whose template the server reverse-selects
SHALL receive a lease when the session is created, granting usable tools
immediately; the operator SHALL be able to revoke and restore that lease for
one session from the panel's server context menu, and a call after revocation
SHALL be refused until the lease is restored.

#### Scenario: Shared server works right after creation

- **WHEN** a session is created from a template a shared server ticks
- **THEN** calls to that server's tools succeed immediately

#### Scenario: Revoked shared lease refuses calls until restored

- **WHEN** the operator revokes a session's lease on a shared server and the
  model calls one of its tools
- **THEN** the call is refused with a permission error, and after the operator
  restores the lease the next call succeeds

### Requirement: Exclusive servers hold one lease and transfer it

An `exclusive` server SHALL start with no lease; at most one session SHALL hold
its lease at a time; granting it to a session SHALL transfer it from the
current holder in one action, after which the previous holder's next call SHALL
be refused as revoked. Closing a session SHALL release its leases, and a call
already in flight when a lease is revoked SHALL run to completion rather than
being cancelled.

#### Scenario: Exclusive server starts unleased

- **WHEN** a session is created from a template an exclusive server ticks
- **THEN** the session sees the tools but every call is refused until the
  operator grants the lease

#### Scenario: Granting transfers the lease

- **WHEN** session A holds the exclusive lease and the operator grants the
  server to session B
- **THEN** B's calls succeed and A's next call is refused as revoked

#### Scenario: Closing a session releases its lease

- **WHEN** the session holding an exclusive lease closes
- **THEN** the server becomes unleased and can be granted to another session

#### Scenario: In-flight calls are not cancelled by revocation

- **WHEN** a lease is revoked while a call made under it is running
- **THEN** that call completes and returns its result, and only later calls
  are refused

### Requirement: MCP settings panel owns server editing

The application SHALL provide a center-dock MCP settings panel, registered as
an application configuration panel reachable from View > Settings…, listing
every configured server and supporting add, delete, and edits of a server's
name, mode, enabled flag, transport, and reverse-selected agent templates. A
server id SHALL be editable only at creation, and every accepted edit SHALL be
persisted by the service.

#### Scenario: Adding a server makes it appear and persists it

- **WHEN** the operator saves a new server with a valid id, name and the
  required transport fields
- **THEN** the server appears in the list, is written to the workspace MCP
  configuration, and every other server keeps its own connection state

#### Scenario: Invalid or duplicate id is rejected inline

- **WHEN** the operator saves with an id that is not lowercase kebab, contains
  `__`, or is already used by another server
- **THEN** the panel shows an inline error on the form and the workspace
  configuration file is not rewritten

#### Scenario: Editing an existing server keeps its identity

- **WHEN** the operator changes an existing server's name or transport fields
  and saves
- **THEN** the change is persisted under the same id and the id field is not
  editable for that server

#### Scenario: Deleting a server persists and drops its leases

- **WHEN** the operator deletes a server and confirms
- **THEN** the server leaves the list and the workspace configuration, and its
  lease holders are gone

### Requirement: Panel switches the protocol adapter per server

The MCP settings panel SHALL present the protocol adapter as exactly one of
the three supported transports (stdio, streamable-http, blender-lab), SHALL
show that transport's own fields for editing, and SHALL rebuild the server's
connection from the newly selected transport when the selection changes.

#### Scenario: Fields follow the selected transport

- **WHEN** the operator selects stdio, streamable-http, or blender-lab in the
  form
- **THEN** the form shows only that transport's fields (command/args/env/cwd,
  url/headers, host/port respectively)

#### Scenario: Switching transport reconnects that server only

- **WHEN** the operator switches an existing server from one transport to
  another and saves
- **THEN** that server connects using an adapter built for the new transport
  and every other server keeps its state

### Requirement: Connect check probes a transport draft

The MCP settings panel SHALL provide a connect check that probes the transport
currently in the form and reports either the number of tools the upstream
advertises or the failure reason. A connect check SHALL NOT persist
configuration, SHALL NOT change any server's runtime state or leases, and SHALL
NOT stall other MCP operations while it runs.

#### Scenario: Successful check reports the tool count

- **WHEN** the operator runs a connect check against a reachable transport
  draft
- **THEN** the panel shows the advertised tool count, the workspace
  configuration file is untouched, and the server list state is unchanged

#### Scenario: Failed check reports the reason

- **WHEN** the operator runs a connect check against an unreachable or
  unsupported transport draft
- **THEN** the panel shows the failure reason and no server row changes state

#### Scenario: A slow check does not freeze the service

- **WHEN** a connect check is in flight against a transport that never answers
- **THEN** other MCP operations (lease actions, reconnect, tool calls) keep
  being served while the check is outstanding

### Requirement: Connections report a connecting state

A server whose connection is being established SHALL report the state
`connecting` until the attempt resolves to `connected` or `failed`. Calls
SHALL be refused while a server is connecting without contacting the upstream,
and a connection result superseded by a later edit, disable, or removal SHALL
NOT change the server's state.

#### Scenario: Newly enabled server shows connecting first

- **WHEN** a server is enabled (by adding, editing, enabling, or reconnecting
  it)
- **THEN** its row reports `connecting` and later becomes `connected` or
  `failed` with a reason

#### Scenario: Calls during connecting are refused without reaching upstream

- **WHEN** a session calls a tool of a server that is still connecting
- **THEN** the call is refused with a connecting error and no request is sent
  to the upstream server

#### Scenario: Superseded connect result is ignored

- **WHEN** a server is edited again while an earlier connection attempt is
  still outstanding, and the earlier attempt finishes last
- **THEN** the server's state matches the later edit, not the late result

#### Scenario: Disabling while connecting stays disabled

- **WHEN** the operator disables a server while its connection attempt is in
  flight
- **THEN** the server reports `disabled` and the late result does not revive it

### Requirement: Right-dock MCP panel is server-centred

The application SHALL provide an MCP panel in the right dock whose main list is
servers, showing per server its connection state, mode, tool count, lease
holders, and reverse-selected templates, updated live. A context menu on a
server row SHALL offer granting or revoking a lease for a chosen session and
reconnecting, and a context menu on the panel's blank area (including the
empty state) SHALL open the MCP settings panel; accepted actions SHALL take
effect without restarting.

#### Scenario: Panel lists servers with live state

- **WHEN** the MCP panel is open and a server connects or drops
- **THEN** its row updates without reopening the panel

#### Scenario: Right-click grants a lease to a session

- **WHEN** the operator grants an exclusive server to a session from the
  server row's context menu
- **THEN** the row shows the new holder and the session's next call succeeds

#### Scenario: Blank area opens the MCP settings panel

- **WHEN** the operator right-clicks the panel's blank area or empty state and
  picks the settings entry
- **THEN** the MCP settings panel opens as a center tab and selecting the entry
  again focuses that same tab instead of opening a second one

### Requirement: Built-in pi MCP support is disabled

Every agent session this application launches SHALL disable pi's built-in MCP
support, so no native MCP server connects and no native MCP tool reaches the
model, and the subsystem SHALL leave any user-level or project-level
`.pi/mcp.json` files untouched.

#### Scenario: Every launch disables native MCP

- **WHEN** any session starts, whatever its template
- **THEN** its launch arguments include `--no-mcp`

#### Scenario: Native configuration has no effect

- **WHEN** a workspace or user directory carries a `.pi/mcp.json` and a
  session starts
- **THEN** no tools from those configurations appear and the files are
  unchanged
