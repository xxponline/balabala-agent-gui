# Design

## Context

**断链清单**（静态实锤，四符号全仓零定义）：

| 符号 | 现状 | 引用点 |
|---|---|---|
| `agent_service::terminal::{CellPos, CellRange, TerminalCopy}` | 模块删于 embed group4 | 两测试的选区直赋 + 可用性对照 |
| `app.terminal`（Entity 字段） | 改名 `console_surface` | 两测试的 `t.selection = ..` |
| `inject_session` | helper 删于 group5 清扫 | 两测试的会话建立 |

cfg 机制：`#[cfg(not(target_os = "macos"))]` 的函数体在 macOS **只 parse
不 type-check**——这是本机 475 绿全程照不到断链的原因。`gpui-pre` 构建脚本
在 macOS 拒绝为 Windows 目标跑（exit 101），无法本机交叉实证。

**反向对照的语义变迁**（旧对照必死的原因）：`Window::is_action_available`
沿**当前焦点的派发路径**找 action listener（gpui-pre `key_dispatch.rs`）。
旧架构 Copy 监听挂 terminal pane（Terminal context）→ 焦点在外 = 路径无
listener = false，对照成立。新架构（embed group5 单通路）：gpui-base
`Root::render` 注册 `.on_action(on_action_copy)` 于根元素（root.rs:258）+
根 context 绑 cmd-c/ctrl-c——根节点对**任意**焦点都在路径上 →
`is_action_available(&Copy)` **恒真**，旧对照 `assert!(!available)` 必失败。

**选区建立的现行方式**：gpui-pre 无公开 TextSelection setter（仅
`notify_text_selection_changed`），窗口选区只能由交互建立。本仓绿色模板
（`copy_disabled_follows_selection`，全平台 475 绿成员）：
`write_restore_stub(&root, ..)` → `.rpc_bin` → `test_sessions::create_session`
→ 等挂载 → `gpui_kit::base::test_support::texts(window)` 定位消息文本
bounds → 拖选事件序列。`write_restore_stub` 产出的消息含可选文本，拖选
即可建立窗口选区——旧测试的假坐标 `CellRange{row0, col0..4}`（指向空网格）
不再需要，也无从建立。

**观测点不变**：`copy_disabled(cx)` 读 `GlobalState::appMenus` 的 Edit/Copy
灰显，仅在 `TerminalApp::render` 的 `rebuild_menus` 更新——这正是两个被测
机制（notify 链、焦点不参与）的观测面，与平台无关。

## Goals / Non-Goals

**Goals:**

- 非 macOS `cargo test` 恢复编译（断链四符号清零）
- 两场景恢复守卫：notify→重渲链（Test A）、焦点外移不灰显（Test B，spec
  `app-menu-bar` 存活场景）
- **本机可验证**：移植后两测试在 macOS 编译运行（去 cfg 是手段——编译即
  证明死符号清除，运行即证明移植正确）

**Non-Goals:**

- 不改产品运行时行为（一切改动在 `#[cfg(test)]`/测试文件内）
- 不动其余 cfg 测试（L54 `windowed_menu_bar_renders_above_dock`、L1051
  `register_then_rebuild...`、menu.rs cfg 局部绑定——已逐一核查符号健康）
- 不给 `TextSelection` 加测试 setter（改框架 API，越界）
- 不处理 `Docs/pending-decisions.md` 的 `SidebarEvent` 陈旧引用（另案，
  属 solution-overview 改名未对齐）
- 不改 spec（`skip_specs: true`）

## Decisions

**D1 选区建立 = 复用绿色模板拖选**，不加 setter。备选：给 gpui-pre 加
`set_selection` 测试 API —— 否决（改框架、为测试开产品面）。拖选与产品
路径同构（真实鼠标序列 → 框架选区），断言更强。

**D2 反向对照重设计**：旧 `is_action_available(&TerminalCopy)==false`
作废（恒真无区分度，见 Context）。新对照 = 测试内自带翻转：
① 前置无选区 → `copy_disabled == true`（钉住灰显可为真，断言非恒假）
② 拖选 → `false`（灰→亮翻转，钉住读数是活的）
③ 焦点移至 solution-overview → **仍 `false`**（spec 场景本体）
翻转在①②完成、③只加焦点变量——任何"灰显加焦点门"的回退实现都会在③失败。
备选：焦点在外时再翻转一次选区 —— 否决（清选区需点击 console，焦点必然
回移，破坏被测状态；gpui 无程序化清选区 API）。

**D3 cfg 处置分而治之**：
- Test A **去 cfg**：无 popup/可用性依赖，纯 GlobalState 观测 → 全平台跑，
  本机即验证；
- Test B **主体去 cfg + popup 尾段保留 cfg**：核心断言（①②③）全平台；
  `open_edit_menu`（窗口内 popup，仅非 macOS 存在的递送路径）保留为
  `cfg(not(macos))` 尾段，`open_edit_menu` fn 同步加 cfg（否则 macOS
  unused 警告）——保住 win-in-window 的 popup 覆盖（GlobalState → popup
  快照链），与原设计 D2 的接受代价一致。

**D4 `drag_select` 升 `pub(crate)`**：app.rs `pub(crate) mod tests` 内的
拖选 helper（5.3 恢复），menu_tests 复用避免三份内联样板。备选：menu_tests
再抄一份内联拖选（40 行 ×3）—— 否决（样板漂移）。

**D5 验证策略（承认本机局限）**：
1. 本机：两测试去 cfg 后在 macOS **编译 + 运行** —— 编译证明死符号清零，
   运行证明移植正确（这是本机能拿到的最强证据）；
2. 静态：`rg` 四死符号全仓零命中；cfg 尾段内符号逐个存在性核查；
3. 终验：非 macOS 编译/运行在用户 Windows 机（本机 `gpui-pre` 构建脚本
   拒绝交叉编译——记录该局限，不假装已验）。

## Risks / Trade-offs

- [拖选坐标依赖文本渲染] → 完全复用绿色测试同款定位（`texts()` 找
  `q0|a0`），同一 stub 同一渲染路径，风险已被 475 绿背书
- [Test A 在 macOS 首跑行为差异] → 断言只读 GlobalState 与菜单重建链，
  无平台分支；若 macOS 语义有异，正是要去 cfg 的理由——失败即发现
- [`open_edit_menu` cfg 后 macOS 无该 helper 覆盖] → 窗口内 popup 本身
  仅非 macOS 存在（macOS 走原生 set_menus），原状如此，非本次收缩
- [非 macOS 终验不在本机] → D5 明示；Windows 机一次 `cargo test -p
  balabala-agent-gui` 即闭环

## Migration Plan

单 commit（`fix:` 前缀，纯测试），无部署序列；回滚 = revert。与
`align-docs-post-embed`（docs commit）互不触碰，先后独立。

## Open Questions

（无——D1–D5 已定死，实施无待决点）
