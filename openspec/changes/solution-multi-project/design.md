# Design

## Context

Motivation is in proposal.md - Why. The constraints that shape the approach:

1. **The tree layers are already one-to-many.** `SolutionNode.projects` is an
   array, `SolutionRow` carries `Vec<ProjectRow>`, and agent rows group by
   `project_root` equality. Only the file contract (`SolutionItem::Simple`
   with a single `path`) and `loader::expand_item` (1 -> 1) are pinned.
2. **Identity is load-bearing in three places.** `SolutionItem::path()` is
   the file key, `solution://<path>` is the tree node id (also the edit-tab
   dedup key after `solution-config-panel`), and the collapse set keys on
   that node id. All three must move to the name together.
3. **Deletion-class guards live at the invoke boundary.** The worktree
   session gate is a pure function (`vm::worktree_gate`, zero IO, canonical
   compare keys passed in) judged before send; the service's
   `on_delete_worktree` never sees a refused request. Path removal is the
   same class of operation.
4. **The solutions file is user-editable.** Load validation is the last line
   of defense for hand-edited files; the panel prechecks are convenience,
   not enforcement.

## Goals / Non-Goals

**Goals:**

- One `simple` item resolves to N projects, one per listed path, with the
  expansion, ordering, and per-project `is_git` resolution reusing today's
  rules untouched.
- Legacy files load unchanged and converge to the new shape on the next
  save; no migration step.
- The strict session gate covers every UI path that can remove a project,
  with the same vocabulary as the worktree gate.

**Non-Goals:**

- Renaming a solution (changing `name`) — still deferred to
  `Docs/pending-decisions.md`, narrowed to the name field.
- Dependency edges between a `simple` solution's projects; `check_dag` keeps
  its empty edge set.
- Any change to the asset handoff or git-flag semantics — both stay
  solution-level, applied to the whole group.
- Persisting collapse state (unchanged: in-memory only).

## Decisions

### D1 - File contract: `name` + `paths`, normalized in the parse step

`SolutionItem::Simple { name: String, paths: Vec<PathBuf>,
register_to_asset_manager: bool, git_enabled: bool }` — the tagged serde
enum keeps a plain derive so `save_items` writes the new shape as-is
(lazy convergence, the `strip_verbatim_prefix` precedent). Legacy input is
absorbed in `loader::parse_item` through a raw DTO
(`name: Option<String>`, `path: Option<PathBuf>`, `paths: Option<Vec<PathBuf>>`,
flags defaulting to enabled):

- `paths` present -> use it; absent -> `[path]`; neither or both -> parse
  error (unambiguous shapes only).
- `name` absent -> derive from the first path's last segment (same helper as
  project naming).
- Empty `paths` -> parse error: a solution with zero projects is not a
  meaning we accept in v1.
- Every path runs through `strip_verbatim_prefix` per element.

Alternative considered: an `untagged` legacy/current enum — rejected: two
shapes drift silently and serde's untagged errors name neither shape.

### D2 - Identity: the name keys the solution, the root keeps keying projects

`solution://<name>` replaces `solution://<path>` everywhere at once:
`SolutionRow.id`, the service's node parsing for configure targets, and the
edit-tab dedup key (the create tab keeps its fixed `solution-config` key).
`SolutionItem::path()` splits into `name()` and `paths()`.

- Name uniqueness is enforced twice: load rejects duplicates
  (`LoadError` naming the duplicate, spec: load failure), and the create
  form prechecks it. Case-sensitive exact match in v1.
- The collapse set rekeys for free — it is in-memory only and never
  persisted (spec: collapse state does not survive restart).
- Project rows keep their identity as the root path, so duplicate display
  names never collide as tree entries.

Alternative considered: stable opaque ids (uuid or index) — rejected: the
file stays hand-editable, and a derived key (first path) would churn when
the first row is removed.

### D3 - Expansion: one item -> Vec<ProjectDesc>, order preserved

`expand_item` becomes `expand_item(&SolutionItem) -> Vec<ProjectDesc>` —
one desc per path, name = last segment, `is_git = root/.git && git_enabled`,
in list order (the tree renders projects in this order, spec: project rows
follow the path list). Call sites that want the flat set flatten over items
(the project tree snapshot and `on_delete_worktree`'s owner search already
do). `check_dag` keeps the empty edge set.

### D4 - Validation ladder in the loader

load_items: parse shape -> normalize legacy -> uniqueness (names and paths,
within and across items) -> per-path existence -> expand. Two new
`LoadError` variants (`DuplicateName`, `DuplicatePath`) carry the offending
value so the reply and dialog can name it, matching the spec's "names the
duplicate". The gate on removal is deliberately absent here: hand-edited
files load (spec: the gate covers the configuration operation).

### D5 - ConfigureReq: optional fields, full-list replace

`ConfigureReq { register_to_asset_manager: Option<bool>, git_enabled:
Option<bool>, paths: Option<Vec<PathBuf>> }` — `None` keeps the stored value
(the existing per-flag rule extended to the list), `Some(list)` replaces the
stored list by value in the listed order. One invoke carries everything;
the shared idempotence utility (`configure_is_noop`) compares all three
fields. `on_configure` stays one tail: resolve node by name, apply, one
`save_items` + `emit`.

Alternative considered: per-row add/remove actions — rejected: two messages
per edit, no atomicity, and idempotence becomes per-operation bookkeeping
instead of value equality.

### D6 - Removal gate at the invoke boundary, mirroring `worktree_gate`

A pure function `removal_gate(removed, projects, sessions) ->
Option<(project_name, session_name)>` (zero IO; canonical compare keys
passed in at the boundary) judges each removed root against session roots —
the project root plus its registered worktree paths — with sessions of any
status, including Exited. It runs on the panel's submit path before send:
a hit means no invoke at all and a notice naming the blocking session
("Rejected submission is reported and changes nothing" keeps the form
editable). This mirrors where `worktree_gate` runs (invoke boundary, view
side); the service never sees a refused list.

Alternative considered: service-side enforcement — rejected: the service
does not hold the session mirror (agent rows are joined in the VM from the
agent-service view), so it would need a session query round-trip for a
check the mirror already answers.

### D7 - One path-list editor shared by both panel modes

The panel gains a path-list editor: one row per path (Input + browse button
+ remove affordance + the existing per-row prechecks — empty, existing
directory, duplicate within the item and against existing roots) and an
add-row affordance. Create mode adds the name input (prechecks: empty,
duplicate) and submits `create_solution(name, paths, register, git)`; edit
mode shows the name read-only (it is the identity), prefills the list from
the tree mirror, and submits `configure_solution(node, register, git,
paths)`, staying open as edit mode does today. Host seam signatures grow a
`paths: Vec<PathBuf>` argument.

### D8 - Labels

Solution rows render `name · simple` (the type marker stays, spec: the
label carries the name and type marker); project rows keep the last-segment
label with the full root in the tooltip. No disambiguation suffixes for
repeated display names — the root path is the identity.

## Risks / Trade-offs

- [Node-id rekey at upgrade] -> in-memory only (tab dedup keys, collapse
  sets); nothing persists `solution://` ids, so the churn dies with the
  process.
- [Downgrade after a save: new-shape files lack `path`] -> accepted; the
  file format is app-owned and old builds already refuse unknown shapes at
  load with the structured error dialog.
- [Strict gate frustrates: lingering Exited sessions block removal] ->
  deliberate parity with the worktree gate; clearing the session list is
  the established path, and silently orphaning live sessions is worse.
- [Name reuse after removing and recreating a solution] -> tab keys and
  collapse state reattach to the new solution; acceptable because the name
  is the declared identity.
- [Duplicate display names confuse `foo/pi-1` agent labels] -> tolerated by
  decision; tooltips carry the full root, and disambiguation suffixes would
  churn display text whenever membership changes.

## Open Questions

- Whether name-uniqueness comparison should be case-insensitive on Windows
  (where paths are case-insensitive). Deferrable: v1 is exact-match; a
  later tightening is a precheck and load-validation tweak, not an
  architecture change.
