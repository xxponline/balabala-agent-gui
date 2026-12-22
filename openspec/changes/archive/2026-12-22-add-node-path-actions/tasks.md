# Tasks

## 1. 共享 reveal helper（D3）

- [x] 1.1 `crates/core-ui/src/lib.rs` 新增 `pub mod os`（`os.rs`）：`pub fn reveal_in_finder(path: &std::path::Path)` — `cfg(target_os = "macos")` 时 `Command::new("open").args(["-R", path])` 且忽略 spawn 错误，其余平台 no-op；附单测断言非 macOS 分支调用不 panic —— 验证：`cargo test -p core-ui` 通过
- [x] 1.2 `crates/asset-subsystem/src/view/mod.rs`：删私有 `reveal_in_finder`，`apply_effects` 的 `RevealPath` 臂改调 `gpui::gpui_kit::…`/`core_ui::os::reveal_in_finder`（按本 crate 既有 facade 别名写法）—— 验证：`cargo test -p asset-subsystem` 全绿（既有右键菜单 / 复制路径测试不受影响）

## 2. 契约声明（D1）

- [x] 2.1 `crates/core/src/contract/workspace.rs`：`project_actions()` 与 `worktree_actions()` 尾部 `extend` 复用 `crate::contract::asset::view_row_actions()` 的两项（id = `copy-path` / `reveal`，标签「复制路径」/「在 Finder 显示」，`ExecutedBy::View`）；既有项与顺序不动，`solution_actions` / `agent_actions` 不加 —— 验证：契约单测断言两个函数末尾两项 id/label/execution = View，且 `solution_actions` / `agent_actions` 不含这两个 id；`cargo test -p core` 通过

## 3. 视图执行（D2/D4/D5）

- [x] 3.1 `crates/workspace-subsystem/src/view/mod.rs`：`activate_view_action` 增 `row_path: &Path` 参数并新增两臂 —— `ACTION_COPY_PATH` → `cx.write_to_clipboard(ClipboardItem::new_string(path))`；`ACTION_REVEAL` → `core_ui::os::reveal_in_finder(path)`（零 invoke、无 notice）；两个调用点（`build_project_row` / `build_worktree_row`）分别传 `&root` / `&w.path` —— 验证：`cargo check -p workspace-subsystem` 通过，既有 `+ agent` 面板测试仍绿
- [x] 3.2 `crates/workspace-subsystem/src/view/panel_tests.rs`：照现有右键流程补测试 —— 右键 project 行与 worktree 行，菜单尾部列出「复制路径」「在 Finder 显示」；点「复制路径」后剪贴板 = 该行绝对路径（project root / worktree path）且 `host.invoked` 为空、未发 `dispatched` 事件；不点击「在 Finder 显示」项（只断言其列出）—— 验证：`cargo test -p workspace-subsystem` 通过

## 4. 回归

- [x] 4.1 全仓回归：`cargo test` 全绿（含 `test-hermeticity` 守卫），`openspec validate add-node-path-actions` 通过 —— 验证：命令执行结果
