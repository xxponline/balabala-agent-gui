# Tasks

## 1. App-global settings storage (host/vm halves)

- [ ] 1.1 Create `src/host/settings_file.rs`: `SETTINGS_VERSION`,
      `default_path()` resolving to `<ProjectDirs>/settings.json` with the
      `cfg(test)` process-private temp discipline used by
      `theme_preference`, plus `load_at`/`save_at` where missing,
      unreadable, unparseable, and unknown-version files all yield
      defaults. Verify with unit tests in the same file covering: no file
      → defaults, invalid JSON → defaults, unknown version → defaults,
      save-then-load roundtrip of a non-default `pi_agent_path`
      (`cargo test settings_file`).
- [ ] 1.2 Create `src/vm/settings.rs`: `AppSettings` state and load
      wiring following the `ThemePrefVM` shape, loaded at startup before
      the window exists. Verify with a unit test: startup with no settings
      file yields default `pi_agent_path` (empty), and a saved value is
      loaded into the VM (`cargo test vm::settings`).
- [ ] 1.3 Wire module declarations (`src/host/mod.rs`, `src/vm/mod.rs`)
      and document both modules with `//!` headers naming the single-writer
      and test-path disciplines. Verify: `cargo build` succeeds and the
      new modules appear in rustdoc (`cargo doc --no-deps` completes).

## 2. Pi binary resolution at spawn time

- [ ] 2.1 Add a shared settings handle (`Arc<RwLock<…>>`) reachable from
      the session factory in `src/vm/mod.rs`, and resolve the binary per
      spawn in order: non-empty configured path → non-empty `PI_BIN` →
      `pi_shell_rs::rpc::resolve_binary()`, calling
      `RpcSessionIo::spawn_with_bridge_and_bin` with the result. Verify
      with unit tests for the three precedence cases, including that an
      empty configured path reproduces today's behavior byte-for-byte
      (`cargo test` on the resolution helper).
- [ ] 2.2 Implement the hard-failure path: a non-empty configured path
      that does not name an existing file makes session creation fail with
      an error string naming the invalid path (no fallback to `PI_BIN` or
      PATH). Verify with a test: factory invoked with a stale path returns
      `Err` containing the path, and the existing failed-create notice
      surfaces it with no new session row (`cargo test` on the factory
      failure path).
- [ ] 2.3 Verify late-binding: the factory reads the handle on every
      spawn, so a value changed between two spawns is picked up by the
      second. Verify with a test that mutates the shared value between two
      spawn resolutions and observes the second using the new value
      (`cargo test`).
- [ ] 2.4 Document the precedence and hard-failure rules in the
      `rpc_io`/factory module docs (why configured beats `PI_BIN`, why
      this differs from the clangd fallback precedent). Verify: doc
      comment present at the resolution site and `cargo doc --no-deps`
      completes.

## 3. General settings panel

- [ ] 3.1 Add `pick_file` to `src/host/dialogs.rs` beside `pick_folder`:
      production = native `rfd` picker, `#[cfg(not(test))]` test build
      returns `None` (= cancel). Verify: `cargo test --test
      native_dialog_guards` still passes (rfd confined to the gate
      module) and a test build of the gate returns `None`.
- [ ] 3.2 Create the General panel view under `src/view/settings/`: a
      path text field, a Browse affordance (3.1), and save-time validation
      — existing file → persist immediately, otherwise inline error naming
      the path and the stored value unchanged. Verify with panel tests in
      the existing `panel_tests` style: invalid save leaves the loaded
      value intact and shows the error; valid save persists and is visible
      after reload; Browse cancel leaves the field untouched (`cargo test
      settings`).
- [ ] 3.3 Register the General panel in `TerminalApp::new` beside the
      clangd registration (before menu build, same ordering rule), with
      title `General` and a stable id (e.g. `app.general`). Verify with a
      menu test: View > Settings… lists `General` in registration order,
      and the existing open/dedup tests cover opening it as a center tab
      after the console and focusing it when already open (`cargo test
      menu`).

## 4. Integration checks

- [ ] 4.1 Run the full suite and confirm no regressions across the
      touched surfaces (`cargo test`), including `test-hermeticity`
      guards and the existing settings/menu/panel tests.
- [ ] 4.2 Validate the change artifacts (`openspec validate
      "add-global-settings" --strict`) and confirm the two spec deltas
      plus the `service-config` Purpose edit match the implemented
      behavior.
- [ ] 4.3 Manual smoke check in a release-profile run: View > Settings…
      > General opens the tab, a valid path persists across restart, a
      stale configured path yields a failed-create notice naming it, and
      an empty setting behaves exactly as before the change.

## Workflow follow-up

- Archive the change after the project's review requirements are
  satisfied.
- Verify the archived result.
