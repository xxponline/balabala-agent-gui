# Proposal

## Why

The workbench has no C++ support: opened `.cpp`/`.h` files render as
plain text and neither the user nor the agent can look up symbols or see
diagnostics in C++ sources carried by solutions/projects. The
`lua-language-service` change established the indexing-shell shape (bus
contract, backend-neutral types, background analysis, debug-view
validation) and the `lua-language-service-bus` change migrated it onto
the bus; a C++ service should land directly in that matured form. Unlike
Lua, the clangd backend is an external process speaking LSP over stdio,
so the genuinely new work is an LSP client + process supervisor — plus a
user-configurable clangd installation, which is the first real consumer
of the `service-config` mechanism.

## What Changes

- New standalone crate `crates/cpp-language-service`: a thin shell over
  **clangd** (system-installed or user-configured directory) exposing a
  bus contract aligned with the lua service:
  - `cpp.set_roots` (ask) — full-replace workspace root injection;
    resolves the clangd binary, spawns the process, performs the LSP
    initialize handshake; failure replies `Err` (surfaces as a notice)
  - `cpp.search` (ask) — symbol search via clangd's `workspace/symbol`,
    reply echoes the query so stale replies are discarded
  - `cpp.watch` / `cpp.index_changed` (tell) — subscription handshake
    and snapshot push (index status + accumulated diagnostics), riding
    the existing throttle discipline (phase flip pushes, ≥1s progress)
  - `cpp.set_clangd_path` (ask) — persist the clangd directory into the
    service's own workspace config file (`.balabala.clangd.json`, per
    `service-config`), validated before write; accepted → apply (respawn
    clangd), rejected → failure notice
- **clangd binary resolution with visible fallback**: configured
  directory wins if it yields an executable; otherwise fall back to
  `clangd` on PATH; only total failure yields `Failed` status. Fallback
  is never silent — the status snapshot carries a hint the config panel
  displays ("configured path missed, fell back to PATH").
- New config panel (registered via `service-config`'s registry, opened
  from View > Settings…): shows the configured clangd directory, the
  edit field, and the current resolution state/fallback hint.
- New debug section `cpp-index` (debug builds only): root injection
  control, index status, live symbol search box, diagnostics table —
  the lua-index section's mirror, validating the chain end to end.
- GUI wiring in `src/service_layer.rs`: `cpp_id`, snapshot/search
  mirrors, pending ask ledgers, watch handshake after `Available` —
  the lua wiring's template.

Out of scope: hover, go-to-definition, code completion (lua v1 parity
only), `compile_commands.json` discovery (documented non-goal: clangd
falls back to default flags), a `.cpp`/`.h` viewer handler in center
tabs, solution-service root injection (manual injection first, same as
lua), and going on kameo-shaped changes beyond the standard contract
above.

## Capabilities

### New Capabilities

- `cpp-language-service`: the C++ indexing shell — clangd process
  lifecycle under root injection, configured-vs-system binary resolution
  with visible fallback, symbol search, workspace diagnostics snapshot
  push, backend-neutral public contract types, and the clangd path
  configuration ask.

### Modified Capabilities

- `debug-console`: new requirements for the `cpp-index` debug section —
  root injection control, index state display, live symbol search, and
  diagnostics table, mirroring the lua-index section contract.

## Impact

- New crate `crates/cpp-language-service` (workspace member via
  `crates/*` glob) + root `Cargo.toml` path dependency; first external
  LSP client code in the repo (JSON-RPC framing over stdio, `lsp-types`
  already in the lockfile via gpui)
- New third-party dependency: none expected beyond what the lockfile
  already carries (serde_json + std threads for the client loop; tokio
  already in workspace) — to be confirmed at design time
- Main crate: `src/service_layer.rs` gains cpp mirrors/ledgers;
  `src/debug/mod.rs::register_builtin()` gains the section adapter;
  the `service-config` registry gains the clangd panel (depends on
  change `service-config` landing first)
- No changes to service-manager / service-routing / contracts: the
  contract rides the existing envelope pattern
- Requires a machine with clangd for end-to-end validation; CI/tests
  cover resolution failure paths without clangd present
