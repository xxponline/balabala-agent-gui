# Design

## Context

Motivation is in proposal.md - Why. The constraints that shape the approach are
already in the code, and three of them are load-bearing here:

1. **The solution row's menu is declarative.** `build_solution_row` renders
   whatever `solution_actions()` put on the snapshot node; nothing in the view
   hardcodes the two toggles. `ExecutedBy::View` descriptors already exist as a
   first-class routing case (`node-actions`: "View-executed actions produce no
   message", exercised today by the asset tree's 复制路径 / 在 Finder 显示).
2. **The SolutionConfig panel is already a two-flag form.** It carries
   `register_to_asset_manager` / `git_enabled` with the menu's exact wording,
   reads the tree through `SolutionConfigHost::tree_view`, and submits through
   the host so the panel keeps zero write path. Only its *submission* is
   create-shaped.
3. **`solution://<path>` is the solution's identity everywhere.** It is the
   `SolutionRow.id`, the `ActionInvoke.node` the service resolves a configure
   target from (`parse_solution_node`), and - after this change - the tab key.
   There is no rename path anywhere in the service, which is what makes the
   path non-editable rather than merely inconvenient.

Two existing precedents pull in different directions and the design has to pick
per aspect: the create form closes itself on success (`project-model`), the
clangd config panel stays open and follows its mirror (`cpp-language-service`
design D8). Editing an existing solution is the clangd case.

## Goals / Non-Goals

**Goals:**

- One place, one vocabulary: the two flags are edited in the tab, and the tab
  is opened by exactly one menu entry.
- The panel stays a **mirror of service state**, never a second owner: values
  come from the snapshot, writes go out as one invoke, the gate is derived.
- Reuse the existing `TabKind::SolutionForm` family, ledger, and builder rather
  than adding a tenth kind.

**Non-Goals:**

- Renaming or moving a solution (logged in `Docs/pending-decisions.md`).
- Making `service-config`'s registry carry per-node panels; its
  `id: &'static str` cannot express a target, and this change does not need it
  to.
- Touching `WorkspaceOverviewHost::invoke_solution_action`. The name says
  "solution" but project and worktree git actions are its live consumers
  (`view/mod.rs:487/517/605`); renaming it here would drag three unrelated
  specs into the diff.
- Any change to how flags are persisted. `SolutionItem` and
  `balabala.solutions.json` keep their shape; only the message that reaches
  them changes.

## Decisions

### D1 - Reuse `SolutionConfigPanel` with a mode, not a new panel

`SolutionConfigPanel` gains `mode: FormMode { Create, Edit { node: String } }`.
The two modes share the checkbox rows, the host seam, and the Panel trait impls;
they differ in three spots, all of them existing methods:

```
                     Create                    Edit
  path row           Input + browse + 3 预检    只读文本行 (identity, 非字段)
  checkbox origin    硬编码 true/true 默认       镜像预填
  can_submit()       prechecks.all_pass()       is_dirty()
  submit()           host.create_solution(..)   host.configure_solution(..)
  on success         自关 (既有 defer 路径)      不关
```

*Alternative considered*: a separate `SolutionSettingsPanel`. Rejected - it
would duplicate the two checkbox rows whose whole point (per
`solution-create-flags` D3) is that 同概念同说法, and would leave two panels to
drift on wording, ids, and test anchors.

### D2 - Two key namespaces inside one `TabKind`

`TabKind::SolutionForm` keys become `solution-config` (create, unchanged) or the
solution node id `solution://<path>` (edit). `build_solution_form` currently
ignores its `&TabKey`; it switches on `key.starts_with(SOLUTION_NODE_PREFIX)`
and parses the path with `parse_solution_node`. `TabKey` is already documented
as "族前缀天然隔离", and no fixed create key can ever collide with the prefixed
form, so no schema change is needed.

The edit tab's key is taken **verbatim from `SolutionRow.id`** as delivered by
the snapshot - never re-derived by canonicalizing in the view. `solution_node_id`
is applied to the service's own `item.path()`, which was canonicalized at create
time; a second canonicalize on a path with a symlink or case difference would
produce a different key and silently open a second tab for the same solution.

*Alternative considered*: a new `TabKind::SolutionSettings`. Rejected - the kind
is the family's slot/closability/builder policy, which is identical here; adding
a variant would force `vm_lifecycle_tests`, `tabs` docs, and the registry's
"九族" count to move for no behavioral gain.

### D3 - The configuration entry is `ExecutedBy::View`

`solution_actions()` declares one descriptor:

```rust
ActionDesc {
    id: ACTION_CONFIGURE_OPEN,   // "configure.open"
    label: "配置…",
    checked: None,               // no longer a toggle: current values live in the tab
    execution: ExecutedBy::View,
    children: [].into(),
}
```

Clicking routes through the event funnel the panel already uses for
`AddSolution` - `WorkspaceOverviewEvent::ConfigureSolution(node)` →
`TerminalApp::on_workspace_overview_event` → `open_solution_config_tab(&node)` -
and produces **no** `ActionInvoke`. This is the honest attribution: opening an
in-app tab is a view capability, and the service has nothing to execute.

*Alternative considered*: keep a service-executed invoke whose reply the app
interprets as "open a tab". Rejected - it would make the service a messenger
for view routing, and would contradict `node-actions`, which states a
service-executed entry sends an invoke that the service carries out.

Two existing tests encode the opposite assumption and must move with it:
`contract::tests::solution_actions_declare_service_execution` (asserts every
solution action is `Service`) and `app::tests::solution_row_context_menu_dispatches_declared_actions`
(asserts a click sends an invoke).

### D4 - One `configure` action id carrying both flags; the old two retire

```rust
pub const ACTION_CONFIGURE: &str = "configure";           // Service, args = ConfigureReq{both}
// ACTION_CONFIGURE_REGISTER / ACTION_CONFIGURE_GIT deleted
```

`on_configure` stops destructuring through `match action_id` and reads both
`Option<bool>` fields straight off the payload it already accepts - the type was
built for this. The two retired ids have no other trigger: the menu was their
only caller, so keeping them would leave untestable-from-the-UI branches behind
(`node-actions` and `workspace-service` both pin "the service rejects ids it did
not declare", which is where a dead id would rot).

`configure_action_args(action_id, checked)` - the "flip the checked value at
click time" helper - retires with the toggles; the panel builds `ConfigureReq`
from its own two booleans, and `action_args` keeps only the worktree branch.
`action_label` folds two entries into `(ACTION_CONFIGURE, "配置 solution")`,
keeping the wording that `src/vm/mod.rs`'s mirror test already passes.

### D5 - Dirty gate against the mirror, not a saved-state flag

`is_dirty()` = `panel.register != mirror.register || panel.git != mirror.git`,
where `mirror` is read through `host.tree_view(cx)` on the same frame the form
renders. Because a successful configure makes the service emit a snapshot whose
values equal the submitted ones, the gate closes itself - no "saved" bit, no
stale-value bookkeeping. `configure_is_noop` on the service stays the second
line of defence for a re-submitted value.

*Alternative considered*: always-enabled Save relying on service idempotence.
Rejected by the user's decision (D4 in the conversation): an enabled button
that means nothing teaches the user nothing about what Save does.

Consequence worth naming: the three create precheck rows must not render in
edit mode. `Prechecks::compute` reports `unique = false` for any existing
solution path - it *is* the duplicate check - so reusing it would permanently
disable Save and display a red "unique solution: fail" line for a form the user
hasn't touched.

### D6 - Mirror following needs its own repaint source

`is_dirty()` only re-evaluates when the panel renders. Nothing notifies a
center-slot panel when the workspace snapshot changes - the create form gets
away without a timer because it closes itself on success. The edit tab stays
open, so it takes the `ClangdConfigView` approach: a 1s tick that calls
`cx.notify()` and stops when the entity dies. Without it, Save stays visually
enabled for a few seconds after a successful submit, and re-clicking is absorbed
by service idempotence - correct state, wrong affordance.

Prefill follows the clangd rule: seed from the mirror while the panel's values
still equal the last prefilled pair; never overwrite an edit the user has made.

### D7 - Focus handle stops being borrowed from the input

`impl Focusable for SolutionConfigPanel` today returns
`self.input.read(cx).focus_handle(cx)` - in edit mode there is no path input to
land in, so tab focus would have no target. The panel gains its own
`focus: FocusHandle` field (the shape `WorkspaceOverviewPanel` and
`SettingsPanel` already use) and returns it in edit mode; `Render` attaches
`track_focus` on the root div. Create mode keeps the input as the focus target
so `Keystrokes follow the active tab` is untouched.

### D8 - Failure surface stays on the existing path

A rejected configure already travels `OpError → VmEffect::Notice(id, text) → 红条`,
routed by action id (`workspace-service::vm::tests::failure_routes_by_action_id_not_label`,
whose expected id moves to `ACTION_CONFIGURE`). Nothing new is added: the
`clear_solution_form_error` on fresh open stays a create-mode concern, and the
edit tab never writes `form_error`.

## Risks / Trade-offs

- **The menu collapses to a single item**, which reads as a regression to anyone
  who used the toggles as quick flips. Accepted: one extra click buys visible
  current values and one write per intent. If it grates in the smoke pass, a
  second entry is cheap to add later because the menu is declarative.
- **A large test surface is anchored on the old shape.** Four tests in
  `contract.rs`, six-odd in `service/tests.rs`, six `invoke_solution_action`
  call sites in `app.rs`, three `solution_node_id` configure cases in
  `src/vm/mod.rs`, plus an 870-line `src/view/solution_config/panel_tests.rs`
  written against the fixed key. Mitigation: keep create-mode tests byte-identical
  (same key, same tab semantics) and add edit-mode cases alongside rather than
  rewriting them; only tests that assert *removed* behaviour get retargeted.
- **Two solutions editing the same node is impossible, but two tabs editing one
  solution's flags is one tab** (dedup). A user who wants to compare must close
  and reopen - accepted, since the tab is cheap and the ledger stays single.
- **Tab survives the solution it edits.** There is no delete-solution action
  today, so the orphaned-tab case is defensive only; the spec pins the
  behaviour (Save disabled, tab states unavailability) rather than inventing a
  cleanup path.
- **Stale key after external file edit.** If `balabala.solutions.json` is
  rewritten outside the app and reloaded, a previously opened edit tab keeps
  its old node id and shows the "unavailable" state instead of re-pointing.
  Chosen deliberately over silently reparenting an editor.

## Migration Plan

No data migration: the persisted item shape and the file are unchanged, and the
retired action ids were in-memory message vocabulary only. Rollback is a revert
of the change - reopening the old menu shape requires no cleanup because no
config file format moved.

## Open Questions

- Does the edit tab want a 重置 button (revert form to mirror without closing)?
  Deferred: it costs nothing to add and nothing in the spec depends on it.
- Should the create tab also be re-pointable at a solution once created (i.e.
  morph instead of closing)? Deferred to whatever the smoke pass says about
  the two-tab choreography.
