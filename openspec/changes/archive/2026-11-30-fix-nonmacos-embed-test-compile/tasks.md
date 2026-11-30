# Tasks

## 1. 移植与门控

- [x] 1.1 `src/app.rs` 测试模块 `drag_select` 可见性 `fn` → `pub(crate) fn`
      （design D4）。验证：`cargo check --all-targets` 0 errors
- [x] 1.2 移植 `render_reruns_on_selection_change_without_manual_render`
      （design D1/D3）：会话流换绿色模板（`write_restore_stub` +
      `.rpc_bin` + `create_session` + 等挂载），选区改真实拖选，
      **去掉 `cfg(not(macos))`**，保留"拖选后不调 `render()`、仅
      `run_until_parked` 即断言 `copy_disabled` 翻转"的 notify 链观测。
      验证：`cargo test render_reruns_on_selection_change` 本机（macOS）
      编译并全绿——编译即证明死符号（`inject_session`/`app.terminal`/
      `CellRange`）清除
- [x] 1.3 移植 `focus_outside_console_does_not_disable_copy`
      （design D1/D2/D3）：同款会话流与拖选；对照改三步翻转（前置灰 →
      拖选亮 → 焦点移 solution-overview 后仍亮）；popup 开合尾段保留为
      `cfg(not(macos))` 断言段，`open_edit_menu` fn 加同款 cfg（防
      macOS unused 警告）。验证：`cargo test focus_outside_console`
      本机编译并全绿；`rg "is_action_available|TerminalCopy" src/
      menu_tests.rs` 在主体段零命中（仅历史注释可留）

## 2. 集成核对

- [x] 2.1 死符号全仓清零：`rg "CellRange|CellPos|TerminalCopy|
      inject_session|app\.terminal\b" src/ crates/` → 零**代码**命中；
      注释中的历史引用按 task 1.3 口径豁免（恰 2 处 `///` 移植说明：
      menu_tests.rs:949 `CellRange`、:1023 `TerminalCopy`，均带"旧/已删"
      标注）。验证：代码行零命中 + 注释命中恰为该 2 处
- [x] 2.2 全量护栏：`cargo check --all-targets` 0 errors；
      `cargo test --workspace -- --skip repo_badge_follows_git_outcomes`
      0 failed（两移植测试计入全绿）。验证：两条命令输出如述
- [x] 2.3 cfg 尾段静态核对（design D5，本机无法交叉编译的补偿）：
      `open_edit_menu`/`open_menu_at` 在 cfg 段内引用的符号逐个 `rg`
      确认存在；确认两测试主体已无任何 cfg 门（本机编译即非 macOS
      编译的符号超集）。验证：符号清单全存在 + 主体零 cfg

## Workflow follow-up

- `openspec validate "fix-nonmacos-embed-test-compile"` → 0 failed
- 实现完成并经用户确认后：`openspec archive "fix-nonmacos-embed-test-compile" --yes`
- 单 commit（`fix:` 前缀）并推送；非 macOS 终验留待用户 Windows 机
  `cargo test -p balabala-agent-gui`（本机 gpui-pre 拒绝交叉编译）
