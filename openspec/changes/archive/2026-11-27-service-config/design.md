# Design

## Context

Three existing pieces provide the shape this change generalizes:

- **Debug section registry** (`src/debug/mod.rs`): `register` / `sections` /
  `register_builtin`, dedup by id, factory signature
  `fn(&'static str, &mut Context<TerminalApp>) -> AnyView`, menu built once
  after assembly — but the whole module is `#![cfg(debug_assertions)]`.
- **Bus contract pattern** (archived change `lua-language-service-bus`):
  contract module in the service crate, two asks (reply via `OpResult`,
  failure surfaced as a notice paired with the pending ask), two tells,
  GUI-side mirror in `src/service_layer.rs` with `pending_*` ledgers and
  watch handshake after `Available`.
- **Config fallback discipline** (archived `add-theme-preference`):
  missing/unreadable/version-unknown file → default value, never fatal.

Workspace files today: `.balabala.workspace.json` is identity-only
(`{version}`; its `file_tree` section was deliberately pruned by
file-filter-prune D9 after it had been abused as a service-rules file),
`balabala.solutions.json` is a top-level array written only by
solution-service. There is no release-level settings entry point: the
View menu exists only as the in-flight `add-theme-preference` delta
(theme items), and `SolutionConfigPanel` opens through a hard-coded
action. See proposal.md for motivation.

## Goals / Non-Goals

**Goals:**
- One convention any service can adopt: own file, own pen, own panel
- A release-compile registry + View > Settings… entry, debug-registry
  isomorphic but not debug-gated
- Config writes ride the existing bus ask/reply/notice machinery — zero
  changes to service-manager / contracts crates

**Non-Goals:**
- Any concrete service's panel or config schema (clangd panel ships in
  `cpp-language-service`; this change ships an empty-but-working registry)
- Global non-workspace preferences (theme stays in `ProjectDirs`)
- Config file migration/upgrade tooling beyond the version-field check
- Per-workspace override of global preferences; this is workspace-scoped
  config only
- Panel-level form widgets/field types — a panel is just a view; each
  service owns its own panel internals

## Decisions

**D1 — File convention: `.balabala.<service>.json` at workspace root.**
One file per service, name derived from the service's registration id.
Rationale: single-writer is structural (no shared file = no contention),
the marker stays identity-only (file-filter-prune D9's lesson: the moment
a shared file hosts service rules, ownership blurs), and a corrupt file
can only take down its own service's defaults. Alternatives considered:
(a) sections inside the marker — rejected, re-opens the pruned
`file_tree` wound and couples marker version to every service's schema;
(b) a shared `services.json` — rejected, needs a cross-service writer
arbitration this design deliberately avoids; (c) `balabala.solutions.json`
top-level keys — rejected, it is a JSON array, adding keys is a breaking
format change owned by solution-service.

**D2 — Version field, theme-preference discipline.** Each file carries
`"version": 1`; missing/unknown version or parse failure → service
proceeds on defaults, never blocks workspace opening. The file is written
lazily: first accepted persistence creates it. Helper lives next to the
workspace file layer (`src/project_model/files.rs` neighbors) as a small
`service_config` module with `path(workspace_dir, service_id)` +
`load<T: Deserialize>` + `save<T>` so services don't each hand-roll
serde + version checks.

**D3 — Registry: clone of the debug registry, no gate.** New module in
the main crate (e.g. `src/settings/mod.rs`): `register(ConfigPanel)`,
`sections()`, dedup-by-id replace semantics, populated from
`register_builtin()`-style assembly. The factory signature mirrors the
debug section factory (crate-owned view entities per `AgentTerminal` /
`LuaIndexView` precedent; services pass their own view through a narrow
host shim if they need `service_layer` mirrors). Debug registry stays
untouched — two registries with the same discipline, different gates.
Alternative considered: unify both registries behind a `cfg`-parameterized
generic — rejected, buys nothing for one consumer pair and risks the
release build linking debug-only code (debug-console spec forbids that).

**D4 — View > Settings… submenu.** The View menu (introduced by the
in-flight `add-theme-preference` delta) gains one `Settings…` item with a
submenu of registered panel titles in registration order. Opening goes
through the existing center-tab open path: append after console,
dedup-by-tab-id, focus if open — identical semantics to the Debug menu,
so the tab behavior spec is shared in spirit. Empty registry → item
present but inert (spec). Menu rebuild follows the existing
"menu content rebuild on change" requirement; registration happens at
assembly before menu build, so no rebuild is needed for v1.

**D5 — Panel → service write path: ask, service writes.** Panel edits
build a request DTO and send it as an ask to the owning service (kind
constants in that service's contract, `OpResult`-style reply). GUI-side
pairs it with a pending ledger; `Err` → failure notice naming the
operation (lua `set_roots` → `LuaSetRoots` notice is the exact template).
The service validates, `save()`s its own file, updates its published
snapshot. Panels hold no write path to disk — the only `fs::write` of a
service config file lives in that service. Rationale: preserves the
single-writer rule (D1) and the "views never keep parallel state"
discipline already in solution-service spec.

**D6 — This change ships the mechanism, not a panel.** Acceptance is:
an empty registry, the Settings… entry rendering inert, the file helper
with tests, and (for e2e proof) one throwaway/test-only panel registered
in tests. The clangd panel is `cpp-language-service`'s first real
registrant. Alternative considered: shipping a dummy "about" panel —
rejected, dead UI in release.

**D7 — Parallel delta coordination.** `add-theme-preference` (in-flight,
8/9) adds the View menu with three theme items; this change adds one
Settings… item to the same menu. Both are ADDED requirements on
`app-menu-bar`; merge order is independent, contents don't overlap.
If `add-theme-preference` archives first, this delta applies on top of
the updated main spec; if not, archive order must be sequenced so both
deltas land (spec text doesn't reference item counts, so no conflict).

## Risks / Trade-offs

- [Registry grows into a second menu system] → it has exactly one entry
  point (Settings…) and one shape (id/title/factory); if a second entry
  point appears, revisit — until then keep it minimal.
- [Service id ↔ file name coupling: renaming a service strands its old
  config file] → v1 accepts this (ids are code-stable constants, same
  assumption as bus kind constants); note in the helper docs.
- [Panels are release code now — less test coverage than debug sections]
   → panel factories are registered in the same assembly tests as debug
  sections; keep the open-tab path covered by the existing menu/tab test
  patterns.
- [`add-theme-preference` still unarchived (1 task pending: Windows
  smoke)] → D7 sequencing; this change does not depend on it landing
  first.

## Migration Plan

Pure addition; no existing file format changes, no breaking changes.
Rollback = revert the change: registry and menu item disappear, no
on-disk state to clean up (no service writes config files until a real
consumer lands).

## Open Questions

- Whether the Settings… item should be hidden (vs. inert) when the
  registry is empty — spec currently says present-but-inert; can be
  revisited when the first real panel ships without changing the
  mechanism.
- Whether panel registration should eventually be bus-mediated (a service
  registering its panel from a plugin process) — out of scope; registration
  is in-process assembly today, same as debug sections.
