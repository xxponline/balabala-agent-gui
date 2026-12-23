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

### Requirement: Right-dock MCP panel is server-centred

The application SHALL provide an MCP panel in the right dock whose main list is
servers, showing per server its connection state, mode, tool count, lease
holders, and reverse-selected templates, updated live. A context menu on a
server row SHALL offer toggling its selected templates, granting or revoking a
lease for a chosen session, and reconnecting, and accepted actions SHALL take
effect without restarting.

#### Scenario: Panel lists servers with live state

- **WHEN** the MCP panel is open and a server connects or drops
- **THEN** its row updates without reopening the panel

#### Scenario: Right-click grants a lease to a session

- **WHEN** the operator grants an exclusive server to a session from the
  server row's context menu
- **THEN** the row shows the new holder and the session's next call succeeds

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
