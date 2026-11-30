# Proposal

## Why

`embed-gpui-agent-terminal` 删旧渲染层时漏改了 `src/menu_tests.rs` 里两个
`#[cfg(not(target_os = "macos"))]` 测试（仅非 macOS 编译）：它们仍引用已删
的 `agent_service::terminal::{CellPos, CellRange, TerminalCopy}`、已改名的
`app.terminal`（现 `console_surface`）、以及已删 helper `inject_session`。
macOS 因 cfg 剔除从不 type-check 这两个函数体，本机全绿掩盖了断链——在
Windows 机上 `cargo test` 会直接编译失败。静态实锤：四个符号全仓零定义
（`gpui-pre` 构建脚本拒绝在 macOS 交叉编译，无法本机实证非 macOS 编译）。

附带覆盖缺口：spec 场景 **Focus outside the console does not disable Copy**
（`app-menu-bar`，存活）的唯一测试就是坏的 `focus_outside_console_does_not_
disable_copy`；全平台的 `copy_disabled_follows_selection` 无焦点外移步骤。

## What Changes

- **`render_reruns_on_selection_change_without_manual_render` 移植**：
  会话流换成现行绿色模板（`write_restore_stub` + `.rpc_bin` +
  `test_sessions::create_session`），选区改由**真实拖选**建立（旧
  `t.selection = CellRange{..}` 直赋已无对应 API——窗口选区无公开 setter），
  并**去掉 cfg** → 全平台编译运行（其观测点 `copy_disabled` 纯读
  GlobalState，与平台无关）
- **`focus_outside_console_does_not_disable_copy` 移植 + 对照重设计**：
  同款会话流与拖选；**反向对照作废重立**——旧对照 `is_action_available
  (&TerminalCopy) == false` 在新架构下恒假失败（Root 级 `on_action_copy`
  listener 对任意焦点都在派发路径上，`is_action_available` 恒真），改为
  测试内自带翻转（前置灰 → 拖选亮 → 焦点外移仍亮）；popup 开合尾段保留为
  `cfg(not(macos))` 段（窗口内 popup 仅非 macOS 存在），`open_edit_menu`
  同步加 cfg 门控避免 macOS unused 警告
- **`drag_select` 升 `pub(crate)`**：menu_tests 复用 app.rs 测试模块的
  拖选 helper，避免第三份内联拖选样板
- 零产品行为变更（纯测试；`drag_select` 可见性在 `#[cfg(test)]` 模块内）

## Capabilities

### New Capabilities

（无）

### Modified Capabilities

（无——纯测试修复，spec requirement 零变化；`.openspec.yaml` 已声明
`skip_specs: true`）

## Impact

- `src/menu_tests.rs`：两个测试移植 + `open_edit_menu` cfg 门控
- `src/app.rs`：`drag_select` 可见性 `fn` → `pub(crate) fn`（test 模块内）
- 非 macOS `cargo test` 恢复编译；`app-menu-bar` 焦点外移场景恢复守卫
- 不影响：spec、产品运行时行为、其余 cfg 测试（L54/L1051 已核查健康）
