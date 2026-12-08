# Design: workspace-view-crate-move

见 proposal.md 的 Why/What。本文只定 HOW。

## Context

- **两面板的缝面**（勘察实录）：
  - `src/workspace_overview/mod.rs`（761 行）：`app: WeakEntity<TerminalApp>`
    （6 变体事件漏斗 `on_workspace_overview_event` + `invoke_solution_action`
    + `snapshot()` 三读）、`handles: DomainHandles`（save_error/notice/ws_view
    三读）、`crate::ui::widgets::TextTooltip`（全仓唯一用户）、
    `view_model_layer::` 再导出词汇（行类型/节点 id/徽标键/会话身份）。
  - `src/solution_config/mod.rs`（434 行面板半边）：`app`+`handles`
    （`prechecks()` 读树镜像、`submit()` 走 `request_create_solution`、
    render 读行内错误）、`Prechecks::compute` 内联 `fs::metadata`
    （既有 view 同步 IO 口径）、`impl TerminalApp { open/close_
    solution_config_tab }`（tab 账本操作）。
- **先例**（本仓既定形状）：`AppAssetHost`/`AppMissiveHost`（src/shell）——
  面板持 `Arc<dyn XHost>`，"面板只表达语义，不触 `TerminalApp` 类型"，
  GUI 实现持 `WeakEntity` + `DomainHandles`；cpp 面板 crate 侧冒烟 =
  "以面板为根开窗，无需 TerminalApp"。
- **依赖方向硬约束**：view-model-layer → workspace-service 已存在 ⇒
  workspace-service **禁**反向依赖 vml；面板词汇必须改道 crate 自身单源。
- **测试面**：`solution_config/panel_tests.rs`（870 行）与 app.rs 的
  workspace 面板测试全部驱动 `TerminalApp`（bin 集成测试，asset 5.5 先例
  原位保留）；构造点仅两处（`src/shell/mod.rs:354`、`src/center/
  registry.rs:226`）。

## Goals / Non-Goals

- **Goal**：两面板入 `workspace-service/src/view/`，窄缝解耦完成，bin 侧
  只剩构造/接线/集成测试；行为零变化（期望值零改写）。
- **Non-Goal**：不动 service/vm/contract 与任何数据通路；不改面板渲染/
  锚点/文案/焦点纪律；不迁驱动 `TerminalApp` 的 bin 测试；不做阶段 4
  （Router/vml 消亡）；不顺手把 `Prechecks` 的同步 `fs::metadata` 改异步
  （既有 view IO 口径，本票零行为）。

## Decisions

**D1 一票两面板，刀口 = 宿主缝解耦。**
备选"两票分迁"被否：两面板共用同一 host 载体、同一依赖基座与同一构造
接线面，拆票把接线改两遍；挂账原文即点名一对。备选"只迁
workspace_overview"被否：solution_config 同持两缝，留一个等于缝没收完。

**D2 窄缝形状：两个 trait + 一个 `AppWorkspaceHost`（asset 同形）。**

```rust
// crates/workspace-service/src/view/mod.rs
pub trait WorkspaceOverviewHost: Send + Sync + 'static {
    fn sidebar_snapshot(&self, cx: &App) -> SidebarSnapshot;      // 三读合一
    fn dispatch(&self, ev: WorkspaceOverviewEvent, window: &mut Window, cx: &mut App);
    fn invoke_solution_action(&self, node: &str, action_id: &str,
                              label: &str, checked: Option<bool>, cx: &mut App);
}
pub trait SolutionConfigHost: Send + Sync + 'static {
    fn tree_view(&self, cx: &App) -> Option<TreeSnapshot>;        // 预检读源
    fn form_error(&self, cx: &App) -> Option<String>;             // 行内错误
    fn create_solution(&self, path: PathBuf, register: bool, git: bool, cx: &mut App);
}
```

- GUI 实现 `AppWorkspaceHost { app: WeakEntity<TerminalApp>, handles:
  DomainHandles }` 落 `src/shell`（与 `AppAssetHost` 逐字同形），**一个
  载体实现两 trait**（字段相同，省重复）。
- `WorkspaceOverviewEvent` 枚举随面板迁 crate（载荷 `PathBuf`/`SessionId`
  全 crate 可命名）——备选"枚举留 bin、trait 摊 6 个方法"被否：枚举是
  漏斗的既有语义单元，随迁后 bin 只改一行 import。
- `sidebar_snapshot` 三读合一而非三方法：保住旧 `snapshot()` 一帧一致
  取值的形状（一锤拿全，render 无需三次 upgrade）。
- 备选"面板直接收闭包集"被否：trait 是本仓四面板既定形状（一致性 +
  host 侧可诊断）。

**D3 词汇改道与依赖基座（方向保全）。**
面板内 vml 路径逐条改 crate 单源：行类型 `view_model_layer::{AgentRow,
ProjectRow, SolutionRow, WsView, WorktreeRow}` → `crate::vm::{…}`；
`RepoState`/`project_node_id`/`badge_key`/`TreeSnapshot`/`create_is_noop`
→ 定义点单源（`crate::contract` 或 `crate::loader`，实施按定义落位）；
会话身份 → `contracts::shared`；`TabKind`/`TabKey` 仅出现在留 bin 的
`impl TerminalApp` 内（不入 crate）。Cargo：workspace-service 增
`gpui-kit = { version = "0.9.0", features = ["syntect"] }`（asset 逐字
同款，dev 加 `test-support`）与 `rfd = "0.15.0"`（与根包同版同编译单元）。

**D4 留 bin 的刀口 = "TerminalApp 类型与账本"。**
- `impl TerminalApp { open_solution_config_tab, close_solution_config_tab }`
  留 `src/solution_config/mod.rs` 薄壳（操作 TerminalApp 的 tab 账本，
  bin 类型 crate 不可 impl）；薄壳同时 re-export
  `SolutionConfigPanel`/`Prechecks`/`SOLUTION_CONFIG_TAB_KEY` —— bin 内
  既有 `crate::solution_config::X` 引用零改；`#[path = "panel_tests.rs"]`
  原位挂载。
- `src/workspace_overview/` 目录整删（app.rs 两处 import 改
  `workspace_service::view::…`，main.rs mod 声明删）。
- 构造点两处改 host 注入：shell `WorkspaceOverviewPanel::new(host, cx)`、
  registry `SolutionConfigPanel::new(host, window, cx)`。
- `TextTooltip` 随迁 `view/`（唯一用户），`src/ui/widgets` 收口（mod.rs
  按余量缩编或退役，实施按内容定）。

**D5 测试策略：bin 零改写 + crate 自足冒烟。**
- 既有测试期望值零改写：panel_tests/app.rs 面板测试驱动 TerminalApp，
  原位不动（构造经 shell/registry，不直接点名面板构造器）。
- crate 侧新增两枚自足冒烟（cpp 先例）：以面板为根开窗 + render，host
  用桩实现 —— 证明缝面完整（搬完的面板离开 TerminalApp 可活）。
- 驱动缝/构造签名例外逐条记 tasks.md 5.1。

**D6 不动面。** `Prechecks::compute` 的同步 `fs::metadata` 原样随迁
（view 同步 IO 口径，非 VM 零 IO 纪律管辖）；渲染锚点/文案/焦点纪律
（面板不抢焦点、点击交还终端）逐字保留；vml/服务/VM/数据通路零触碰。

## Risks / Trade-offs

- [循环依赖（crate 反向摸 vml）] → D3 词汇改道 + `grep -rn
  "view_model_layer" crates/workspace-service/src/view/` 为空的门；
  `cargo check -p workspace-service` 独构先行。
- [gpui-kit/rfd 版本或 feature 漂移] → 与 asset/根包逐字同版同 features
  （Cargo 注释同款强调同一编译单元）。
- [构造签名变化漏改] → `rg "WorkspaceOverviewPanel::new|
  SolutionConfigPanel::new"` 收口到两处 + 全量 `cargo test`。
- [bin/crate 测试边界破坏（crate 测试反依赖宿主）] → panel_tests 保持
  `#[path]` 挂 bin；crate 冒烟只用桩 host，不 import bin 类型。
- [薄壳残留半吊子（面板搬了但引用没断干净）] → 5.1 grep 审计：
  `WeakEntity<TerminalApp>` 在 `workspace-service/src/view/` 为零、
  `src/workspace_overview/` 目录不存在。

## Migration Plan

1. 依赖基座：workspace-service Cargo +gpui-kit/+rfd；`view/` 骨架与两
   trait 落位（先空壳过 `cargo check -p workspace-service`）。
2. workspace-overview 迁移：面板本体 + `WorkspaceOverviewEvent` +
   `TextTooltip` 入 crate，词汇改道，`WorkspaceOverviewHost` 生产实现 +
   shell 构造点接线。
3. solution_config 迁移：面板 + `Prechecks` 入 crate，`SolutionConfigHost`
   实现 + registry 构造点接线；bin 薄壳收口（impl TerminalApp + re-export
   + 测试挂载）。
4. bin 清场：`src/workspace_overview/` 删除、`src/ui` 收口、import 改道、
   grep 门（缝面/目录/旧路径零残留）。
5. crate 冒烟钉：两面板自足 render 测试（桩 host，cpp 先例）。
6. 门禁：断言零改写审计（5.1）、全量测试 ×2、`clippy --locked`、
   `cargo build` 零警告、`openspec validate`、HEAD worktree 场景对照
   （overview 渲染/折叠/agent 行 + 表单预检/提交 四组）。
7. 回滚 = revert 本 change（纯结构平移，无数据/持久化格式变化）。

## Open Questions

（无 —— `create_is_noop` 等词汇的定义点落位是实施细节，不改方法与任务
拆分；`src/ui` 余量按内容在 task 4.x 就地判定。）
