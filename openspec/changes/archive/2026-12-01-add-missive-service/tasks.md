# Tasks

## 1. op-schema neutral crate

- [x] 1.1 Create `crates/op-schema` with `OpSpec { op, description, schema }`,
      `FieldError { path, message }`, and `validate<T: DeserializeOwned>`
      returning `Result<T, Vec<FieldError>>`; add serde/serde_json deps only —
      verify `cargo build -p op-schema` succeeds and unit tests cover valid
      input, a missing required field, and a wrong-typed field (each error
      naming its path)
- [x] 1.2 Add a test proving shape-only behavior: structurally valid JSON
      passes `validate` even when it would violate a domain invariant —
      verify the test asserts success at the validate layer (the invariant
      itself is enforced later by the service)

## 2. missive-service crate: contract and store

- [x] 2.1 Create `crates/missive-service` with `contract.rs`: request types
      (`CreateReq`, `UpdateReq`, `FinalizeReq`, `DeleteReq`, `ClaimReq`,
      `CompleteReq`) deriving Serialize/Deserialize + JsonSchema, the
      `MissiveContract` marker, `MissiveInfo`/`MissiveView` snapshot types, and
      `missive.*` kind constants; `UpdateReq` edits exactly title, content,
      from, to, solution, project (status moves only via claim/complete/
      finalize/delete) — verify `cargo build -p missive-service`
      and a test asserting `schemars::schema_for!(CreateReq)` produces a
      document listing every request field
- [x] 2.2 Implement `store/mod.rs`: `MissiveStore` trait (create, get,
      list_active, set_status, successor_of, delete_chain, update),
      `StoreError`, and the status enum with forward-only transition helper —
      verify unit tests for transition legality (new→processing→PhaseDone→Done
      accepted, every backward move rejected)
- [x] 2.3 Implement `store/sqlite.rs` (`rusqlite`, bundled): schema with
      `PRAGMA user_version` migration at open, table for missives (id
      autoincrement, title, content, from_type/from_id, to_type/to_id,
      status, solution, project, prev, created_at/updated_at) — verify tests
      round-trip a missive, reopen a temp DB and see data survive, and
      `delete_chain` removes tail plus all predecessors in one transaction
- [x] 2.4 Add `rusqlite` to workspace deps for the crate — verify
      `cargo build -p missive-service` and note the new download surface in
      the crate's Cargo.toml comment

## 3. missive-service: bus handler and invariants

- [x] 3.1 Implement `service.rs` handler for `missive.create`: validate
      predecessor exists, is `PhaseDone`, and has no successor; reject with
      explicit error otherwise — verify service tests for all four create
      rejection/acceptance cases from the spec (PhaseDone+no successor ok;
      predecessor in new, already-has-successor, unknown id all rejected with
      no row stored)
- [x] 3.2 Implement `missive.claim`, `missive.complete`, `missive.finalize`,
      `missive.delete` with forward-only status checks, tail-only finalize,
      and Done-only cascading delete — verify service tests: claim moves
      new→processing, complete skips processing, finalize rejects a missive
      with a successor or wrong status, delete on a three-missive chain
      removes all three, delete on a PhaseDone missive is rejected
- [x] 3.3 Implement off-handler execution: every store touch runs in
      `spawn_blocking`/`spawn_task`, the closure tells the service its own
      instance on completion, and the follow-up message applies the result —
      verify a test where a deliberately slow store write does not delay an
      unrelated request handled in between (asset-service offload test
      pattern)
- [x] 3.4 Implement the watch handshake and `missive.changed` push carrying
      the `Arc<[MissiveView]>` snapshot of `new`/`processing` missives
      (changed content re-publishes, identical view publishes nothing) —
      verify tests: subscriber receives snapshot after create, snapshot
      loses the chain after finalize, and no message is sent when an
      operation leaves the view unchanged; plus `missive.get_state`
      cold-start read
- [x] 3.5 Wire workspace scoping: store path resolves to
      `<workspace>/.balabala.missive.db`, switching workspaces switches
      stores — verify a test creates missives in workspace A, switches to B,
      sees an empty view, switches back, and sees A's missives

## 4. GUI wiring: service layer and right-slot panel

- [x] 4.1 Register the service in `src/service_layer.rs` bootstrap
      (`register_internal("missive", …)` + load + state subscription,
      contract name registered like asset/lua) — verify existing
      `bootstrap_loads_*`-style test extended to assert the missives service
      reaches `Available`
- [x] 4.2 Add the missive mirror + `submit_missive_*` methods and pump
      consumption of `missive.changed` in `service_layer`, with
      `notify_panels` fan-out — verify a service-layer test drives a create
      through the bus and observes the mirror update after pump
- [x] 4.3 Implement the missive panel in `crates/missive-service` (crate-held
      view, asset-overview shape): renders rows for `new`/`processing`
      missives with title, sender, recipient, status; empty state; render
      gated on the right dock being open; no filter controls — verify panel
      tests: active missives listed, `Done` missive absent, empty state shown
      with no missives, and rows update after a published change without
      restart
- [x] 4.4 Add the GUI host adapter for the panel in `src/shell/mod.rs`
      (snapshot read from the mirror, dock-open query) — verify
      `src/shell` bin-side integration test asserts the panel renders inside
      `TerminalApp` with a missive in the mirror

## 5. Right-slot tab group and View menu

- [x] 5.1 **Spike** (outcome: **no fallback needed** — gpui-component
      `render_tab_bar` takes the multi-panel branch whenever ≥2 panels are
      visible, independent of `title_bar=false`; each panel's `title()` feeds
      its tab. Verified by code inspection of `dock/tab_panel.rs` plus the
      shell test `right_dock_hosts_asset_and_missive_tabs_with_asset_active`,
      which asserts both tabs and the asset-active startup state. Focus on
      tab switch stays with the center tab (View-menu path explicitly
      refocuses it), so no wrapper panel)
- [x] 5.2 Update `src/shell::build` per the spike outcome so the right slot
      carries asset-overview and missive-view as tabs with asset active —
      verify a shell test asserts both panels are registered in the right
      dock and the asset tab is active at startup
- [x] 5.3 Add `Assets`/`Missives` View menu items in `src/menu.rs` with
      `on_action` listeners using the defer→window→weak-entity chain; handler
      reopens a closed right dock (`toggle_dock`) or selects the tab —
      verify menu tests: both items present in release build, selecting
      Missives with the dock closed reopens it, selecting with the dock open
      switches tabs without duplicating, items survive an unrelated menu
      rebuild

## 6. Debug section: schema-validated structured invocation

- [x] 6.1 Build the missive debug view in `crates/missive-service`: operation
      picker (from the `OpSpec` table), raw JSON textbox pre-filled with a
      per-operation template, Validate+Call, inline `FieldError` list —
      verify view tests: invalid JSON shows field errors and dispatches
      nothing, valid JSON dispatches and a service rejection renders as a
      visible error line
- [x] 6.2 Register the section in `src/debug::register_builtin` (lua-index
      three-line wiring pattern) with its host trait adapter in
      `src/shell/mod.rs` — verify `register_builtin_includes_*`-style test
      asserts the `missives` section is registered, and the debug panel test
      opens it as a center tab
- [x] 6.3 Cover create/update/delete/finalize through the section's
      validated path — `UpdateReq` accepts only title, content, from, to,
      solution, project (status moves only via claim/complete/finalize/
      delete): a created missive appears in the published view, a
      delete of a `Done` tail removes the chain, an invariant-violating
      create (predecessor in `new`) surfaces the service error with no row
      stored — verify these as section-level tests against a real service
      instance

## 7. Integration and spec verification

- [x] 7.1 Run the full workspace suite and lints — **evidence**: all
      missive-service (37) / op-schema (7) tests pass; `cargo test
      --workspace` yields 210/213 in the main crate with only the three
      pre-existing pi-shell test-scheduler failures
      (`embed_attach_mounts_component`, `unrelated_output_keeps_selection`,
      `worktree_button_click_creates_session_with_worktree_root`) —
      reproduced on a clean HEAD worktree, so not caused by this change.
      `cargo clippy -p missive-service -p op-schema --all-targets` is clean;
      workspace clippy's remaining warnings/`print_*` denials
      (solution-service/service-manager/lua/cpp/service-plugin) also
      reproduce at HEAD
- [x] 7.2 Verify spec scenarios end to end — **all automated**:
      restart-equivalent persistence
      (`service_tests::workspace_switch_changes_the_missive_set` reopens the
      DB and sees ids/statuses/`prev` links intact; `store::sqlite::
      data_survives_reopen`), workspace switch changes the missive set (same
      test), right dock close → View menu reopen restores both tabs
      (`shell::missives_tests::view_menu_entry_reopens_and_focuses_without_
      duplicating`, `view_menu_assets_entry_reopens_with_asset_tab`), View
      menu items present without build-profile gating
      (`menu_tests::view_menu_carries_right_slot_items` + rebuild-survival
      covered by the existing View-items equality assertion)
- [x] 7.3 Run `openspec validate add-missive-service --strict` — reports
      "Change 'add-missive-service' is valid" (exit 0)

## 8. Feedback follow-up: tab names + finished-missive view

- [x] 8.1 Name both right-dock tabs — `Panel::title()` was left at its
      "Unnamed" default, so the tab strip showed no useful labels.
      `AssetOverview` now titles itself 文件树 and `MissivesPanel` 书信 —
      verified in `shell::missives_tests::
      right_dock_hosts_asset_and_missive_tabs_with_asset_active`, which
      renders the frame and asserts both labels
- [x] 8.2 Publish a finished side in the snapshot —
      `MissiveSnapshot.finished` carries `PhaseDone`/`Done` missives, the
      store gains `list_finished`, and publishing compares both sides.
      Verified by `store::sqlite::tests::
      list_finished_contains_completed_statuses`,
      `service_tests::finished_side_carries_completed_missives`, and the
      updated finalize/mirror tests
- [x] 8.3 Add the panel "显示已完成 / 隐藏已完成" toggle — panel-local
      visibility over the finished side, no content filtering, rows stay
      live. Verified by `panel::tests::toggle_reveals_finished_missives`
      and `finished_only_view_skips_the_empty_state`
- [x] 8.4 Align planning artifacts — missive-service snapshot requirement,
      missive-view requirements/scenarios, proposal and design D10 updated
      for the two-sided view and the toggle; `openspec validate
      add-missive-service --strict` reports valid

## 9. Feedback follow-up: async reply refresh

- [x] 9.1 Make the missive debug section repaint when an async reply lands —
      the view now runs a 100 ms tick (lua-index precedent) that pulls the
      host's latest `(seq, OpResult)` and the published-view generation and
      calls `notify` on change, so "Validate & call" shows the outcome
      without a focus switch or extra redraw. Verified by
      `view::tests::result_lands_without_a_render_or_focus_change` (advances
      the clock with no render and asserts the reply was consumed) and the
      existing section-level tests
- [x] 9.2 Spec/design alignment — debug-console delta gains the
      "Section refreshes when async replies arrive" requirement and design
      D9 documents the tick; `openspec validate add-missive-service
      --strict` reports valid

## Workflow follow-up

- Archive the change after the project's review requirements are satisfied
  (`/opsx-archive`).
- Verify the archived result.
