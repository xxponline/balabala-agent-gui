# Proposal

## Why

交接书信（`handoff_to_implement`）的转发交互现状有三处偏差：选择目标会话是在书信面板内的自制 popup（`ForwardPopup`），而不是经 dialog 模块的统一弹框；无可用会话时只给一行空文案；转发流程横跨 bin（`HostForwardPort`）与面板宿主，且依赖转发时去读 workspace 树展开 worktree。需要把交互改成 dialog 模块的 messagebox / 单选框，并把整条转发编排收口到书信域，同时把"会话归属哪个 project"在创建时定下来，切断转发流程对 workspace-service 的依赖。

## What Changes

- **会话元数据落归属**（BREAKING：`Create` / `LaunchOpts` / `SessionInfo` 增位置信息）：
  - `contracts::shared::SessionLocation { solution, project, worktree, working_dir }`；
  - 会话创建时由工作区视图带上归属并存入 `SessionHandle`，随投影送达；
  - `AgentFilter` 去掉 `worktrees`，`QueryAgents` 直接按会话记录的 `project` 过滤；
  - handoff 工具写 `missive.project` 直接用会话归属，bin 的 `OwnerResolver`/`OwnerSlot` 与 `resolve_forward_scope` 退役。
- **dialog 模块扩框型**：
  - `Notice` 增加 `MessageLevel { Info, Warning, Error }`（仍无反馈、无超时钟）；
  - 新增 `DialogSpec::Select`（一列单选项：显示 label + 隐藏 id，底部 confirm / cancel），回执 `Answer::Select { Confirm, Some(id) }` / `{ Cancel, None }`，取消/超时默认 `{ Cancel, None }`，未选中时 confirm 不生效；
  - overlay 增渲染与选择态。
- **转发收口到书信域（方案 B）**：
  - `FeedbackSink` / `CommanderSink` / `AnswerOutbox` 从 bin 挪进 `agent-service`（pi-shell-rs 已是其依赖）；bin 只创建一份实例并分别交给会话工厂（登记）与 MissiveVM（注入）；
  - 转发流水线（`handoff_payload` / 有效性与空闲复验 / 注入 / 写收件人 + `Complete`）从 `src/vm/handoff.rs` 搬进 `missive-service`；
  - `MissiveVM` 内嵌 `DialogClient<DlgKey>`：`转发` 触发时经 `ActorRef<AgentService>` 查有效会话 → 空则弹 `Info` messagebox、查询失败弹 `Error` messagebox、有则弹 `Select`；确认回执后二次读 missive 必须为 `new`，再走流水线；二次验证 agent 无效（不存在/退出/非空闲/不可答/通道缺失/注入失败）**零变更**（不记录、不注入、不弹窗，只留日志），删除旧"死目标照记 + 未送达红条"语义；
  - 删除面板内 `ForwardPopup`、`MissiveHost` 旧两缝、`HostForwardPort` 与 `Domains.forward`。
- **spec 同步**：dialog / agent-service / missive-view / agent-handoff 四份 delta。

## Capabilities

### New Capabilities

（无）

### Modified Capabilities

- `dialog`: Notice 带消息级别；新增单选 dialog 规格、回执与默认反馈、未选中不可确认。
- `agent-service`: 会话创建时记录归属位置并随投影送达；project 空闲会话查询按记录的归属匹配（去掉调用方传 worktree 路径）。
- `missive-view`: 移除面板内转发选择 popup；`转发` 入口只向书信域发起转发请求，视图不查候选、不自行投递。
- `agent-handoff`: 转发改经 dialog 模块选择（无会话/查询失败弹 messagebox）；确认后二次验证 missive 为 `new`；投递前二次验证 agent 有效性，无效则零变更（替换"死目标照记 + 未送达通知"）。

## Impact

- 契约/依赖：`crates/contracts`（`SessionLocation`、`SessionInfo`、`AgentFilter` 词汇）、`crates/missive-service` 新增依赖 `dialog` + `agent-service`。
- 代码：`crates/agent-service`（Create/LaunchOpts/Handle/Query、outbox 类型迁入）、`crates/workspace-service`（`NewAgent` 事件带归属）、`crates/dialog`（contract + overlay）、`crates/missive-service`（`forward` 模块 + MissiveVM 编排 + 面板瘦身）、bin（`src/vm/{mod,answer,handoff,handles,ask_tool}.rs`、`src/app.rs`、`src/view/shell/mod.rs` 清理与装配）。
- 测试：handoff 流水线用例迁入 missive-service 并改零变更语义；dialog 契约/overlay、agent-service 查询/元数据、workspace 事件、面板与端到端转发用例同步改写。
- 编译代价：`missive-service` 依赖 `agent-service` 后，`cargo test -p missive-service` 会连带编译 pi-shell-rs。
- 不改动：quit/fatal 原生框、`dialog_op` 单槽、`HostAnswerPort` 的回答业务流程（仅改 outbox 类型的 import）。
