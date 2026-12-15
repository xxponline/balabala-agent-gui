# Proposal

## Why

书信面板（右槽 missive-view）的行目前只有左键打开链详情，没有任何右键
入口；而 solution-overview、asset-overview 的行都带右键菜单（服务声明
描述符 → 视图构建菜单）。操作者在书信行上右键得不到任何反馈，后续想给
行加操作也没有挂载点。

## What Changes

- `MissiveInfo`（missive-service 契约的视图行）新增
  `actions: Arc<[ActionDesc]>`：由契约函数声明唯一一条 `打开` 动作
  （`ExecutedBy::View`），随发布快照下传 —— 菜单构建零往返，
  solution-overview / node-actions 同款形态。
- 书信面板的行（活跃侧与已完成侧 alike）右键弹出上下文菜单，菜单项
  完全来自行携带的描述符；当前版本只有一条 `打开`。
- 激活 `打开` 提交与左键完全相同的开链详情意图（`MissiveHost::open_missive`），
  不发任何服务操作、不改面板显示。
- 左键行为、行显示内容、已完成开关均保持不变。

## Capabilities

### New Capabilities

- （无）

### Modified Capabilities

- `missive-service`: 发布的书信视图行 SHALL 携带一条 view-executed 的
  `打开` 动作描述符（label 归服务、随快照下传、无 round trip）。
- `missive-view`: 新增行右键菜单要求 —— 右键书信行 SHALL 从快照携带的
  描述符构建菜单（唯一一条 `打开`），激活它 SHALL 与左键提交同一开链
  意图且不产生任何服务操作。

## Impact

- 代码：
  - `crates/missive-service/Cargo.toml`：新增零依赖 `contracts` 路径依赖
    （`ActionDesc`/`ExecutedBy` 的中立来源，asset/workspace 同款）。
  - `crates/missive-service/src/contract.rs`：`MissiveInfo.actions` 字段 +
    声明函数（共享 `OnceLock`，asset `view_row_actions` 同款）。
  - `crates/missive-service/src/service/mod.rs`：`From<Missive> for MissiveInfo`
    单一收口点填充 `actions`（发布快照与链读回执同源填充）。
  - `crates/missive-service/src/view/panel.rs`：`missive_row` 挂
    `.context_menu()`（gpui_kit `ContextMenu`/`PopupMenuItem`，
    workspace view 同款），点击走既有 `MissiveHost::open_missive` 缝。
- 测试：`crates/missive-service/src/view/panel_tests.rs`（右键 → 单项
  `打开` → 点击 → `opens` 收到该 id）、`contract.rs` 契约面测试、
  `crates/detail-content/src/test_fixtures.rs` 及 debug/panel 测试的
  `MissiveInfo` 构造点补 `actions` 字段。
- 不影响：detail-content 书信链 viewer（链节点不渲染菜单，忽略该字段）、
  左键开签路径、missive 状态机与存储、任何服务 invoke 通路。
