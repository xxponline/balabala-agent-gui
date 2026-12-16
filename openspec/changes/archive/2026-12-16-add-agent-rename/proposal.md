# Proposal

## Why

agent 会话只能显示 `<project>/pi-N` 这个自动名，操作者无法给它起一个可读的显示名。改名不能动 `name` 本身——会话复合身份 `composite_id(root, name)` 是书信、提问、交接的路由词汇（spawn 时固化、投递侧重建比较），改它会打断既有书信的投递。所以需要一个与身份解耦的**独立显示名**，以及一条可用的重命名通路。

同时，dialog 模块的 `Input` 框还没有真正的 GUI 使用方，而它现在的回执形状 `Answer::Input(String)` 让「取消」只能靠送一个默认字符串来冒充（发起方分不清取消与确认，想区分就得拿"写回旧值"当 no-op）。需要一个结构上就带判决位的输入回执：`{Confirm|Cancel, Option<String>}`，取消/超时的默认反馈固定为 `{Cancel, None}`。rename 正好是这条通路的首个真实使用方，也是 dialog overlay 在 GUI 侧的第一条真实路径（关闭确认目前仍走原生框）。

## What Changes

- **dialog 模块 Input 反馈改型**：
  - `Answer::Input` 从 `String` 改为 `{ decision: Confirm|Cancel, value: Option<String> }`；
  - `DialogSpec::Input.default` 改名 `prefill`（输入框预填文本，不再是回执值）；
  - Input 的默认反馈固定为 `{Cancel, None}`（取消 / 关框 / 超时走同一 `default_answer()` 通路，仍彼此不可区分）；`Confirm.default: bool` 不动。
- **agent 实体新增显示名**：`SessionHandle` / `SessionInfo` 增 `display_name: Option<String>`，展示名 = `display_name` 否则回落 `name`；身份 `name` 与 `composite_id` 逐字不变。
- **重命名动词与弹框**（发起方 = agent-service，沿用 `BeginCloseConfirm` 的落点）：
  - `AgentMsg::BeginRename(SessionId)` + `DlgKey::Rename(SessionId)`，发起 `DialogSpec::Input { prefill = 当前展示名 }`；
  - 回执臂：`{Confirm, Some(text)}` 写入显示名（trim、空串折 `None` = 清回默认名）、`{Cancel, _}` 零动作；改后 publish 投影。
- **侧栏入口**：solution-overview 的 agent 行增右键菜单项「重命名…」，经新增 `WorkspaceOverviewEvent::RenameAgent(id)` 转到 app → sessions 域 → 服务。
- **展示名冲刷**：侧栏 agent 行、`QueryAgents` 候选（转发弹窗）、关闭确认文案、answer/handoff 红条点名改用展示名；书信面板 meta 行的原始 opaque id 不动。
- 不落盘：会话本身重启即丢（`pending-decisions` 既定），显示名随会话生命周期，仅内存态。

## Capabilities

### New Capabilities

（无——display name 与重命名归 `agent-service` 的会话契约，入口归 `workspace-overview` 的行交互，输入回执改型归 `dialog`。）

### Modified Capabilities

- `dialog`: `Answer::Input` 反馈形状改为 `{Confirm|Cancel, Option<String>}`；Input 规格的 `default` 改作 `prefill`、默认反馈固定为 `{Cancel, None}`；超时/取消的默认反馈口径随之调整。
- `agent-service`: 新增「会话显示名与重命名」需求（显示名与复合身份解耦、重命名经 Input 弹框确认后生效、取消/超时零动作）。
- `workspace-overview`: 「Agent item display」改为优先显示自定义显示名；新增 agent 行右键「重命名…」入口需求。

## Impact

- `crates/dialog`：`contract.rs`（`Answer` / `InputDecision` / `DialogSpec::Input.prefill` / `default_answer`）、`view/mod.rs`（submit 带 Confirm 判决）、相关测试。
- `crates/contracts/src/shared.rs`：`SessionInfo` 增 `display_name`（多处以构造点同步更新，含测试）。
- `crates/agent-service`：`contract.rs`（`AgentMsg::BeginRename`、`AgentInfo` 展示名）、`service.rs`（`SessionHandle.display_name`、`DlgKey::Rename`、`begin_rename`、`on_dialog_fb` 分支、`core_rename`、`core_query`）、`vm/mod.rs`（`VmRename` 命令口）。
- `crates/workspace-service`：`vm/mod.rs`（`AgentRow` 用展示名 + agent 行动作描述符）、`contract.rs`（`ACTION_AGENT_RENAME`）、`view/mod.rs`（重命名菜单项 + `RenameAgent` 事件）。
- `src/app.rs`：`RenameAgent` 事件分派。
- `src/vm/answer.rs`、`src/vm/handoff.rs`：红条点名改用展示名。
- 不改动：`name` 命名规则（`pi-N` 计数）、`composite_id`、书信/提问/交接路由、`host::dialogs` 既有原生框路径。
