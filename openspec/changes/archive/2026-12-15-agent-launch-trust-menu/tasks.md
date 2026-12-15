# Tasks

## 1. Thread the launch choice through agent-service

- [x] 1.1 In `crates/agent-service/src/contract.rs` add `pub enum LaunchTrust {
      Default, Approve }` and give `Create` a `trust: LaunchTrust` field; widen
      `SessionFactory` in `crates/agent-service/src/session.rs` from
      `Fn(String, PathBuf)` to `Fn(String, LaunchOpts)` with
      `LaunchOpts { root, trust }` (design D4), keeping `LaunchTrust::Default`
      flag-free. Verify: `crates/agent-service/src/service.rs`'s two
      `Create { root }` literals and `testkit.rs` move to the new shape and
      `cargo test -p agent-service` is green.
- [x] 1.2 Carry the choice through the sessions view-model: `VmCreate { root,
      trust }`, `SessionsVm::create(root, trust)`. Verify: the agent-service vm
      tests assert a created session forwards the exact `LaunchTrust` it was
      handed, and `cargo test -p agent-service vm` passes.
- [x] 1.3 Add `fn launch_tail(trust: LaunchTrust) -> Vec<String>` in
      `crates/agent-service/src/rpc_io.rs` returning
      `pi_shell_rs::rpc::trust::launch_args()` followed by `--approve` only for
      `Approve`, and append it at all four entry points (`spawn`,
      `spawn_with_bin`, `spawn_with_bridge`, `spawn_with_bridge_and_bin`)
      **after** `bridge.args` (design D6), degrading to an empty tail plus one
      `log` line when the temp extension cannot be written. Verify: a new
      agent-service test drives both spawn shapes and asserts argv contains a
      second `-e <…>/pi-shell-trust-*.ts`, contains `--approve` only for
      `Approve`, and contains neither `--approve` nor `--no-approve` for
      `Default`.
- [x] 1.4 Extend `crates/agent-service/tests/bridge_injection.rs` argv
      forensics: the **first** `-e` must still resolve to the tool-bridge
      extension, the session must start, and the drop-still-unbinds assertion
      must hold. Verify: `cargo test -p agent-service --test bridge_injection`
      passes with both `-e` pairs asserted present.
- [x] 1.5 Make the test factories observe the choice: `crates/agent-service/src/
      testkit.rs` stub and `src/vm/test_sessions.rs:111/130` record
      `LaunchOpts.trust` so bin-level tests can assert what reached the factory.
      Verify: `cargo test --workspace sessions::` (or the create-path test names
      in `src/app.rs`) is green with a recorded-value assertion.

## 2. Declare the entries on project and worktree nodes

- [x] 2.1 In `crates/workspace-service/src/contract.rs` add
      `ACTION_AGENT_CREATE = "agent.create"` and
      `ACTION_AGENT_CREATE_TRUSTED = "agent.create_trusted"`, and append both
      descriptors — labels `+ agent` / `+ agent (trust)`, `checked: None`,
      `execution: ExecutedBy::View`, no children — to `project_actions()` and
      `worktree_actions()`. Verify: contract tests assert both row kinds carry
      exactly these two view-executed entries alongside their existing ones,
      and the pre-existing label-list assertions for project/worktree rows are
      updated rather than relaxed.
- [x] 2.2 Register both ids in `action_label()` so a failure can be named by id.
      Verify: `action_label_covers_declared_ids` grows from 9 to 11 entries and
      passes.
- [x] 2.3 Ensure neither id is handled as a service operation: `on_op` keeps no
      arm for them, so an invoke naming one is rejected with state, file, and
      handoff untouched. Verify: a service test invokes `agent.create` and
      asserts the failure notice names that id while `balabala.solutions.json`
      and the snapshot are byte-unchanged.

## 3. Wire the menu entries through the view and host

- [x] 3.1 Change `WorkspaceOverviewEvent::NewAgent(PathBuf)` to carry the
      trust choice, and route both menu entries through the existing funnel —
      activating `+ agent (trust)` dispatches with the trusted state set, and
      neither activation sends an invoke. Verify: extend the stub-host cases in
      `crates/workspace-service/src/view/panel_tests.rs` (the `dispatched`
      recorder at `panel_tests.rs:39/54` today holds no `NewAgent`) so a
      right-click on a project row and a worktree row yields two dispatched
      events with distinct trust states and zero recorded invokes.
- [x] 3.2 Keep `[+ agent]` working while the path is being rewired (it is
      removed in group 5). Verify: the four button-anchored `src/app.rs` tests
      (listed in 5.1) remain green at the end of this group.

## 4. Route creation at the app seam

- [x] 4.1 In `src/app.rs`, extend the event arm (`app.rs:1562`) and
      `create_agent` (`app.rs:673`) to take the trust choice and pass it to
      `domains.sessions.create(root, trust)`. Verify: a new app test activates
      each menu entry against a row whose root is outside the workspace and
      asserts the stub factory recorded cwd = that root with
      `Approve`/`Default` respectively, and that the session becomes active.
- [x] 4.2 Thread the choice through the production and test session factories in
      `src/vm/mod.rs:95-175` (`spawn_pi_session`, both
      `agent_session_factory` closures). Verify: `cargo test --workspace` is
      green and the create-path test in `src/app.rs:6862` (bad root) still
      reports the failure with no new row.
- [x] 4.3 Map the menu id to the trust choice in exactly one place — the view or
      the app arm, not both — so the descriptor id is the only routing key.
      Verify: renaming the label in a test does not change which variant is
      created (id-routed assertion, per `node-actions`).

## 5. Remove the button and sync the surrounding text

- [x] 5.1 Delete `build_new_agent_button` and its two call sites in
      `crates/workspace-service/src/view/mod.rs` (project block, worktree block),
      retiring the `new-agent-{root}` / `new-agent-label-{root}` ids and the
      `+ agent` test text. Verify: retarget the four code-anchored `src/app.rs`
      tests — `worktree_row_renders_sessions_and_new_agent_button` (4 anchors),
      `worktree_button_click_creates_session_with_worktree_root`,
      `workspace_overview_row_click_toggles_collapse`,
      `no_project_workspace_renders_add_solution_not_agent_button` — to
      menu-descriptor assertions (plus their doc-comment mentions), and
      `rg "new-agent-|build_new_agent_button" src crates` returns nothing
      outside archived change records.
- [x] 5.2 Update the prose that teaches the old gesture: the row-skeleton comment
      at `crates/workspace-service/src/view/mod.rs:10`, the `ProjectRow` /
      `WorktreeRow` collapse docs in `crates/workspace-service/src/vm/mod.rs`,
      `README.md`, and `Docs/glossary.md`. Verify: `rg "\[\+ agent\]"` finds
      matches only under `openspec/changes/archive/`.
- [x] 5.3 Log the upstream gap in `Docs/pending-decisions.md`: our own chrome
      cannot read trust state because `GPUIAgentTerminal` exposes no
      `trust_state()` passthrough, so the console status cell is the only
      surface until upstream adds one. Verify: the entry exists and design D7
      cites it.

## 6. Integration checks

- [x] 6.1 Clear the repo's gates for this diff. Verify: `cargo test --workspace`
      fully green, `cargo clippy --workspace --all-targets --locked` adds no new
      warning, `cargo build --release` still finishes with zero warnings, and no
      `#[allow(dead_code)]` was introduced on the widened seams.
- [x] 6.2 Headed smoke pass recorded beside the change (precedent:
      `openspec/changes/archive/2026-11-24-solution-overview/smoke-record.md`):
      in a directory with `.pi/` files and no stored trust decision, `+ agent`
      shows `project untrusted (/trust)` in the console while
      `+ agent (trust)` does not and loads the project resources; both sessions
      coexist side by side; `/trust` inside the console is still the way to make
      it stick. Verify: the record states both sessions' observable difference.
- [x] 6.3 Confirm hermeticity after the argv change: no test may depend on a
      real `pi` login or a native dialog. Verify: `cargo test --workspace`
      passes in a shell without `pi` on PATH for the suites that use stubs, per
      the `test-hermeticity` capability.

## Workflow follow-up

- Implement via `/opsx-apply`, keeping group 5 (button removal) last so every
  intermediate commit retains a working way to start a session.
- Rebase this change's `workspace-overview` delta and the
  `WorkspaceOverviewEvent` edits onto `solution-config-panel` if that change
  archives first (design R: overlapping files).
- Validate with `openspec validate --strict agent-launch-trust-menu` before
  archive; archive once the smoke record is in place.
