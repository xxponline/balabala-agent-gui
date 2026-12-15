# Proposal

## Why

The application has no home for app-global (workspace-independent) settings:
the only one that exists today — the theme preference — lives directly in the
View menu, and there is no place to add the next one. The first setting that
is genuinely needed is the **pi agent binary path**: today it can only be
influenced through the `PI_BIN` environment variable, which ordinary users do
not set, so a machine without `pi` on PATH has no way to point the GUI at an
installation.

## What Changes

- New app-global settings storage: `<ProjectDirs>/settings.json`, versioned
  like the existing `theme_preference.json` / `workspace_history.json`
  files; missing, unreadable, or unknown-version files fall back to defaults
  and never block startup.
- New **General** settings panel, opened as a center tab through the
  existing configuration-panel registry (View > Settings… > General),
  available from the main window only.
- First setting in the panel: the **pi agent path**, with a text field, a
  native file picker, and save-time validation (exists + is a file).
- Binary resolution order for spawning sessions becomes: configured path
  (when non-empty) > `PI_BIN` env var > `pi_shell_rs::rpc::resolve_binary()`
  fallback. A configured path that is invalid **fails the spawn visibly**
  (notice naming the path, no silent fallback) instead of being ignored.
- The setting applies to sessions created after the change; running `pi`
  processes are untouched.
- `service-config` wording admits a non-service, app-global panel in the
  registry and scopes the bus-ask requirement to service/workspace settings
  (the General panel persists at the app edge, not over the bus).

## Capabilities

### New Capabilities

- `global-settings`: app-global (non-workspace) settings — where they are
  stored and how that file behaves, the General settings panel, and
  resolution of the pi agent binary path including precedence and failure
  semantics.

### Modified Capabilities

- `service-config`: the configuration-panel registry is no longer
  exclusively for panels backed by a workspace service — an app-global
  panel registers through it too; the requirement that a configuration
  panel submits changes as a bus ask is scoped to panels that change a
  service's workspace settings.

## Impact

- **Code**: `src/view/settings/` (new General panel view + registry
  registration in `TerminalApp::new` alongside the clangd panel),
  new `src/host/settings_file.rs` (IO half) + `src/vm/settings.rs` (state),
  following the host/vm split already used by theme preference; the session
  factory in `src/vm/mod.rs` reads the configured path at spawn time and
  passes it to `RpcSessionIo::spawn_with_bridge_and_bin` (existing entry
  point, currently test-only); `src/host/dialogs.rs` gains a gated
  `pick_file` next to `pick_folder`.
- **Specs**: new `specs/global-settings/spec.md`; delta on
  `specs/service-config/spec.md`. `app-menu-bar`, `theming`, `agent-shell`,
  `center-tabs`, `test-hermeticity` unchanged — the menu already lists
  whatever is registered, the theme preference file is not migrated, the
  failed-create notice path already exists, and the file picker goes through
  the existing rfd gate.
- **Dependencies**: none added (`rfd` and `directories` already in use).
