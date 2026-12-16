# Smoke record — solution-multi-project (task 4.2)

Environment: macOS (aarch64), scripted runs against the real code paths
(service handlers + real `balabala.solutions.json` I/O + real
`TerminalApp`/panel harness). Every scenario below is exercised by a named
test; the command to reproduce each is given.

Full regression: `cargo test --workspace` → **831 passed / 0 failed** (37
test targets).

> Not covered here: the headed GUI interaction itself (native `browse…`
> picker clicks, window gestures). `native_pick_folder` is gated to return
> `None` in test builds (`no-native-dialogs-in-tests`), so picker behaviour
> remains for a human pass on a display — same discipline as the previous
> changes in this repo.

## Scenario 1 — create a two-path solution

- Evidence:
  - `workspace_service::view::tests::create_submission_carries_name_and_all_paths_in_row_order`
    — panel submits `name` + both paths in **row order**; one submission.
  - `workspace_service::view::tests::path_rows_add_remove_and_each_precheck_gates_the_submit`
    — add-row/remove-row and every precheck flipping the submit gate.
  - `view::solution_config::tests::removal_gate_blocks_configure_and_names_the_session`
    — real `TerminalApp` creates `web` with two paths → two project rows.
  - `workspace_service::service::tests::smoke_two_path_lifecycle_and_legacy_convergence`
    — service appends the item; snapshot resolves 1 legacy + 2 new projects.
- **Outcome: PASS.** Solution row renders `web · simple` with `ui`-style
  project rows beneath, in list order.

## Scenario 2 — edit membership (add then remove)

- Evidence:
  - `workspace_service::service::tests::configure_paths_replace_by_value_and_omission_keeps_them`
    — `paths: Some(list)` replaces by value in the listed order (persisted +
    project rows follow), `paths: None` leaves membership untouched, same-value
    replay is a no-op (no `TreeChanged`).
  - `workspace_service::view::tests::edit_mode_dirty_gate_and_no_self_close`
    — edit panel prefills the list, a list edit opens the Save gate, one
    submission carries the **full** list, the tab stays open, closing without
    submitting sends nothing.
  - smoke test above — add a third path, then remove two and keep two; the
    persisted item matches after reload.
- **Outcome: PASS.**

## Scenario 3 — removal gate names a blocking session

- Evidence:
  - `workspace_service::vm::tests::removal_gate_blocks_only_sessions_under_removed_roots`
    — three-way coverage mirroring `worktree_gate`: root hit, worktree hit,
    other projects' sessions miss (+ Exited is blocking, unknown root passes).
  - `view::solution_config::tests::removal_gate_blocks_configure_and_names_the_session`
    — end to end through the real app: an **Exited** session anchored under
    the removed root blocks the submission; the notice names the session
    (`ghost/pi-1`) and the project; **no invoke** reaches the service (both
    stored paths and both project rows unchanged); after the session list is
    cleared the same form submits and only the kept path remains.
- **Outcome: PASS.** Strictness confirmed: `Exited` blocks exactly like
  `Running` (parity with the worktree gate).

## Scenario 4 — restart with a legacy solutions file

- Evidence:
  - `workspace_service::loader::tests::legacy_file_round_trips_to_the_new_shape`
    — legacy file (singular `path`, no `name`, explicit flag) → load → save
    → reload: projects identical, file carries `name` + `paths`, no `path`
    key, explicit flag preserved.
  - `workspace_service::loader::tests::legacy_item_without_flags_defaults_both_true`
    / `ambiguous_shapes_are_parse_errors` / `duplicate_names_and_paths_fail_the_load`
    — legacy fallbacks and the new structural rejections.
  - smoke test above step "restart": a **second** service rig reloads the
    same directory and produces an equal snapshot and equal items, with the
    file already converged (`"name"` + `"paths"` present, `"path":` absent).
- **Outcome: PASS.** No migration step; convergence happens on the first
  save after upgrade.

## Notes / follow-ups

- Hand-edited files are deliberately **not** gated at load (spec: the gate
  covers the configuration operation) — duplicate names/paths fail load with
  a structured error naming the value instead.
- Heading GUI pass (browse picker, tab gestures) pending a human run on a
  display; the picker-cancel path is covered by the test-build `None` shell.
