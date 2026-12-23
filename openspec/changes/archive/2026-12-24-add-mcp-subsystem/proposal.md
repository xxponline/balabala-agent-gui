# Proposal

## Why

Agent sessions today can only call pi built-in tools plus the three tools the
host injects over the tool bridge (`ask_user`, `handoff_to_implement`,
`common_missive`). There is no way to give sessions access to external
tool servers (Blender's lab MCP socket, industry-standard MCP servers, UE MCP),
and pi's own MCP support cannot serve that need: its server definitions are
read only from `~/.pi/agent/mcp.json` and the trust-gated project
`.pi/mcp.json`, there is no per-session server definition, and it has no
notion of exclusive ownership or revocation — which stateful servers such as
Blender or UE require. The repository already carries the right injection
point (the tool bridge with per-session manifests), so MCP can be owned by a
dedicated subsystem instead.

## What Changes

- New `mcp` subsystem (`crates/mcp-subsystem`, View / VM / Service split like
  the missive and asset subsystems) that owns the whole MCP lifecycle:
  workspace configuration of multiple servers, connections, protocol
  adaptation, tool inventory and the right-dock MCP panel.
- Server configuration lives in the workspace (`.balabala.mcp.json`, the
  standard versioned service-config envelope), single-writer owned by the
  service. Each server declares its transport, its mode (`shared` or
  `exclusive`) and reverse-selects the agent templates whose sessions see its
  tools. Templates do not learn about MCP.
- Visibility and usability are two layers: a session's tool manifest contains
  the tools of every server that reverse-selected its template (fixed for the
  life of the session); whether a call is allowed is decided at call time by a
  lease table (with a gate that rejects calls without a lease).
- `shared` (stateless, reentrant) servers grant a lease to every session of a
  selected template by default; leases can be granted and revoked per session
  from the panel's server-centred context menu. `exclusive` (stateful) servers
  start with no lease; granting an exclusive server to a session transfers it
  from any current holder, and calls without a lease return an error telling
  the model that user access must be requested.
- Transports in the first cut: MCP `stdio`, MCP `streamable-http`, and a
  native `blender-lab` socket adapter (the non-MCP protocol conversion that
  the standalone bridge script currently does outside the app).
- Built-in pi MCP support is disabled on every launch (`--no-mcp`), so the
  host subsystem is the only MCP path; `mcp__<server>__<tool>` is the host's
  tool naming, requiring the pinned tool-bridge guard on that prefix to be
  relaxed.

## Capabilities

### New Capabilities

- `mcp`: the MCP subsystem's behaviour — workspace server configuration,
  transports and the Blender adapter, reverse template selection, tool
  manifest contribution, shared/exclusive leases with the call-time gate,
  the right-dock MCP panel, and disabling pi's native MCP support.

### Modified Capabilities

- `agent-templates`: the tool-allowlist requirement changes — MCP tool names
  enter the launch `--tools` list from the MCP subsystem's reverse selection,
  independent of template tool switches, and an all-off template no longer
  implies "no `mcp__` entry".
- `agent-ask`: the reserved-name requirement changes — the `mcp__` prefix is
  no longer rejected outright; it is reserved to the MCP subsystem's tools
  while other injected tools are still rejected on that prefix.

## Impact

- New crate `crates/mcp-subsystem` (contract / config / adapter / service /
  vm / view / assembly), registered in the workspace and host assembly.
- `crates/core`: new `contract/mcp.rs` vocabulary and `McpServicePort` /
  `McpVm` ports, `PanelKind::Mcp` and its label/translation entries.
- `crates/agent-subsystem`: session creation asks the MCP port for tool specs
  and default leases, session close releases leases, and the launch tail
  always carries `--no-mcp`; the bridge manifest accepts `mcp__` names coming
  from the MCP subsystem.
- `pi-shell-rs` pin bump to relax the bridge's reserved-prefix guard.
- `balabala-agent-gui` bin: `spawn_pi_session` merges MCP tool specs into the
  bridge injection and routes `mcp__` calls to the MCP executor; right-dock
  tab / menu wiring for the MCP panel.
- Workspace file `.balabala.mcp.json` (new, optional; absent = no servers).
