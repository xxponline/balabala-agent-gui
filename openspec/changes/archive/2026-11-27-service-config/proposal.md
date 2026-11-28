# Proposal

## Why

Services increasingly need user-editable, workspace-scoped settings (the
clangd path for the upcoming C++ service is the first), but the workspace
today has no per-service configuration convention: the marker file is
identity-only (its `file_tree` section was deliberately pruned), the
solutions file is a top-level array owned by solution-service, and the only
panel entry points are hard-coded (add-solution action, debug menu). Every
service that needs a setting would otherwise invent its own file format,
its own writer, and its own entry point.

## What Changes

- **Workspace per-service config file convention**: each service that needs
  workspace-scoped settings owns its own file under the workspace directory
  (`.balabala.<service>.json`), created lazily by the service itself. One
  file per service means one writer per file — no shared config file, no
  write contention. Missing/corrupt/version-unknown files fall back to
  defaults without blocking startup (theme-preference discipline).
- **Release-level config panel registry**: an in-process registry (id,
  title, factory) populated at assembly time, deduplicated by id — the
  debug section registry's shape, but NOT gated behind `debug_assertions`.
- **View menu > Settings… entry**: a Settings item in the View menu that
  lists registered config panels and opens the selected one as a center
  tab (deduplicated, appended after the console — same tab behavior as
  debug sections, in release builds too).
- **Config writes travel the bus**: a config panel never writes files
  directly; it sends an ask to the owning service over the existing bus
  (same shape as `lua.set_roots` → `OpResult` → failure notice). The
  service validates, persists to its own file, and republishes state via
  its snapshot push. The pen is always in the service's hand.

Out of scope: any concrete service's config panel (the clangd panel is the
first consumer, delivered by the `cpp-language-service` change), config
file migration/upgrade tooling, and any global (non-workspace) preference —
those keep their existing homes (`ProjectDirs` theme preference).

## Capabilities

### New Capabilities

- `service-config`: workspace-scoped per-service configuration — file
  ownership and fallback discipline, the release-level panel registry, the
  View > Settings… entry point, and the bus-mediated write path from panel
  to owning service.

### Modified Capabilities

- `app-menu-bar`: the View menu gains a Settings… item that lists
  registered configuration panels (extends the View menu introduced by the
  in-flight `add-theme-preference` change).

## Impact

- New registry module in the main crate (assembly-time registration, menu
  rebuild on change) — mirrors `src/debug/mod.rs`'s registry but compiles
  in release
- `src/menu.rs` / menu build path: View menu gains a Settings submenu
- Center-tab open path: reusable entry for opening a registered panel as a
  deduplicated tab
- Workspace file layer (`src/project_model/files.rs` neighbors): new
  `.balabala.<service>.json` naming/path helpers
- No bus/service-framework changes: config asks ride the existing
  contract pattern (kind constants + `OpResult` reply + notice pairing)
- Parallel in-flight change `add-theme-preference` also adds a View menu
  (its delta is not yet in the main spec); both deltas touch
  `app-menu-bar` and must merge cleanly — they add different items
