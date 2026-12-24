# Proposal

## Why

MCP servers today can only be created by hand-editing the workspace file
`.balabala.mcp.json`: the right-dock MCP panel is a monitor and lease console
(read-only apart from template ticks and lease actions), so there is no way to
add a server, change its URL/command, switch its transport, toggle `enabled`,
or try a connection before saving. On top of that, every connect attempt runs
synchronously on the MCP service actor thread with a 10 s default timeout, so
one unreachable URL freezes the whole MCP service (including the tool-call
gate) for up to ten seconds.

## What Changes

- New center-dock **MCP settings panel** registered in the release-level
  configuration-panel registry (`id: "mcp"`, title `MCP`), reachable from
  View > Settings… like the other settings panels, and from the right-dock MCP
  panel's blank-area context menu (`MCP Settings…`).
- The panel edits the whole server list: add / delete a server; edit `name`,
  `mode`, `enabled`, the transport (protocol adapter: `stdio` /
  `streamable-http` / `blender-lab` with that transport's fields) and the
  reverse-selected agent templates; `id` is editable only while creating.
- **Connect Check**: probe a transport draft from the form (not persisted, no
  state, lease, or config change) and show `connected · N tools` or the
  failure reason.
- Contract: transport configuration moves into the core MCP contract as
  `McpTransportConfig`; new `McpServerDraft` and `ProbeReport` values; three
  request/response commands (`save_server`, `remove_server`,
  `probe_transport`) on `McpServicePort` and `McpVm`.
- Service: connecting becomes asynchronous (new `ServerState::Connecting`,
  connect work on the blocking pool, per-server generation guard so a late
  result cannot overwrite a newer edit); add/edit/delete persist through the
  service and republish.
- Right-dock MCP panel: server-row context menu narrows to grant/revoke lease
  and Reconnect; template ticking moves to the settings panel; its blank area
  (including the empty state) gains an `MCP Settings…` menu item.

## Capabilities

### New Capabilities

(none — this change extends the existing `mcp` capability)

### Modified Capabilities

- `mcp`: adds the server editing surface (settings panel, add/delete,
  transport/adapter editing, template ticking, draft connect check) and
  changes how connections report state (`connecting` before the outcome is
  known); narrows the right-dock panel's context menu to leases and reconnect.

## Impact

- `crates/core/src/contract/mcp.rs`: `McpTransportConfig`, `McpServerDraft`,
  `ProbeReport`, `ServerState::Connecting`, new ask-shaped commands on
  `McpServicePort` and `McpVm`.
- `crates/mcp-subsystem`: `config.rs` (uses the contract transport type),
  `service/mod.rs` (async connect + generation guard, save/remove/probe
  messages), `vm/mod.rs` (three ask forwards), new
  `view/settings.rs` (`McpSettingsView`), `view/mod.rs` (right-dock menu
  changes).
- `src/app.rs`: registers the `mcp` settings panel at assembly time.
- No change to `service-config` or `center-tabs` requirements — the panel uses
  the existing registry and center-tab ledger.
