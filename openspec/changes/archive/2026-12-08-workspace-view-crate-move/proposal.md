# Proposal: workspace-view-crate-move

## Why

workspace-kameo-migration D1 挂账的结构侧票：`workspace_overview`（761 行）
与 `solution_config`（434 行）是全仓最后两个未入 crate 的域 view —— 它们持
`WeakEntity<TerminalApp>` 与主 crate ui widgets（`TextTooltip`），宿主缝不
解耦就搬不动。asset/missive/cpp/agent 的 view 均已按"面板只表达语义"先例
住进各自 crate，workspace 两面板缺席使 250-crate 分层的 view 半边无法收口，
且每次面板改动都要穿 `TerminalApp` 类型（构造点/测试面被它钉死在 bin）。

## What Changes

- **两面板迁 crate**：`src/workspace_overview/` 与 `src/solution_config/`
  的面板本体（结构体 + 预检 + Render）迁 `crates/workspace-service/src/view/`
  —— 补全 workspace 的 asset 三块模板（service/ + vm/ 已在，view 本票到位）。
- **窄缝解耦（AssetHost 先例）**：面板不再持 `WeakEntity<TerminalApp>` 与
  `DomainHandles`，改持构造期注入的宿主 trait 句柄 ——
  `WorkspaceOverviewHost`（快照读 + 事件漏斗 + 右键动作转发）与
  `SolutionConfigHost`（树镜像预检 + 行内错误 + 提交缝）；**面板只表达语义，
  不触 `TerminalApp` 类型**。GUI 实现 `AppWorkspaceHost`（持
  `WeakEntity<TerminalApp>` + `DomainHandles`）落 `src/shell`，与
  `AppAssetHost`/`AppMissiveHost` 同形。
- **词汇与依赖改道**：面板内 `view_model_layer::` 再导出词汇改用
  workspace-service 自身词汇（`vm::` 行类型、`contract::` 节点 id/徽标键/
  树快照）与 `contracts::shared`（会话身份）—— 依赖方向保全
  （workspace-service 不得反向依赖 view-model-layer）。`TextTooltip`
  （唯一用户 = workspace-overview）随迁，`src/ui/widgets` 收口。
- **依赖入 crate**：workspace-service 增 `gpui-kit`（面板渲染，asset 同款
  features）与 `rfd`（表单 browse 对话框，版本与根包一致）。
- **留 bin 的面**：`impl TerminalApp { open_solution_config_tab,
  close_solution_config_tab }`（tab 账本操作，TerminalApp 是 bin 类型）、
  shell/registry 两处构造点改 host 注入、bin 侧集成测试
  （`solution_config/panel_tests.rs` 870 行 + app.rs workspace 面板测试）
  **原位零改写**（asset 5.5 先例：驱动 `TerminalApp` 的测试不进 crate）。
- **行为零变化**：渲染锚点、事件语义、预检/提交链、右键菜单逐字保留；
  测试期望值零改写，驱动缝适配逐条记 tasks.md 5.1。

## Capabilities

无 —— `.openspec.yaml` 声明 `skip_specs: true`（行为不变的纯结构重构，
无 spec 级差异；先例：solution-overview / asset-package-merge 等 7 票）。
不为过校验发明需求。

## Impact

- **crates/workspace-service**：+`view/`（两面板 + 窄缝 trait）、
  Cargo +`gpui-kit` +`rfd`；service/vm/contract 零触碰。
- **主 crate**：`src/workspace_overview/` 面板半边删除（事件枚举随面板迁
  出，app.rs 改 import 路径）；`src/solution_config/mod.rs` 收缩为薄壳
  （`impl TerminalApp` + 常量/类型 re-export + `#[path]` 挂原测试）；
  `src/ui/widgets.rs` 随迁；`src/shell/mod.rs` +`AppWorkspaceHost` 与两处
  构造点；`src/center/registry.rs` 构造点。
- **测试**：全仓测试期望值零改写（654 基线）；crate 侧新增面板自足冒烟
  （cpp 先例：以面板为根开窗，无需 TerminalApp —— 证明缝面完整）。
- **无行为/数据/持久化变化**；回滚 = revert 本 change。
