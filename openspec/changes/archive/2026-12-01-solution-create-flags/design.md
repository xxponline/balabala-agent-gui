# Design

## Context

The two per-solution configuration flags already exist end to end: the JSON
item carries them (missing → enabled), the right-click menu toggles them
through `configure`, and the handoff gates asset registration on the first
one. Only the **creation path** is fixed: `CreateReq` is `{ path }` and
`on_create` hardcodes `register_to_asset_manager: true, git_enabled: true`
(`crates/solution-service/src/service.rs`). See proposal.md for motivation.

Key constraints discovered during exploration:

- `CreateReq` is an in-process typed payload (`Payload::new` / `downcast`),
  not a serialized wire format — adding fields breaks every struct literal,
  caught by the compiler. Known construction sites: `src/app.rs` (submit
  seam + tests), `src/service_layer.rs` (test), `crates/solution-service`
  (test).
- The form's uniqueness precheck (`Prechecks::unique`, same
  `create_is_noop` as the server) disables submission for a path that
  already exists — a duplicate create carrying different flags is
  unreachable from the UI.
- The SolutionConfig tab's existing copy is English (`project path`,
  `browse…`, `add solution`); the right-click menu labels — owned by the
  service via `ActionDesc` — are Chinese.

## Goals / Non-Goals

**Goals:**

- Creation can specify both flags; unspecified (programmatic) callers keep
  today's behavior exactly.
- The form's wording for each flag matches the right-click menu's label for
  the same concept.

**Non-Goals:**

- Changing post-creation configuration (right-click `configure` stays the
  only path for editing an existing item's flags).
- Changing idempotency semantics or the JSON file format (both unchanged).
- A creation-time form for anything beyond these two flags (no name, no
  module shape).

## Decisions

### D1: `CreateReq` uses `Option<bool>` for both flags (shape A)

```rust
pub struct CreateReq {
    pub path: PathBuf,
    pub register_to_asset_manager: Option<bool>, // None = unspecified → true
    pub git_enabled: Option<bool>,               // None = unspecified → true
}
```

Rationale: mirrors `ConfigureReq { Option<bool>, Option<bool> }` — both
write paths share one vocabulary, and `None = fall back to the default`
matches the file's own missing-flag rule. A bare `bool` (alternative B)
would force every caller to state an opinion and would need another
contract edit if creation ever specifies only one flag.

All 5 construction sites are updated to pass `Some(...)` explicitly where
the test asserts a specific value, or `None` where the test is indifferent.

### D2: `create_is_noop` stays path-only; no idempotency spec delta

A duplicate create with *different* flags is a semantic fork (ignore vs.
apply-as-configure). It resolves itself: `Prechecks::unique` disables
submission for any path that already resolves, so the fork is unreachable
from the UI, and server-side `create_is_noop` (path-only) keeps
create/configure职责单一 — flag edits on an existing item belong to
`configure`. Alternative (create acts as upsert for flags) rejected: it
would blur the two write paths and require a `solution-service` idempotency
spec delta for a case no user can hit.

### D3: Checkbox labels reuse the right-click menu wording

「注册到资产树」/「git 管理」 — the same concept gets the same word in both
places. These are view-owned form labels, not `ActionDesc` descriptors (the
"label belongs to the service" rule governs service-declared node actions;
a creation form declares nothing). Alternative (form-consistent English)
rejected: concept-identity across form and menu outweighs within-tab
language uniformity.

### D4: Both checkboxes default to checked

Matches the hardcoded values being replaced *and* the file's missing-flag
default, so "don't touch the form" behaves byte-identically to today.
Checkbox state is panel-local (fresh tab → defaults), never read back from
the service — there is no existing item to read at creation time.

## Risks / Trade-offs

- [Missed construction site for `CreateReq`] → compiler enforces it; the
  struct has no `Default` derive, so every literal must name the new fields.
- [Checkbox state lost when the tab is closed/reopened] → accepted: the tab
  is a transient creation form; closing already discards the path input too.
- [User expects re-submitting a duplicate path to update flags] → blocked
  precheck shows "unique solution: fail" before any submit; flags on an
  existing item remain a right-click action (documented in D2).

## Migration Plan

None — defaults preserve behavior for all callers and all existing files.
Rollback is reverting the code; no data format changed.
