# Design

## Context

见 proposal.md「Why」。落地前值得记住的现状：

- 会话权威在 `crates/agent-service/src/service.rs` 的 `SessionHandle { id, name, root, status, busy, io }`；`name` = `foo/pi-1`，同时是复合身份的一半（`composite_id(root, name)`，`crates/contracts/src/shared.rs`）。投影 `SessionInfo` → workspace-service 的 `AgentRow` → 侧栏 `build_agent_row`。
- `crates/dialog/src/contract.rs` 现有 `DialogSpec::Input { default: String }` 与 `Answer::Input(String)`；`default_answer()` 被 VM 超时兜底和 view 的取消键共用（design D6：取消 = 送 default 字符串）。view 的「确定」发 `Answer::Input(当前文本)`。
- dialog 的发起器住在 `agent-service`（`DialogClient<DlgKey>` + `AgentMsg::DialogFb` + `DlgKey::Close` + `begin_close_confirm`）；GUI 侧 `dialog_wake` 泵只负责把 `Effect::Open/Close` 映射到 `DialogView`。GUI 目前没有自己的 dialog 发起口。
- 侧栏行菜单走声明式：`workspace-service` 的 `contract.rs` 提供 `ActionDesc`（`ExecutedBy::View` 的菜单项由面板折成 `WorkspaceOverviewEvent`），面板按快照同步构建菜单、点击经窄缝回落 `app.rs` 分派。agent 行目前没有右键菜单。

## Goals / Non-Goals

**Goals:**

- 显示名与身份彻底解耦：改显示名不触碰 `name`、`composite_id`、outbox/路由/配对表。
- Input 框的回执在类型上带判决位（确认/取消）与可选文本；取消/超时仍走同一默认反馈通路且互相不可区分。
- rename 成为 dialog overlay 在 GUI 的第一条真实使用方（overlay 开框 → 输入 → 回执 → 业务生效全走真路径）。
- 所有人类可读的会话点名处都用统一的有效显示名。

**Non-Goals:**

- 不迁移既有关闭/退出确认（`host::dialogs` 原生框）到 dialog 模块。
- 不改会话持久化（会话本身重启即丢）。
- 不做显示名唯一性校验、长度限制、审计历史。
- 不做书信面板 meta 行原始 opaque id 的本地化渲染。
- 不提供键盘快捷键（F2 等）入口。

## Decisions

### D1 显示名住在 agent-service 权威，身份字段一字不动

`SessionHandle` 增 `display_name: Option<String>`，`SessionInfo` 同步增同名字段。有效展示名规则集中在 `contracts::shared` 的一个纯函数（如 `SessionInfo::label(&self)` / `display_label(display_name, name)`）：`display_name`（trim 后非空）优先，否则回落 `name`。

- 备选（弃）：只在 workspace-service 或 UI 侧存一份覆盖表 —— 每次投影重发都要重新套用，且 `QueryAgents`、红条点名等跨域消费方看不到。
- 备选（弃）：把 `display_name` 直接写进 `name` —— 打断复合身份与既有书信路由（本 change 的由来）。

投影链不变：`core_rename` 改 `SessionHandle.display_name` 后走既有 `publish()` 全量快照，workspace/answer/handoff 自然读到新值。

### D2 Input 回执 = `{decision, Option<String>}`，`default` 改名 `prefill`

```rust
pub enum Answer {
    Confirm(bool),
    Input { decision: InputDecision, value: Option<String> },
}
pub enum InputDecision { Confirm, Cancel }

pub enum DialogSpec {
    Confirm { title: String, message: String, default: bool },
    Input   { title: String, message: String, prefill: String },
    Notice  { title: String, message: String },
}
```

- `default_answer()`：`Confirm → Answer::Confirm(default)`；`Input → Answer::Input { decision: Cancel, value: None }`；`Notice → None`。VM 的超时兜底与 view 的取消键继续共用这一个函数，「取消/超时不可区分」自动成立。
- `DialogSpec::Input` 的字段改名 `prefill`：它只喂 `ensure_input` 的初始文本，不再是回执值；留名 `default` 会误导。
- view 的「确定」发 `{Confirm, Some(原始文本)}`；「取消」/关框走 `default_answer()` 得 `{Cancel, None}`。**trim 与空串折 `None` 的规范化归发起方**（dialog crate 不放业务判断，与现有"业务键不进本 crate"同纪律）。

### D3 发起方放 agent-service（不是 app）

新增 `AgentMsg::BeginRename(SessionId)` + `DlgKey::Rename(SessionId)`，`begin_rename(id)` 与 `begin_close_confirm` 同形：查当前有效展示名 → `Input { prefill = 展示名 }`，30s 超时，`DlgKey::Rename(id)` 单键（同键重发覆盖撤旧由 `DialogClient` 负责）。回执臂 `on_dialog_fb` 按 `DlgKey::Rename(id)` 分派：`{Confirm, value}` → `core_rename(id, value)`；`{Cancel, _}` → 零动作；会话已不在 → 零动作。

- 备选（弃）：GUI/app 侧发起 —— `DialogClient::new(vm, me, wrap)` 要一个能 `tell` 回的 actor 身份，而 `TerminalApp` 是 entity 无 mailbox；为此新造 app 侧 actor 只为转一次调，且会话存在性与显示名真值都在服务侧。
- 备选（弃）：GUI 直接发 `Rename(SessionId, String)` 控制动词、弹框只是外壳 —— 那 Input 的取消/超时判定就要在 GUI 侧复刻，且失去"发起方只见回执"的闭环。

### D4 侧栏入口：agent 行声明式右键菜单

`workspace-service::contract` 增 `ACTION_AGENT_RENAME` 与 `agent_actions() -> Arc<[ActionDesc]>`（单项「重命名…」，`ExecutedBy::View`，同「配置…」口径：点击零 invoke）。面板 `build_agent_row` 按声明构建 `.context_menu`，点击发新 `WorkspaceOverviewEvent::RenameAgent(SessionId)`；`app.rs` 分派 → `domains.sessions.rename_prompt(id)` → sessions VM 新增 `VmRename`/`rename_prompt` → `agent.tell(AgentMsg::BeginRename(id))`。右键不触发行的 `on_select`（不切 active）。

`AgentRow.name` 继续承载展示用名字，但改填**有效展示名**（`SessionInfo::label()`），侧栏渲染零改动。

### D5 展示名冲刷范围收敛在"人类可读点名处"

- 侧栏 agent 行（经 `AgentRow`）
- `QueryAgents` → `AgentInfo.name` 改填有效展示名（转发弹窗候选）
- 关闭确认文案（`begin_close_confirm` 的 message）
- `answer.rs` / `handoff.rs` 红条与失败文案里的会话点名（它们手里有 `sessions_view`，按 `SessionId`/`find_session` 取 `label()`；找不到会话时仍回落 `display_name(from_id)` 的分段）
- 不改：书信面板 meta 行的 `from.id → to.id`（原始 opaque id 展示，非会话点名）。

### D6 重命名语义

`core_rename(id, value: Option<String>)`：trim 后空串/`None` → `display_name = None`（清回默认名）；否则写 `Some(trimmed)`。会话不存在 → 返回 `ControlErr`（仅日志，无 GUI 红条：发起路径已校验存在性，实际只在竞态窗口出现）。

## Risks / Trade-offs

- [`SessionInfo` 是多处构造的共享词汇（十余个测试构造点）] → 机械补 `display_name: None`；编译期穷尽检查兜底。
- [`Answer::Input` 改型会破坏 dialog 既有测试断言与 `default_answer` 用法] → 集中在 `crates/dialog` 与 `src/view/dialog/overlay_tests.rs`，按新语义重写断言（确认/取消/空提交/预填非回执值）。
- [弹框在途时会话被关闭，回执回来会话已不在] → `core_rename` 对未知 id 只记日志零动作，不 panic 不 publish 脏数据。
- [显示名可重名] → 纯展示字段，按设计接受；路由永远走复合身份。
- [改名后旧书信里固化的 `from.id` 仍显示旧名] → 书信 meta 展示的是 opaque id，本来不渲染会话显示名；红条点名在渲染时查当前投影，能拿到新名。
