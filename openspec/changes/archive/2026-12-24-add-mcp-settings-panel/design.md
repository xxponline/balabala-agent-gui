# Design

## Context

See `proposal.md` — Why. Current state that shapes the approach:

- `mcp-subsystem::config::TransportConfig` (tagged `type`, kebab-case) is the
  only place the transport vocabulary lives; the core contract
  (`crates/core/src/contract/mcp.rs`) only knows `McpTransportKind` (a bare
  three-value tag) and `McpServerView` (a display projection).
- `McpService` is the single writer of `.balabala.mcp.json`; its commands are
  all tell-shaped (`SetTemplates`/`SetEnabled`/`Grant`/`Revoke`/`Reconnect`)
  and `connect()` runs `create_adapter` + `list_tools()` **synchronously inside
  the actor handler** (default `connect_timeout_s = 10`).
- `McpVm` (what the panel holds) is all tell-shaped; `Effect::Notice` exists
  but nothing in `src/` pumps MCP effects, so command failures are invisible to
  the operator.
- Center settings panels already have a release-level registry
  (`view::settings::register`, `PanelKind::ConfigPanel` with the panel id as
  the tab key). `Agent Templates` is the direct sibling precedent: a
  subsystem-owned view holding one narrow `Arc<dyn …Vm>` port.
- Views open center tabs through `TabsPort::open_tab_in(kind, key, &mut call)`;
  `ConfigPanelFactory` resolves the entity from `panel_by_id(&key)`.
- Precedent for "blocking work off the actor thread, result told back": the
  asset service's `spawn_blocking` + `prepared.actor_ref().clone()` enumerate
  path.

## Goals / Non-Goals

**Goals:**

- One editing surface for MCP servers, reachable from both the View menu and
  the MCP panel, with inline validation and no path where a panel touches the
  config file.
- Connect work (both the connect-on-save path and the draft probe) never blocks
  the MCP actor, so lease actions, reconnect and tool-call gating stay
  responsive regardless of a hung upstream.
- A late connect result can never overwrite a newer edit or revive a disabled
  or removed server.

**Non-Goals:**

- No new `PanelKind`, no new panel factory registration, no menu-building
  change (the settings registry already produces the View > Settings… entry).
- No change to templates (`agent-templates` spec stays: templates carry no MCP
  fields) and no change to the lease/gate model.
- No adapter plugin registry: the "protocol adapter" IS the transport
  (`stdio` / `streamable-http` / `blender-lab`).
- No server reordering / per-server timeouts UI beyond what
  `TransportConfig::BlenderLab` already carries; advanced fields (`env`,
  `headers`, `cwd`, timeouts) are edited as plain text lines but keep their
  config defaults when left blank.

## Decisions

### D1 — The settings panel is a registered `ConfigPanel`, not a new panel kind

`McpSettingsView` lives in `crates/mcp-subsystem/src/view/settings.rs`, is
constructed from `Arc<dyn McpVm>` only, and is registered in `src/app.rs`
alongside `agent.templates` (`id: "mcp"`, `title: "MCP"`). The right-dock
panel's blank-area menu item calls
`TabsPort::open_tab_in(PanelKind::ConfigPanel, "mcp".into(), &mut call)`.

Alternatives: (a) new `PanelKind::McpSettings` + `PanelFactory` + menu entry —
duplicates the registry/dedup/menu machinery and adds a kind for no behavior
gain; (b) a modal dialog inside the right-dock panel — too narrow a surface
for a server list + multi-field form, and would need the dialog domain's
single global slot for a domain-local form.

### D2 — `McpTransportConfig` moves into the core contract

The draft must cross the contract boundary, so the config enum moves to
`contract/mcp.rs` as `McpTransportConfig` (same serde shape, same defaults);
`mcp-subsystem::config` re-exports/uses it. `McpServerDraft { id, name, mode,
enabled, transport, templates }` and `ProbeReport { tool_count }` are added
next to it. `McpServerView` also gains `transport_config` (the full transport
config already owned by the service), so the settings panel can prefill the
edit form from the snapshot without reading the config file.

Alternatives: carrying `serde_json::Value` in the draft — the service and the
panel would each validate different shapes and the contract would lose the
type; keeping a second transport type in the contract — two sources of truth
that drift. Moving one type is the cheaper half of that trade.

### D3 — Three ask-shaped commands on `McpVm` (first VM ask in the repo)

`save_server`, `remove_server`, `probe_transport` return
`PortFuture<Result<…, String>>` on both `McpServicePort` and `McpVm`;
`McpDomain` forwards to `self.port()` (it already owns the adapter). Rationale:
the panel must show a per-action result (probe report, save error) tied to the
form that issued it. Alternatives: (a) tell + `take_effects` — no pump exists
for MCP effects and an unaddressed queue cannot feed one form; (b) stuffing
probe results into `McpSnapshot` — pollutes a broadcast snapshot with
form-local transient data. The `McpVm` trait stays otherwise all-tell.

### D4 — Connections are asynchronous: `ServerState::Connecting` + `connect_gen`

Add `ServerState::Connecting`; `connect()` becomes two steps:

1. In the actor handler: bump `connect_gen` for that server, set state
   `Connecting` + `adapter = None` + clear tools, `publish()`, then
   `spawn_blocking(move || create_adapter(&transport)?.list_tools())` which
   tells `ConnectResult { id, gen, outcome }` back to the actor (asset
   enumerate precedent).
2. On `ConnectResult`: ignore unless the server still exists, its generation
   equals the carried `gen`, and it is not `Disabled`; otherwise store
   `(adapter, tools)` → `Connected`, or the reason → `Failed { reason }`, then
   `publish()`.

`skip_connect: bool` (the existing test seam) short-circuits step 1 to
`Connected` synchronously so pure state-machine tests stay deterministic.
`prepare_call`'s `not connected` branch names `connecting` when the state is
`Connecting`.

Alternatives: leave connect inline (rejected — a hung URL stalls the whole
service for `connect_timeout_s`); a separate "connecting" flag outside the
state enum (weaker: the panel and the gate both read `ServerState`, one source
is simpler).

### D5 — The draft probe reuses the blocking connect path but not the state machine

`probe_transport(transport)` spawns the same `spawn_blocking(create_adapter +
list_tools)` and answers the caller's oneshot directly. It never touches
`servers`, `connect_gen`, leases, or the config file, and it is not gated by
`skip_connect` (tests inject a fake adapter factory seam instead). The panel
keeps a probe sequence number so a result for an older draft is dropped.

### D6 — Save/remove semantics in the service

- `save_server(draft)`: validate (`id.is_valid()`, unique among *other*
  servers, name non-empty, transport required fields — the same rules as
  `config::validate`) → insert new runtime or update the existing one by id
  (keeping its leases; replacing the transport drops the old adapter/tools) →
  `persist()` → connect (D4) → `publish()`. A persistence error is returned to
  the caller and leaves the in-memory list unchanged (persist before mutating
  state).
- `remove_server(id)`: drop the runtime (its leases die with it) →
  `persist()` → `publish()`.
- `set_templates` stays as-is; the settings panel calls it for the template
  ticks (or passes them in the draft — the draft carries `templates` so a new
  server can be saved complete in one command; an edit's ticks still go through
  `set_templates` to avoid a draft-vs-live race).

Alternatives: separate `add_server` + `update_server` — two commands for one
form, and the panel would have to decide which to call.

### D7 — Validation is pre-checked in the panel, re-checked in the service

The panel runs the same cheap checks (id shape/`__`, duplicate id from the
snapshot, required fields per transport) and shows inline messages; the
service re-validates and its `Err` lands in the same inline slot, so a stale
snapshot cannot let an invalid server into the file. This is the only error
path the operator sees, since no effect pump exists for this domain.

### D8 — Identity is immutable; template ticking moves to the settings panel

`id` is editable only while creating (same rule as the solution form's
read-only name in edit mode). The right-dock row menu loses its template
items and keeps grant/revoke lease + Reconnect; the settings panel owns
ticking. Reconnect in the right-dock row menu keeps working because it is a
live-monitoring action, not configuration.

### D9 — Delete confirms inline inside the panel

Two-step button state (Delete → "confirm delete" / Cancel) instead of the
global dialog slot: deleting a server is a panel-local destructive action and
the dialog domain has a single app-wide slot.

### D10 — The panel refreshes like `AgentTemplatesView`

A 1 s version-poll notify task (`cx.spawn` + `vm.version()`), plus
`cx.spawn` for each awaited `save_server`/`probe_transport`. Emitting repo
snapshots from the actor thread into a gpui entity (via `McpVm::watch`) would
cross threads; the poll keeps entity access on the foreground.

## Risks / Trade-offs

- [Late connect result overwrites newer config] → D4 generation guard, plus
  the disabled/removed check; covered by spec scenarios and service tests.
- [A probe that never answers pins a blocking-pool thread] → same timeout
  semantics as a real connect (`connect_timeout_s`); probe is not serialized
  behind a lock and holds no actor state.
- [Moving `TransportConfig` into core touches `config.rs` + its doc test] →
  the serde shape is unchanged, so the documented example in
  `Docs/mcp-subsystem.md` must still parse (existing doc test guards it).
- [Advanced fields as text lines (`env`/`headers`) lose typing] → parsed to
  `KEY=VALUE` per line, blank means "use the config default"; malformed lines
  are an inline error, never a silent drop.
- [`McpVm` gains ask-shaped methods — a new pattern for VM traits] →
  documented in the contract; only these three methods, everything else stays
  tell + poll.

## Migration Plan

No data migration: `.balabala.mcp.json` keeps its envelope, version, and
per-transport JSON shape (the moved type serializes identically; the existing
doc-example parse test and config round-trip tests pin this). Existing
hand-written configs load unchanged, and every server they declare becomes
editable in the new panel. Rollback = revert the change: the config file
written by the new panel is byte-compatible with the old loader.

## Open Questions

None blocking.
