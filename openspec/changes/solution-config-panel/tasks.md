# Tasks

## 1. Action contract consolidation (workspace-service)

- [ ] 1.1 In `crates/workspace-service/src/contract.rs`, add
      `ACTION_CONFIGURE: &str = "configure"` (service-executed write, args =
      `ConfigureReq` carrying both flags) and
      `ACTION_CONFIGURE_OPEN: &str = "configure.open"` (view-executed menu
      entry); delete `ACTION_CONFIGURE_REGISTER` / `ACTION_CONFIGURE_GIT`, and
      fold their two `action_label` rows into
      `(ACTION_CONFIGURE, "配置 solution")`. Verify: `action_label_covers_declared_ids`
      updated to the new 8-entry table passes
      (`cargo test -p workspace-service action_label`).
- [ ] 1.2 Rewrite `solution_actions()` to declare exactly one descriptor —
      id `ACTION_CONFIGURE_OPEN`, label `配置…`, `checked: None`,
      `execution: ExecutedBy::View`, no children. Verify:
      `solution_actions_describe_the_two_config_toggles` and
      `snapshot_nodes_carry_action_descriptors` are retargeted to the single
      view-executed entry, and
      `solution_actions_declare_service_execution` becomes its mirror
      (`execution == ExecutedBy::View`), all green under
      `cargo test -p workspace-service contract`.
- [ ] 1.3 Retire `configure_action_args` (the click-time "flip `checked`"
      helper) and leave `action_args` with only the worktree branch, so the
      panel owns `ConfigureReq` construction. Verify: `cargo build -p
      workspace-service` compiles warning-free with no dead-code allowance
      added, and `rg configure_action_args` returns nothing outside archives.
- [ ] 1.4 In `crates/workspace-service/src/service/mod.rs`, dispatch
      `ACTION_CONFIGURE` to `on_configure` and stop selecting a field by action
      id — read both `Option<bool>` values from the payload (`None` = leave
      that flag stored), keeping the `NoSuch` / `configure_is_noop` /
      unbound-workspace branches and the single `save_items` + `emit` tail.
      Verify: `service/tests.rs` configure cases drive one request that moves
      both flags, the omitted-flag-unchanged case, and the same-values no-op
      case (`cargo test -p workspace-service service`);
      `vm::tests::failure_routes_by_action_id_not_label` asserts the notice id
      is `ACTION_CONFIGURE` and still passes.

## 2. Edit mode in the SolutionConfig panel (workspace-service)

- [ ] 2.1 Add `FormMode { Create, Edit { node: String } }` to
      `SolutionConfigPanel` with `SolutionConfigPanel::new_for_solution(node, ..)`
      (create-mode `new` untouched), extend `SolutionConfigHost` with
      `configure_solution(&self, node: &str, register: bool, git: bool, cx)`,
      and read the mirrored pair for that node out of `host.tree_view(cx)`'s
      `solutions`. Verify: `crates/workspace-service/src/view/panel_tests.rs`
      stub host gains the seam method and the file compiles; a test asserts
      the edit panel resolves its solution from the snapshot and reports
      `None` when the node is absent.
- [ ] 2.2 Render edit mode: path as a read-only text row (no `Input`, no
      browse), the two checkbox rows prefilled from the mirror with existing
      labels and test ids unchanged, and the three create precheck rows
      **hidden**. Verify: crate tests assert the rendered texts contain
      `[x] 注册到资产树` / `[ ] git 管理` for a mixed-value solution and contain
      no `path not empty` / `unique solution` / `existing directory` row.
- [ ] 2.3 Gate submission on dirtiness instead of prechecks — `is_dirty()`
      compares the panel's pair with the mirror pair read on the same frame —
      and route `submit()` to `host.configure_solution` in edit mode with no
      self-close. Verify: crate tests cover "opens clean → Save disabled",
      "flip one checkbox → Save enabled", "submitted values equal mirror → Save
      disabled and tab still open", and "close without submitting sends
      nothing".
- [ ] 2.4 Give edit mode its own repaint and focus targets: a
      `focus: FocusHandle` field returned by `Focusable` in edit mode (create
      mode keeps the input handle), `track_focus` on the root div, and the
      `ClangdConfigView`-shaped 1s `cx.notify()` tick that stops when the
      entity dies; prefill only follows the mirror while the panel's values
      still equal the last prefilled pair. Verify: a crate test that changes
      the mirrored value behind the panel and, after one tick, sees Save go
      disabled with the user's uncommitted edit preserved.
- [ ] 2.5 State the unavailable-solution case: when the node is missing from
      the snapshot, Save is disabled and the tab shows a line naming it rather
      than submitting a stale target. Verify: crate test with a snapshot
      without that solution asserts the disabled gate and the message text.

## 3. Menu entry and event funnel (workspace-service)

- [ ] 3.1 Add `WorkspaceOverviewEvent::ConfigureSolution(String)` and route
      the solution row's menu entry through the existing funnel: the entry's
      click dispatches the node id (taken verbatim from `SolutionRow.id`, never
      re-canonicalized) instead of calling `panel.invoke_action`. Project and
      worktree rows keep using `invoke_action` unchanged. Verify: crate view
      test right-clicks a solution row, activates 配置…, and asserts a
      `ConfigureSolution` event reaches the stub host with zero invoke calls
      recorded.
- [ ] 3.2 Update the module documentation in `crates/workspace-service/src/view/mod.rs`
      (the `[solution 行 (▾ + 右键配置)]` skeleton line) and the `ExecutedBy`
      example table in `crates/asset-service/src/lib.rs`, which still teaches
      that 注册到资产树 / git 管理 are service-executed menu toggles. Verify:
      `rg "右键配置|注册到资产树" crates/*/src` describes only the panel and the
      new view-executed entry.

## 4. Host wiring (bin)

- [ ] 4.1 Implement `SolutionConfigHost::configure_solution` on
      `AppWorkspaceHost` in `src/view/shell/mod.rs` → a new
      `TerminalApp::request_configure_solution(node, register, git, cx)` in
      `src/app.rs` that sends one `ActionInvoke { node, ACTION_CONFIGURE,
      ConfigureReq }`, mirroring `request_create_solution`'s shape. Verify: an
      `src/app.rs` test drives a two-flag save and asserts the persisted
      solution carries both values with one `OpError`-free reply, and that a
      rejected save lands as a notice naming 配置 solution.
- [ ] 4.2 Handle `ConfigureSolution` in `TerminalApp::on_workspace_overview_event`
      and make `open_solution_config_tab` take an optional node: create keeps
      `SOLUTION_CONFIG_TAB_KEY`, edit uses the node id as the tab key and the
      solution's row label as the tab title, and `clear_solution_form_error`
      stays on the create-only fresh-open arm. Verify: `src/vm/vm_lifecycle_tests.rs`
      plus a new test show two different solutions yielding two
      `TabKind::SolutionForm` members, and re-entry on one selects its tab
      without opening a second.
- [ ] 4.3 Make `build_solution_form` in `src/view/center/registry.rs` read its
      `&TabKey` and build the edit panel for keys starting with
      `SOLUTION_NODE_PREFIX`, create panel otherwise. Verify: an
      `src/view/solution_config/panel_tests.rs` case opens a tab through the
      ledger alone (no menu) and observes the prefilled checkbox texts, proving
      the builder — not the caller — resolved the mode.
- [ ] 4.4 Guard create-mode parity: the add-solution entry keeps its fixed key,
      precheck rows, picker-free form, and close-on-success. Verify: the
      existing `src/view/solution_config/panel_tests.rs` create cases pass
      unmodified except for shared helper renames.

## 5. Whole-tree regression

- [ ] 5.1 Retarget the surviving bin-side assertions that still name the
      retired ids or the removed menu shape —
      `src/app.rs::solution_row_context_menu_dispatches_declared_actions` and
      the `invoke_solution_action` configure cases
      (`src/app.rs:5664/5718/7350-7421`), plus the `src/vm/mod.rs` mirror test
      that asserts the handoff shrinks after a single-flag configure. Verify:
      each retargeted test drives `ACTION_CONFIGURE` with both values and still
      asserts the same tree/handoff outcome, and
      `cargo test --workspace` is fully green.
- [ ] 5.2 Clear the release-warning and lint gates the repo holds at zero.
      Verify: `cargo clippy --workspace --all-targets` reports no new warnings
      and `cargo build --release` finishes with zero warnings (no
      `#[allow(dead_code)]` left behind on retired seams).
- [ ] 5.3 Run the headed smoke pass and record it beside the change, following
      the `smoke-record.md` precedent in `openspec/changes/archive/2026-11-24-solution-overview/`:
      right-click → 配置… opens a prefilled tab, one Save persists both flags,
      the row and asset tree react, reopening shows saved values, cancel writes
      nothing, and no native dialog appears in `cargo test`
      (`test-hermeticity`).
- [ ] 5.4 Log the deferred capability in `Docs/pending-decisions.md`: a
      solution rename/move needs a service action plus tab-key migration and
      collapse-set follow-up, which is why the configuration tab shows the path
      read-only. Verify: the entry exists and the specs' read-only scenario
      cites it.

## Workflow follow-up

- Implement via `/opsx-apply`; keep spec deltas and code in one change so
  archiving syncs all four capabilities at once.
- Validate with `openspec validate --change solution-config-panel --strict`
  before archive, then `/opsx-archive` once the smoke pass is recorded.
