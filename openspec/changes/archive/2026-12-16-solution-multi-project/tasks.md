# Tasks

## 1. 契约与解析内核（workspace-service contract + loader）

- [x] 1.1 In `crates/workspace-service/src/contract.rs`, reshape
      `SolutionItem::Simple` to `{ name: String, paths: Vec<PathBuf>,
      register_to_asset_manager: bool, git_enabled: bool }`; split `path()`
      into `name()` and `paths()` (slice); update every construction and
      match site (contract tests, `valid_checker`, view tests). Verify:
      `cargo build -p workspace-service` compiles warning-free and
      `cargo test -p workspace-service contract` is green.
- [x] 1.2 In `crates/workspace-service/src/loader.rs`, add a raw DTO used by
      `parse_item` that accepts `paths` or a singular `path` (exactly one;
      both or neither is a parse error), derives a missing `name` from the
      first path's last segment, rejects an empty `paths`, and runs
      `strip_verbatim_prefix` per element. Verify: loader tests cover legacy
      singular `path`, name derivation, both-present and neither errors,
      empty-list error, and per-element prefix stripping
      (`cargo test -p workspace-service loader`).
- [x] 1.3 Add load-time uniqueness validation and `LoadError` variants
      `DuplicateName` / `DuplicatePath` carrying the offending value; run
      the ladder in order (shape -> legacy normalize -> uniqueness ->
      per-path existence -> expand) in `load_items`. Verify: loader tests
      reject duplicate names across items and duplicate paths within one
      list and across items, and each error carries the duplicate's value.
- [x] 1.4 Change `expand_item` to return `Vec<ProjectDesc>` — one per path,
      name = last segment, `is_git = root/.git && git_enabled`, in list
      order — and flatten at the call sites that want the flat set
      (project-tree snapshot, `on_delete_worktree` owner search). Verify:
      loader tests assert two paths yield two descs in order with per-root
      `is_git`, and `check_dag` stays on the empty edge set.
- [x] 1.5 Keep `save_items` serializing `SolutionItem` (now the new shape)
      and add a round-trip test: legacy file -> load -> save -> reload
      yields identical projects with the file carrying `name` and `paths`.
      Verify: the round-trip test passes under
      `cargo test -p workspace-service loader`.

## 2. configure 链路、身份与摘除门（contract + service + vm）

- [x] 2.1 Extend `ConfigureReq` with `paths: Option<Vec<PathBuf>>`
      (None = stored list untouched; Some = replace by value in order);
      extend the shared `configure_is_noop` to compare all three fields and
      apply the replace in `on_configure`'s single save+emit tail. Verify:
      service tests cover paths replace-by-value, omitted-list-untouched,
      and the repeated-request no-op (`cargo test -p workspace-service
      service`).
- [x] 2.2 Rekey solution identity to the name: node ids
      `solution://<name>` (`SolutionRow.id`, the configure target parser,
      edit-tab dedup key), the row label `name · simple`, and the collapse
      set's keys; update `vm` tests accordingly. Verify:
      `cargo test -p workspace-service vm` asserts the id form, the label,
      and that two solutions sharing a project basename stay distinct rows.
- [x] 2.3 Add the pure function `removal_gate(removed, projects, sessions)`
      next to `worktree_gate` (zero IO, canonical compare keys passed in):
      a removed root matches sessions under the project root or any of its
      registered worktree paths, any status including Exited, and returns
      the blocking (project, session) pair. Wire it into the configure
      submit path before send: on a hit, send no invoke and surface a
      notice naming the session. Verify: vm tests mirror the
      `worktree_gate` three-way coverage (root hit, worktree hit, other
      projects' sessions miss) and assert no invoke leaves the panel on a
      hit.
- [x] 2.4 Map `LoadError::DuplicateName` / `DuplicatePath` through the load
      reply and error dialog so the text names the duplicate, alongside the
      existing failure kinds. Verify: service load tests assert the reply
      carries the offending name or path and no partial tree is returned
      (`cargo test -p workspace-service service`).
- [x] 2.5 Update `Docs/pending-decisions.md` § solution 重命名/移动: record
      that the path-as-identity root cause is resolved by this change and
      narrow the entry to `name`-field rename. Verify: the entry no longer
      claims the path is an identity and names this change.

## 3. SolutionConfig 面板（workspace-service view）

- [x] 3.1 Build the shared path-list editor in the panel: one row per path
      (input + browse button + remove affordance + per-row prechecks —
      empty, existing directory, duplicate within the item and against
      existing solution/project roots) plus an add-row affordance. Verify:
      `crates/workspace-service/src/view/panel_tests.rs` covers add-row,
      remove-row, and each precheck flipping the submit gate.
- [x] 3.2 Rework create mode: a name input (prechecks: empty, duplicate
      against existing solution names) plus the path-list editor plus the
      two flag checkboxes; submission calls
      `create_solution(name, paths, register, git)` and closes on success.
      Verify: panel tests assert one submission appends one item with N
      paths in row order and the resulting rows appear in order; failed
      prechecks disable submission.
- [x] 3.3 Rework edit mode: name as a read-only row (identity), path list
      prefilled from the tree mirror with add/remove, dirty gate covering
      flags and the list, submission calling
      `configure_solution(node, register, git, paths)` and staying open.
      Verify: panel tests assert prefill, the dirty gate around list
      edits, a submission carrying the full list, and the unchanged
      behavior for a solution gone from the mirror.
- [x] 3.4 Grow the `SolutionConfigHost` seam
      (`create_solution` / `configure_solution`) with the `paths` argument
      and update the stub host in panel tests. Verify:
      `cargo test -p workspace-service view` compiles and passes with the
      new signatures.

## 4. 集成核对

- [x] 4.1 Fix app-side call sites (`src/`, `src/vm`, `src/project_model`
      comments) for the new `SolutionItem` shape and verify the full test
      suite passes: `cargo test --workspace`.
- [x] 4.2 Manual smoke against the spec scenarios: create a two-path
      solution, edit membership (add then remove), confirm the removal gate
      names a blocking session, restart with a legacy solutions file and
      confirm it loads and converges on the next save. Verify: a smoke
      record noting each scenario and its outcome is appended to this
      change.
