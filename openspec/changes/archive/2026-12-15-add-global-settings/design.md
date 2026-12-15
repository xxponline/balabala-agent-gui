# Design

## Context

See proposal.md for motivation. The pieces this design builds on, all
already in the tree:

- **Panel registry + open path**: `src/view/settings/mod.rs` exposes
  `register` / `sections` / `OpenConfigPanel`, and
  `TerminalApp::open_config_panel` opens a registered panel as a center tab
  (dedup by id, focus if open). The clangd panel registers in
  `TerminalApp::new` before menu build; the menu lists whatever is
  registered, so a new registrant needs no menu code.
- **Spawn path**: the session factory in `src/vm/mod.rs` calls
  `RpcSessionIo::spawn_with_bridge(cwd, injection)`, which resolves the
  binary via `pi_shell_rs::rpc::resolve_binary()` (`PI_BIN` → Windows PATH
  search → `"pi"`). `spawn_with_bridge_and_bin(bin, cwd, injection)` — the
  explicit-binary entry — exists and is used only by tests today.
- **Global preference file precedents**: `theme_preference.json` and
  `workspace_history.json` both live in `<ProjectDirs>` (via
  `directories`), carry a `*_VERSION` constant, treat missing/corrupt as
  defaults, and keep `cfg(test)` default paths process-private.
- **Host/vm split**: theme preference is split into a host half (file IO +
  gpui apply, `src/host/theme_preference.rs`) and a state half
  (`src/vm/theme_pref.rs`); this change follows the same shape.
- **Native dialogs**: all `rfd` glue is confined to `src/host/dialogs.rs`
  behind `#[cfg(not(test))]` gates (spec `test-hermeticity`), guarded by
  `tests/native_dialog_guards.rs`.
- **Failure surface**: `agent-shell` already specifies that a failed
  session creation (explicit example: the `pi` binary cannot be started)
  shows no new row and a notice naming the failed creation.

## Goals / Non-Goals

**Goals:**

- One durable home for app-global settings (file + panel) that future
  settings can be added to without re-litigating storage or entry point.
- Deterministic, user-visible pi agent path resolution: configured value
  wins, mistakes fail loudly at the earliest possible moment.

**Non-Goals:**

- Migrating `theme_preference.json` into the new file, or putting a theme
  control in the panel (theming spec and View > Theme stay as they are).
- Any workspace-scoped or bus-mediated service setting (service-config
  untouched in behavior beyond wording).
- Opening the panel from the Launcher window (main window only, per the
  chosen form).
- Applying the new path to already-running sessions, or a "restart
  sessions" affordance.

## Decisions

### D1: Register the General panel in the existing registry (option A1)

The registry is presentation-only (id / title / factory); the
workspace-vs-global distinction belongs to persistence, not to menu
structure. Registering alongside `cpp.clangd` yields
`View > Settings… > General` with zero menu code and zero `app-menu-bar`
change. Alternatives rejected: demoting `Settings…` to a direct item
(large menu spec change, forces a home for the clangd panel) and adding a
separate `Preferences…` entry (a second place users must remember).

Consequence: `service-config`'s "a service provides its panel" wording and
its bus-ask requirement need the delta in this change (both MODIFIED, with
the bus requirement scoped to panels that change a service's workspace
settings).

### D2: New file `<ProjectDirs>/settings.json`, no theme migration

A dedicated versioned file (`SETTINGS_VERSION`, unknown version → defaults,
corrupt → defaults, never blocks startup) mirrors the two existing
preference files, so the "convenience data, not identity data" discipline
is already proven. Folding the theme preference in would drag the theming
spec and a migration into a change whose point is one new setting.

The panel therefore reads/writes two files (theme stays out of v1 anyway —
v1 only carries the pi path, so the panel touches `settings.json` alone).

### D3: Resolution precedence — configured > `PI_BIN` > existing fallback

`settings.pi_agent_path` non-empty → use it; else `PI_BIN` if non-empty;
else `pi_shell_rs::rpc::resolve_binary()` exactly as today. Rationale: a
value the user typed into the panel must be the strongest signal — a
configured path silently losing to an environment variable is the kind of
mismatch that costs an hour to debug. `PI_BIN` keeps its role as the
escape hatch when nothing is configured (CI, power users).

**Invalid configured path = hard failure, not fallback** (differs from the
clangd precedent, deliberately): clangd's config is a *directory* whose
stated semantics are "use it if present, else PATH", while this is a
hand-entered *file* path whose whole purpose is to be honored. Silently
spawning a different `pi` than the one configured is worse than failing.
The failure reuses the existing notice path (no new spec): no session row,
notice naming the creation failure and the bad path.

### D4: Read at spawn time through a shared handle

The session factory is an `Arc<dyn Fn(String, PathBuf) -> … + Send + Sync>`
built at assembly; the setting can change while the app runs. The factory
closure captures an `Arc<RwLock<AppSettings>>` (or a narrow
`Arc<RwLock<String>>` for the path alone) and reads it **on each spawn**,
then calls `spawn_with_bridge_and_bin` — the explicit-binary entry that
already exists. Assembly-time capture would freeze the value and break
"save → next session uses it" without restart.

### D5: Validation at save, picker behind the existing gate

The panel validates on save (value must name an existing file) and shows
an inline error, leaving the stored value untouched — so a typo is caught
in the panel rather than at the next session creation. This does not
weaken D3's hard failure: the file can still disappear *after* being saved
(stale path), which is exactly the case the spawn-time failure covers.

`Browse` calls a new `pick_file` in `src/host/dialogs.rs`, `#[cfg(not(test))]`
with the test build returning `None` (= cancel), next to `pick_folder`.
This keeps `tests/native_dialog_guards.rs`'s "rfd only in the gate module"
grep口径 valid.

### D6: State/IO split follows the theme-preference shape

- `src/host/settings_file.rs` — path resolution (`default_path()` with the
  same `cfg(test)` process-private discipline), load/save, version
  constants.
- `src/vm/settings.rs` — `AppSettings` state + VM (loaded flag, dirty/save
  error surface if needed), mirroring `ThemePrefVM`.
- `src/view/settings/` — the General panel view, registered in
  `TerminalApp::new` next to the clangd registration (before menu build,
  same ordering rule).

## Risks / Trade-offs

- **[Registry now mixes two persistence models under one menu]** → The
  service-config delta states the registry accepts any provider; the
  distinction is documented in each panel's own capability, not in the
  menu. If this ever confuses users, the fix is presentation (grouping),
  not a second registry.
- **[Hard failure locks sessions out until the user fixes the path]** →
  Save-time validation prevents entering a bad path; the notice names the
  path; the panel is two clicks away (View > Settings… > General). Chosen
  knowingly over silent fallback (D3).
- **[Two files for "settings" (settings.json vs theme_preference.json)]**
  → Accepted to keep theming untouched (D2). If a future change migrates
  the theme preference, that is its own change with its own migration.
- **[`Arc<RwLock<…>>` shared with the factory adds a lock on the spawn
  path]** → Contended never in practice (one read per session creation),
  short critical section, no re-entry.
- **[Panel available only in the main window]** → Chosen form (A); the
  Launcher phase has no settings entry until a workspace opens.

## Migration Plan

None required: a missing settings file means defaults, which is identical
to today's behavior (`PI_BIN`/PATH resolution), so the change is
backward-compatible by construction. Rollback = the setting stops being
read; no data needs unwinding.

## Open Questions

None — precedence, failure semantics, storage, scope, and entry point were
decided during exploration (recorded above and in the specs).
