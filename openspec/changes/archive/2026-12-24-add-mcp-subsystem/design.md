# Design

## Context

See `proposal.md` for motivation. The constraints that shape this design, as
observed in the current tree:

- **Tool injection already exists and is host-owned.** `agent-subsystem`
  builds a per-session `ToolInjection` (`pi_shell_rs::rpc::bridge`: a list of
  `ToolSpec` plus one `ToolExecutor`) and launches pi with
  `-e pi-shell-bridge-<pid>-<n>.ts`. `ask_user`, `handoff_to_implement` and
  `common_missive` already ride this bridge. The session tool assembly point is
  `spawn_pi_session` in `src/vm/mod.rs`; the launch flags are built in
  `rpc_io.rs::launch_tail`.
- **Bridge v1 takes its manifest once at handshake** (`bridge.rs`): no tool can
  be added or removed inside a running session. The executor is a plain
  `Arc<dyn Fn(&str, Value) -> ToolExecResult>` called on its own thread, so a
  per-call gate is cheap and always in the call path.
- **Bridge v1 rejects `mcp__` names** (`sanitize_manifest` /
  `reserved_tool_name`, `bridge.rs:328-346`), reserving the prefix for pi's
  native MCP.
- **pi CLI has `--no-mcp`** ("Disable built-in MCP support: no servers connect
  and no MCP tools") and reads its native MCP config only from
  `~/.pi/agent/mcp.json` and the trust-gated `<cwd>/.pi/mcp.json`; there is no
  per-session server definition flag.
- **Workspace service config convention**: `<ws>/.balabala.<service>.json`,
  versioned envelope, single-writer owned by the service
  (`app_core::config::{path, load, save}`), used by agent templates already.
- **Subsystem shape precedent** (missive / asset): one crate carrying
  `contract` + `service` (kameo actor) + `vm` (`XDomain` handle) + `view`
  (right-dock panel), wired through `export_plugin!` + `assembly::subsystems()`
  with typed `PortKey`s in `crates/core/src/contract/`.
- **Session model**: the agent service assigns `SessionId` at create and is the
  only place that closes sessions; launch happens through the bin's session
  factory (`spawn_pi_session`).

## Goals / Non-Goals

**Goals:**

- One host-owned path for all MCP tools, with per-session declaration and a
  call-time lease gate reusing the existing tool bridge.
- Server configuration and ownership entirely in the workspace, edited through
  the MCP service only.
- A clean, cycle-free subsystem split (`mcp.actor` → `mcp.service` → agent →
  `mcp.vm` → `mcp.panel`).
- Native pi MCP switched off on every launch so there is one MCP truth.

**Non-Goals:**

- Reacting to template-selection changes or config edits inside already open
  sessions (declarations are fixed per session; only leases change live).
- MCP resources, prompts, sampling, and pi's native exposure levels
  (`codemode` / `deferred` / `tool_search`) — bridged tools are declared
  directly to the model.
- WebSocket transport or legacy HTTP+SSE (not in the official MCP transport
  set; `streamable-http` supersedes SSE).
- Automatic retry/backoff policy beyond manual reconnect in v1.
- Per-tool filters inside a selected server (a selected server exposes all of
  its tools).

## Decisions

### D1 — Host acts as MCP client; tools ride the existing tool bridge

The MCP subsystem connects to servers itself and contributes `ToolSpec`s to the
session's `ToolInjection`; calls are routed through the bridge executor into
the MCP service. pi never speaks MCP.

- *Why*: per-session declarations, leases, revocation and protocol adaptation
  are all impossible with pi's native MCP (global/project file only, no
  ownership concept, no non-MCP transport). The bridge already provides the
  exact seam and a natural call-time gate point.
- *Alternative rejected*: generating a temp `--agent-dir` with an `mcp.json`
  per session (loses user settings/auth, still no leases/gate/adapters);
  writing `<cwd>/.pi/mcp.json` (pollutes workspace, trust-gated, no isolation).
- *Accepted cost*: loses pi's native MCP exposure machinery; documented
  Non-Goal.

### D2 — Two layers: declaration by reverse-selected template, usability by lease

- **Declaration (fixed per session)**: at session creation, the agent side asks
  the MCP port for the tool specs of every enabled server whose
  `templates` list contains the session's template id. Those names enter the
  session's `ToolInjection` and its `--tools` allowlist. Bridge manifest
  handshake-once makes this layer lifecycle-bound; no mid-session updates.
- **Usability (live)**: a lease table in the MCP service decides every call.
  `shared` servers auto-grant a lease at attach; `exclusive` servers hold at
  most one lease and start unleased. The executor checks the lease before
  touching the upstream server and returns an `is_error` result naming the
  reason ("no lease — ask the user to grant access" / "lease revoked").

- *Why*: makes "no lease → tell the model to ask the user" and panel
  grant/revoke effective on open sessions without needing bridge manifest
  updates; a rejection never reaches Blender/UE.
- *Alternative rejected*: hiding unleased tools from the manifest (then the
  model can never request access, and granting needs a session restart).
- *Lease capture rule*: a call checks the lease once at start and then
  completes even if the lease is revoked mid-flight (no cancellation token
  reaches the upstream server in v1).

### D3 — Disable native MCP with `--no-mcp`; relax the bridge's `mcp__` guard

`launch_tail` unconditionally appends `--no-mcp`. Because no native MCP tool
can exist, the `mcp__` namespace is free; bump the `pi-shell-rs` pin to drop
the reserved-prefix rejection from `sanitize_manifest` (or gate it behind a
flag). Host-side validation keeps non-MCP injected tools from using `mcp__`:
agent code rejects any non-MCP tool name with that prefix before merging, so
the spec's "reserved to MCP subsystem" rule is enforced at the injection
assembly point rather than in the bridge.

- *Why*: keeps the conventional `mcp__<server>__<tool>` naming and guarantees
  one MCP truth; `--no-mcp` is a per-run flag so user/project `.pi/mcp.json`
  files are never touched.
- *Alternative rejected*: aliasing names (`mcp_bridge__...`) — avoids a pin
  bump today but diverges from pi/ecosystem naming and needs its own mapping
  everywhere.

### D4 — New crate `crates/mcp-subsystem`, same three-piece shape

Module layout: `contract` (re-export of `core::contract::mcp` + messages),
`config`, `adapter/`, `service`, `vm`, `view`, `assembly`.

- `mcp.actor` spawns `McpService` (requires only `CRASH_REPORTER_KEY` — must
  never require anything from the agent crate).
- `mcp.service` adapts the actor to `McpServicePort`.
- `mcp.vm` (`McpDomain`/`McpVM`) requires `MCP_ACTOR_KEY`, `SESSIONS_VM_KEY`
  and `AGENT_SERVICE_KEY` (session list and template names for the panel's
  context menu).
- `mcp.panel` declares `PanelKind::Mcp` in `Slot::Right` (third tab next to
  asset-overview and missives).

Dependency order is acyclic: `mcp.actor → mcp.service → agent.actor →
agent.sessions → mcp.vm → mcp.panel`. `McpServicePort` (consumed by agent at
session create/close) exposes: attach session with template id → default
leases + `Vec<ToolSpec>`; detach session → release leases; call tool with
(session id, tool name, args) → gated tool result.

- *Why*: matches missive/asset conventions (single writer service, VM handle
  for the view, contract in core) and keeps the agent crate free of MCP
  connection logic.

### D5 — Config shape (`.balabala.mcp.json`)

Envelope via `app_core::config` (`version: 1`); `value.servers[]` entries:
`id` (unique, lowercase kebab, used in tool names), `name` (display),
`mode` (`shared` | `exclusive`), `templates` (list of `TemplateId`s),
`enabled`, and a tagged `transport`:

- `{ "type": "stdio", "command": "...", "args": [...], "env": {...}, "cwd": "..." }`
- `{ "type": "streamable-http", "url": "...", "headers": {...} }`
- `{ "type": "blender-lab", "host": "127.0.0.1", "port": 9876, "connect_timeout_s": 10, "timeout_s": 600 }`

Absent/corrupt/unknown-version → empty list (existing convention). Credentials
in `env`/`headers` are stored literally in v1; the dot-prefixed file is hidden
from the asset tree. Env-var indirection is a later extension. Template ids
referencing deleted templates are tolerated and pruned on save.

### D6 — Adapters

Internal port: `list_tools()` and `call_tool(name, args)`. Implementations:

- **stdio**: spawn child, MCP JSON-RPC over stdin/stdout, `initialize` →
  `tools/list`, then `tools/call`; child reaped on server removal/app exit.
- **streamable-http**: JSON-RPC POST to the URL with session/version headers
  per the 2025-03-26 spec.
- **blender-lab**: native TCP with the lab plugin's framing (JSON + `\0`,
  `{"type":"execute","code":...,"strict_json":false}`), exposing the four
  host-defined tools from the delivered bridge script: `execute_code`,
  `get_scene_info`, `list_objects`, `get_object_info`. Tool names become
  `mcp__blender__execute_code` etc. No external bridge process.

Tool lists are fetched at connect and cached; reconnect refreshes them (open
sessions keep their old declarations per D2).

### D7 — Lease table

Per server: `shared → Set<SessionId>` (auto-filled at attach for selected
templates), `exclusive → Option<SessionId>` (starts `None`). Granting an
exclusive server to session B simply overwrites the holder (transfer), so A's
next call is refused. `detach_session` removes the session from all servers.
The gate also treats a lease held by a session the agent service reports as
closed as invalid (fail-closed double check).

### D8 — Session wiring

- `AgentService` create: after assigning `SessionId`, asks `McpServicePort`
  to attach the session with its template id and receives the MCP tool specs;
  the recipe gains an `mcp_tools: Vec<String>` field so `launch_tail` can merge
  them into `--tools` (ordering: builtins, extension, injected, MCP). When
  neither switches nor MCP produce names, keep `--no-builtin-tools`.
- `spawn_pi_session`: merges MCP specs into the candidate manifest and wraps
  the executor: names starting with `mcp__` route to the MCP service call with
  the session id; everything else keeps the existing `ask_tool` executor.
- Close: `AgentService` calls detach after the session is closed; closing
  releases leases per D7.
- Existing template switches remain untouched; templates get no MCP fields.

### D9 — Panel (right dock, server-centred)

`McpPanel` reads a versioned snapshot from `McpDomain` (server rows: name,
connection state, mode, tool count, lease holders, ticked template names) and
sends commands via VM: `set_templates(server, ids)`,
`grant(server, session)` / `revoke(server, session)`, `reconnect(server)`,
`set_enabled(server, bool)`. Context menu lives on the server row; the session
list for grant/revoke comes from the sessions projection the VM already holds.

## Risks / Trade-offs

- [Bridge manifest is fixed at handshake] → template or config edits never
  disturb open sessions; unleased exclusive tools stay declared (token cost) →
  mitigated by reverse selection being opt-in per server; upstream bridge v1.5
  `update` frames are a future path to live declaration changes.
- [Prefix guard relaxed in the bridge] → a non-MCP injected tool could sneak
  an `mcp__` name → mitigated by host-side validation at manifest assembly +
  tests covering both accepted MCP names and rejected non-MCP `mcp__` names.
- [`pi-shell-rs` pin bump] → upstream drift between revs → mitigate with a
  minimal single-purpose patch and full regression run of bridge tests.
- [stdio child lifecycle] → orphaned children on crash/config removal →
  `LaunchBridge`-style ownership in `McpService`, reap on drop/removal; crash
  reporter path restarts the service with no servers connected.
- [Secrets in workspace file] → mitigation: dot-file hidden from asset tree,
  document risk; env-var indirection deferred.
- [Blender adapter tool surface fixed] → the lab plugin is code-execution
  oriented; tool names/shape mirror the delivered bridge script so existing
  prompts keep working.

## Open Questions

- None blocking. Future follow-ups (not in this change): env-var indirection
  for credentials; bridge manifest update frames for live declaration changes;
  per-tool filters per server.
