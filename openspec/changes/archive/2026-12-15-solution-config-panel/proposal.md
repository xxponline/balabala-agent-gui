# Proposal

## Why

A solution's two configuration flags are edited through two checked entries in
the solution row's context menu, one invoke per flag. That is the worst
possible surface for a two-value setting: the current values are invisible
until you right-click, each click writes the file and re-emits the tree on its
own, and `solution-create-flags` deliberately left this menu as "the way to
change flags after creation" while giving the SolutionConfig tab the very same
two checkboxes with the very same labels. One capability is wearing two
outfits.

## What Changes

- **BREAKING** (internal contract) The two context-menu toggle actions
  `configure.register_to_asset_manager` and `configure.git_enabled` are
  removed. The solution row declares a single **配置…** entry instead, marked
  `ExecutedBy::View` — activating it opens a tab and sends no invoke message.
- The SolutionConfig tab gains an **edit mode** for an existing solution:
  prefilled from the service's snapshot, path shown read-only, one Save
  submission carrying both flag values. The add-solution (create) mode is
  unchanged.
- **BREAKING** (internal contract) A new `configure` action id takes both
  `Option<bool>` fields of the existing `ConfigureReq` in a single invoke;
  `on_configure` stops using the action id to pick which flag to touch.
  Idempotence (`configure_is_noop`) and the target-from-node rule are kept.
- Edit tabs are identified per solution: dedup key = the solution node id
  (`solution://<path>`), so two solutions can be configured side by side and
  re-entering one focuses its tab. The create tab keeps the fixed
  `solution-config` key — one `TabKind::SolutionForm`, two key namespaces.
- Out of scope by decision: renaming/moving a solution (path stays an
  identity, not a field — logged as a pending decision), routing solution
  settings through the `service-config` panel registry (that registry keys
  panels by a `&'static str` id and cannot carry a per-node target), and
  renaming the `WorkspaceOverviewHost::invoke_solution_action` seam, which
  project and worktree rows still use.

## Capabilities

### New Capabilities

(none)

### Modified Capabilities

- `workspace-overview`: "Solution row context menu offers declared actions" —
  the declared set is one view-executed 配置… entry, not two checked toggles.
- `center-tabs`: "SolutionConfig tab opens through the add-solution entry" —
  the entry point set gains the solution row's 配置… action, and the dedup
  identity becomes per-solution (node id) for edit tabs while staying fixed
  for the create form.
- `project-model`: a new requirement covering solution configuration edited
  through the SolutionConfig tab — prefill, read-only path, dirty-gated
  submission, no self-close, failure via notice — alongside the existing
  creation requirement.
- `workspace-service`: "Create and configure operations are idempotent" — a
  configure request carries both flag values in one message instead of the
  action id selecting one field.

## Impact

- **Contract / service**: `crates/workspace-service/src/contract.rs`
  (`solution_actions`, action id constants, `configure_action_args`,
  `action_label`), `crates/workspace-service/src/service/mod.rs`
  (`on_op` dispatch arm, `on_configure`).
- **View (crate)**: `crates/workspace-service/src/view/mod.rs`
  (`WorkspaceOverviewEvent::ConfigureSolution`, `build_solution_row` menu),
  `crates/workspace-service/src/view/solution_config.rs` (create/edit mode,
  prefill, dirty gate, `SolutionConfigHost::configure_solution`).
- **Host (bin)**: `src/view/shell/mod.rs` (host impl, event arm),
  `src/app.rs` (`on_workspace_overview_event`, `open_solution_config_tab`
  taking a node), `src/view/solution_config/mod.rs` (per-node tab ledger),
  `src/view/center/registry.rs` (`build_solution_form` dispatches on
  `spec.key`). `src/vm/tabs.rs` is unchanged — `TabKind::SolutionForm` is
  reused.
- **Tests expected to move**: `src/app.rs` `solution_row_context_menu_*` and
  the `invoke_solution_action` configure cases, `src/vm/mod.rs` mirror test
  using `ACTION_CONFIGURE_REGISTER`, `contract.rs` action-declaration and
  args tests, `service/tests.rs` configure cases, both
  `solution_config/panel_tests.rs` files (fixed-key assumptions).
- **Specs**: four modified capabilities above; `node-actions` needs no change
  (view-executed entries and label-independent routing are already
  specified), `service-config` needs no change (this panel does not register
  through it).
- **Dependencies**: none added.
