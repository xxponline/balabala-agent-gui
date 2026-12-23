# Tasks

## 1. Core contract and workspace config

- [x] 1.1 Add `crates/core/src/contract/mcp.rs` with the shared vocabulary (`ServerId`, `McpMode`, `McpTransport`, `ServerView`, `LeaseView`, `McpSnapshot`, typed commands, `McpServicePort`, `McpVm`, `MCP_SERVICE_KEY`, `MCP_VM_KEY`) and re-export it from `contract/mod.rs`; verify `cargo test -p core` passes and the contract file stays free of kameo/pi-shell types per `crates/core/src/gates.rs`
- [x] 1.2 Add `PanelKind::Mcp` with its label and translation entries in `crates/core/src/vocab/panel.rs` and `crates/core/src/skeleton/panel.rs`; verify the existing panel-kind exhaustive matches compile and `cargo test -p core` passes
- [x] 1.3 Add `crates/mcp-subsystem/src/config.rs` for `.balabala.mcp.json` on top of `app_core::config` (server list, tagged transports, mode, `templates`, `enabled`) with absent/corrupt/unknown-version resolving empty; verify unit tests cover load/save round-trip, corrupt file, unknown version and duplicate-id rejection

## 2. Bridge prefix and native MCP off

- [x] 2.1 Bump the `pi-shell-rs` pin to a rev where `sanitize_manifest` accepts `mcp__`-prefixed specs (upstream patch), keeping the rest of the bridge behaviour unchanged; verify `cargo test -p agent-subsystem bridge_injection` and the workspace build pass on the new rev
- [x] 2.2 Keep non-MCP injected tools off the `mcp__` prefix in host code (`filter_injected_tools` / manifest assembly) and add tests that reject `ask_user`-style names carrying `mcp__` while accepting MCP-contributed `mcp__<server>__<tool>` names; verify the tests fail against a hand-made `mcp__` injected tool and pass for MCP names
- [x] 2.3 Append `--no-mcp` unconditionally in `rpc_io.rs::launch_tail`; verify a `bridge_injection` test asserts `--no-mcp` is present for both trusted and untrusted templates and alongside `--no-builtin-tools`

## 3. Transport adapters

- [x] 3.1 Define the adapter port (`list_tools` / `call_tool`) in `crates/mcp-subsystem/src/adapter/` and implement the `stdio` adapter (child process, MCP JSON-RPC initialize → tools/list → tools/call, child reaped on drop); verify against a fake stdio MCP server script in tests (list + call + shutdown)
- [x] 3.2 Implement the `streamable-http` adapter (JSON-RPC POST with protocol/session headers); verify against a local test HTTP listener serving initialize, tools/list and tools/call, plus a non-2xx failure case
- [x] 3.3 Implement the `blender-lab` adapter (TCP, JSON + `\0` framing, `type: "execute"`, `strict_json: false`) exposing `execute_code`, `get_scene_info`, `list_objects`, `get_object_info`; verify against a fake TCP listener test covering a success response, an error response, and a closed-port connect failure
- [x] 3.4 Document the adapter set and each transport's config fields in `Docs/mcp-subsystem.md`; verify the documented config examples parse through the section 1 config loader in a test

## 4. MCP service: connections, leases and the gate

- [x] 4.1 Implement the `McpService` kameo actor: load workspace config on bind, connect enabled servers, cache their tool lists, publish a snapshot, expose reconnect and set-templates/set-enabled commands; verify actor tests with fake adapters cover connect success, single-server failure isolation, reconnect, and config persistence on template edits
- [x] 4.2 Implement the lease table in the service (`shared` auto-grant on attach for reverse-selected templates; `exclusive` single holder, unleased by default, grant transfers, detach releases) and expose attach/detach/call on `McpServicePort`; verify unit tests cover shared default, exclusive unleased, transfer, release on detach and fail-closed on an unknown session
- [x] 4.3 Implement the call-time gate and tool-spec export: attach returns `ToolSpec`s named `mcp__<server>__<tool>` for reverse-selected servers regardless of lease; `call` checks the lease before contacting the adapter and returns an `is_error` result naming "no lease / ask the user" or "revoked"; verify tests assert a refused call never invokes the fake adapter and an in-flight call still completes after a revoke
- [x] 4.4 Add `crates/mcp-subsystem/src/assembly.rs` participants (`mcp.actor`, `mcp.service`, `mcp.vm`, `mcp.panel` later) with `export_plugin!` registration in `lib.rs`, ensuring `McpService` requires only the crash reporter; verify `cargo test -p mcp-subsystem` and the workspace skeleton assembly test pass with no dependency cycle

## 5. Agent and bin wiring

- [x] 5.1 Add `mcp_tools: Vec<String>` to `LaunchRecipe` (empty default) and merge it into the `--tools` allowlist in `launch_tail` after injected tools, keeping `--no-builtin-tools` only when the merged list is empty; verify `bridge_injection` tests for all-off-plus-MCP and normal-plus-MCP launch args
- [x] 5.2 Wire session creation: `AgentService` asks `McpServicePort` to attach the session with its template id, fills `mcp_tools`, and on close calls detach; verify service tests with a stub MCP port assert attach receives the template id, `mcp_tools` reaches the recipe, and detach runs on close
- [x] 5.3 Route calls in `spawn_pi_session` (`src/vm/mod.rs`): merge MCP specs into the bridge candidates and make the executor dispatch `mcp__` names to the MCP port with the session id while all other names keep the existing `ask_tool` executor; verify executor tests cover an MCP call routed and a non-MCP call unaffected

## 6. MCP panel

- [x] 6.1 Implement `McpVM` / `McpDomain` with the server-centred snapshot (connection state, mode, tool count, lease holders, ticked template names) and commands (`set_templates`, `grant`, `revoke`, `reconnect`, `set_enabled`); verify VM tests cover snapshot updates on service events and each command's forwarding
- [x] 6.2 Implement the right-dock `McpPanel` view (third tab) with the server list and the server-row context menu (template checklist, grant/revoke per session, reconnect) wired to `McpDomain`; verify headless panel tests cover rendering rows from a snapshot, live row update, and a context-menu grant issuing the command
- [x] 6.3 Register the panel in the right dock (`PanelKind::Mcp`, `Slot::Right`, tab and menu wiring in `src/app.rs`/`src/view/shell/mod.rs`); verify the right-dock integration test sees three tabs with the MCP tab selectable

## 7. Integration verification

- [x] 7.1 Write an end-to-end test with the fake pi bin, a fake stdio MCP server and a fake blender-lab listener: create a session from a reverse-selected template, assert `--no-mcp` and `mcp__` allowlist entries reach argv, the shared server's call succeeds, the exclusive server's call is refused until granted, and granting transfers the lease; verify the test passes
- [x] 7.2 Update `Docs/pending-decisions.md` (close the "Agent 模板的按会话 MCP 注入" item, pointing at this change) and verify `Docs/mcp-subsystem.md` matches the shipped config shape and panel actions
