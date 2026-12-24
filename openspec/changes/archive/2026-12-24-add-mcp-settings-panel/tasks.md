# Tasks

## 1. Core contract

- [x] 1.1 Move `TransportConfig` from `crates/mcp-subsystem/src/config.rs` into
  `crates/core/src/contract/mcp.rs` as `McpTransportConfig` (same `tag = "type"`
  kebab-case shape and same defaults), and have `config.rs` use it. Verify:
  `cargo test -p mcp-subsystem config` passes, including the doc-example parse
  test and the transports round-trip test, proving the JSON shape is unchanged.
- [x] 1.2 Add `McpServerDraft { id, name, mode, enabled, transport, templates }`,
  `ProbeReport { tool_count }` and `ServerState::Connecting` (label
  `connecting`) to the contract. Verify: contract unit tests cover the draft
  round-trip, the probe report, and a snapshot serialized with a connecting
  server.
- [x] 1.3 Add `save_server`, `remove_server`, `probe_transport` to
  `McpServicePort` and `McpVm` as ask-shaped (`PortFuture<Result<…, String>>`).
  Verify: `cargo test -p core` passes (including the contract purity gates in
  `gates.rs`), and `cargo check -p mcp-subsystem` fails only where the service
  and VM have not implemented the new methods yet.

## 2. MCP service

- [x] 2.1 Make connecting asynchronous: per-server `connect_gen`, state
  `Connecting` + cleared adapter/tools + publish, connect work
  (`create_adapter` + `list_tools`) in `spawn_blocking` on the blocking pool,
  result told back to the actor, applied only when the server still exists, is
  not disabled, and the generation matches. Keep `skip_connect` short-circuiting
  to `Connected` synchronously. Verify: service tests cover (a) connecting →
  connected/failed transition, (b) a superseded earlier result being ignored,
  (c) disabling while connecting staying disabled.
- [x] 2.2 Refuse calls while a server is connecting with a connecting error and
  without contacting the adapter. Verify: a service test asserts the refused
  result text and that the fake adapter's call count stays zero.
- [x] 2.3 Add a `#[cfg(test)]` adapter-factory seam to `McpService` so tests can
  inject fake transports (including one that blocks). Verify: the seam is used
  by the new connect/probe tests and the existing `skip_connect` tests still
  pass.
- [x] 2.4 Implement `save_server`: validate (id shape and uniqueness against
  other servers, non-empty name, per-transport required fields), persist before
  mutating state, insert or replace the runtime by id, connect per 2.1,
  publish; return persistence/validation errors to the caller. Editing keeps the
  server's leases and switching transport drops the old adapter and tools.
  Verify: service tests for add, edit-keeps-lease, edit-switches-transport, and
  invalid/duplicate id leaving both the file and the in-memory list untouched.
- [x] 2.5 Implement `remove_server`: drop the runtime (leases go with it),
  persist, publish. Verify: service test asserts the server is gone from the
  snapshot and the file, and that its lease holders are cleared.
- [x] 2.6 Implement `probe_transport`: run the adapter factory + `list_tools` on
  the blocking pool and answer the caller's oneshot; never touch servers,
  `connect_gen`, leases, or the config file. Verify: service tests assert the
  report on success, the reason on failure, and that the snapshot and config
  file are byte-identical before and after a probe; a blocking fake transport
  shows the actor still serves another message while the probe is in flight.
- [x] 2.7 Forward the three ask commands from `McpDomain` to `self.port()`.
  Verify: `crates/mcp-subsystem/src/vm/mod.rs` tests drive save/remove/probe
  through the domain against a real actor and observe the snapshot change and
  a probe report.

## 3. Settings panel view

- [x] 3.1 Create `crates/mcp-subsystem/src/view/settings.rs` with
  `McpSettingsView` holding only `Arc<dyn McpVm>`: server list from the snapshot
  with selection, plus the 1 s version-poll notify task. Verify: a headless
  gpui test renders the server list from a fake VM and reflects a snapshot
  update after the poll runs.
- [x] 3.2 Build the server form: `id` (editable only for a new server), `name`,
  `mode` toggle, `enabled` toggle, transport selector (`stdio` /
  `streamable-http` / `blender-lab`) whose field group follows the selection
  (stdio command/args/env/cwd, streamable-http url/headers, blender-lab
  host/port), with `env`/`headers` parsed as `KEY=VALUE` lines. Verify: view
  tests assert the field group swaps with the transport selection and that a
  malformed `KEY=VALUE` line produces an inline error.
- [x] 3.3 Add inline prechecks and the save path: id shape/`__`, duplicate id
  from the snapshot, required fields per transport; submit through
  `save_server` and render its `Err` text in the same inline slot. Verify: view
  tests for each rejection with no `save_server` call issued, and one test where
  the fake VM returns `Err` and the text is rendered.
- [x] 3.4 Add template ticking (checkbox per template choice) calling
  `set_templates`. Verify: view test asserts the forwarded call carries the
  toggled id list.
- [x] 3.5 Add add-server and delete-server flows, with delete using an inline
  two-step confirm (Delete → confirm/cancel). Verify: view tests assert
  `save_server` on add, `remove_server` only after the confirm step, and that
  cancel issues nothing.
- [x] 3.6 Add Connect Check: probe the form's transport draft, keep an
  in-flight flag and a probe sequence so a stale result is dropped, render
  `connected · N tools` or the failure reason. Verify: view test with a fake VM
  resolving an older probe after a newer one, asserting the newer report stays.

## 4. Wiring and documentation

- [x] 4.1 Register the panel at assembly time in `src/app.rs`
  (`settings::register(ConfigPanel { id: "mcp", title: "MCP", factory: … })`,
  injecting `handles.mcp`). Verify: a bin-side test finds `mcp` in
  `settings::sections()` and dispatching `OpenConfigPanel { id: "mcp" }` opens
  the MCP settings center tab.
- [x] 4.2 Right-dock `McpPanel`: inject `Arc<dyn TabsPort>` (thread through
  `crates/mcp-subsystem/src/assembly.rs` and the shell build), add an
  `MCP Settings…` item to the blank-area and empty-state context menus that
  opens `PanelKind::ConfigPanel` key `"mcp"`, and drop the template items from
  the server-row menu (leaving grant/revoke lease + Reconnect). Verify:
  `crates/mcp-subsystem/src/view/mod.rs` tests assert the blank-area menu
  action opens the tab and that the row menu no longer contains template
  entries; the bin-side MCP panel test still passes.
- [x] 4.3 Document the settings panel, connect check and `connecting` state in
  `Docs/mcp-subsystem.md`. Verify: `cargo test -p mcp-subsystem` still passes
  the doc-example config test and the documented flow matches what the panel
  renders.

## 5. Integration

- [x] 5.1 Run `cargo fmt --check`, `cargo test -p core`,
  `cargo test -p mcp-subsystem`, and `cargo test --bin balabala-agent-gui`
  (settings panel and MCP panel tests). Verify: all pass.
- [x] 5.2 Walk the spec scenarios of `specs/mcp/spec.md` against the panel and
  service tests, adding any missing case. Verify: every WHEN/THEN in the delta
  names a test or a rendered behavior covered by one.

## Workflow follow-up

- Archive the change once review requirements are satisfied.
