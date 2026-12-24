# Spec Delta

## ADDED Requirements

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

## MODIFIED Requirements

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
