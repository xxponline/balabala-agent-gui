# Tasks

## 1. 会话位置元数据与 project 归属查询

- [x] 1.1 `crates/contracts/src/shared.rs` 新增 `SessionLocation { solution, project, worktree, working_dir }`，`SessionInfo` 携带 location（`project_root` 统一到 `location.working_dir`），`Serialize/Deserialize` 齐备；验证：`cargo test -p contracts` 通过，新增断言 location 字段与 `SessionInfo::label()` 等既有读口不回归
- [x] 1.2 `crates/agent-service`：`Create`/`LaunchOpts`/`SessionHandle` 携带 location，`core_create`/`insert_session` 存下并投影，未提供时回落 `project = project_node_id(root)`、`solution/worktree = None`；`AgentFilter` 删除 `worktrees`，`core_query` 改按 `h.location.project` 过滤；验证：`cargo test -p agent-service` 通过，覆盖创建于 project 根 / worktree / 无工作区上下文三种 location、关闭即消失、按记录 project 命中 worktree 会话而他 project 不命中
- [x] 1.3 `crates/agent-service/src/vm/mod.rs` `VmCreate` / `SessionsDomain::create` 透传 location；bin `src/app.rs::create_agent` 及相关装配改签名；验证：`cargo check --tests` 通过（bin 侧测试随 1.5/4.3/5.2 收尾时全绿）
- [x] 1.4 `crates/workspace-service/src/view/mod.rs`：`NewAgent` 事件携带 `SessionLocation`（视图在 `sol → project → worktree` 循环里把 `sol.id`、project root、wt path 传进行构造器，worktree 行带 `worktree = Some(path)`）；验证：`cargo test -p workspace-service` 通过，新增/改写断言 project 行与 worktree 行触发的 `NewAgent` 事件带正确 location
- [x] 1.5 `src/vm/ask_tool.rs`：`AskContext` 的 `owner: Option<OwnerResolver>` 换成会话自己的 `project`（由 `LaunchOpts.location.project` 进工厂），handoff 造信记该 project；删除 `OwnerResolver`/`OwnerSlot` 与 `src/vm/mod.rs` 的 `owner_slot`/`owner_resolver`；验证：bin 内 ask_tool 测试断言 handoff project = 会话归属 project，且 `resolve_forward_scope` 仍可暂时保留到 4.3 删除（此任务先不改转发查询）

## 2. dialog 框型扩展

- [x] 2.1 `crates/dialog/src/contract.rs`：`MessageLevel { Info, Warning, Error }`，`Notice { level, title, message }`；`DialogOption { id, label }`，`DialogSpec::Select { title, message, options }`；`Answer::Select { decision: InputDecision, id: Option<String> }`；`Select` 的 `default_answer = {Cancel, None}`、`needs_feedback = true`，`title()/message()` 覆盖新变体；验证：dialog 契约单测覆盖新框型形状、默认反馈与级别读口
- [x] 2.2 `crates/dialog/src/view/mod.rs`：`DialogView` 增 `selected: Option<String>`（`open/close` 清零）、`select(id)`；Notice 按 level 呈现（仍无回执，仅关闭键）；Select 渲染单选项列（仅显示 label，id 隐藏）+ 取消/确认键；`confirm()` 按框型分支，Select 仅在有选中时发 `Select{Confirm, Some(id)}`，未选中不发回执且不关框；验证：`cargo test -p dialog` 通过，覆盖级别渲染、选项仅显示 label、选中确认回执、未选中确认无动作、取消得 `{Cancel, None}`
- [x] 2.3 更新既有 dialog 测试（`crates/dialog/src/{contract.rs,vm/tests.rs,view/tests.rs}`、`src/view/dialog/overlay_tests.rs`）的 `Notice` 构造与断言，并补 Select 取消/超时默认回执与「取消与超时不可区分」用例；验证：`cargo test -p dialog` 与 bin 的 overlay 测试通过

## 3. 注入通道类型迁入 agent-service

- [x] 3.1 新建 `crates/agent-service/src/inject.rs`，从 `src/vm/answer.rs` 迁入 `FeedbackSink`、`CommanderSink`、`AnswerOutbox`、`DELIVER_TIMEOUT`；更新 `src/vm/mod.rs::spawn_pi_session`、`src/vm/test_sessions.rs`、`src/vm/answer.rs`（`HostAnswerPort` 逻辑不动，仅改 import）；验证：`cargo check --tests` 通过，`cargo test -p agent-service` 通过
- [x] 3.2 `src/vm/mod.rs` 确保 `Domains` 只创建一份 `AnswerOutbox`，同时 clone 给会话工厂（登记 sink）与 MissiveVM（4.3 注入）；验证：bin 既有 answer/handoff 测试仍能通过 outbox 注入到目标会话（测试构建用 `RecordingSink`）

## 4. 转发编排收口到 missive-service

- [x] 4.1 `crates/missive-service/Cargo.toml` 增加 `dialog`、`agent-service` 依赖；新建 `crates/missive-service/src/forward.rs`，迁入 `handoff_payload`、`deliver_first`、`record_forward`（`deliver_first` 对 unknown/Exited/非 Running/busy/`IsIdle` false|None|超时/通道缺失/注入失败一律「零变更」，删死路记录与红条；`record_forward` 保留双投 `Complete` 撞 `PhaseDone` 视为已记）；验证：`cargo check -p missive-service` 通过，单元测试断言载荷逐字、送达先行、无效目标零变更、racing 单记录
- [x] 4.2 `crates/missive-service/src/forward.rs` 增加确认后的二次校验编排辅助（新鲜读 missive 必须 `status == New && type == HandoffToImplement`，再调流水线）；把 `src/vm/handoff.rs` 用例迁来并改语义，覆盖成功路径、非 `new` 零变更、agent 各无效臂零变更且无通知、racing 单记录；验证：`cargo test -p missive-service forward` 全绿
- [x] 4.3 `crates/missive-service/src/vm/mod.rs`：`MissiveDomain::spawn_with_deps(svc, MissiveVmDeps{ agent, sessions, outbox, dialog })`（保留 `spawn(svc)` 包装）；`MissiveVM` 内嵌 `DialogClient<DlgKey>`（`DlgKey::Forward(i64)`，`on_start` 用 `MissiveMsg::DialogFb` 铸回执口）；新增 `VmBeginForward`/`VmForwardAgents`/`DialogFb` 与句柄方法 `begin_forward(id)`：
  - 触发时按 missive.project 经 `QueryAgents(AgentFilter{ project, idle: Some(true) })`（spawn 带超时任务 + 自投结果，不阻塞信箱）取有效会话；
  - 查询失败弹 Error Notice、空或无 project 弹 Info Notice、有则弹 Select（选项 `{label: 显示名, id: 复合身份}`，超时 30s），同键再次触发撤旧；
  - 确认回执后 spawn 任务做 4.2 的二次校验并发起流水线；取消/超时/无 id/陈旧回执零动作；
  - 验证：新增 missive VM 测试（stub AgentService/SessionsDomain/AnswerOutbox + 真 DialogDomain）覆盖 Info Notice、Error Notice、Select 选项组装、取消/超时零动作、确认成功注入并记录、非 `new` 零变更、陈旧回执丢弃
- [x] 4.4 bin 清理与装配：`src/vm/mod.rs` 删除 `mod handoff`、`forward_port`、`Domains.forward`，`MissiveDomain::spawn_with_deps` 传入 `agent_actor.clone()`/`sessions.clone()`/`answer_outbox.clone()`/`dialog.vm()`；删除 `src/vm/handoff.rs`；`src/vm/handles.rs` 删除 `resolve_forward_scope` + `query_agents`；`src/app.rs` 删除 `forward_missive` 并加 `begin_forward(id)` → `domains.missive.begin_forward(id)`；验证：`cargo check --tests` 通过，bin 中不再有 `HostForwardPort`/`resolve_forward_scope` 引用

## 5. 面板瘦身与客户端接线

- [x] 5.1 `crates/missive-service/src/view/panel.rs` + `view/mod.rs`：删除 `ForwardPopup`、`AgentCandidate`、`forward` 字段/任务、`open_forward/close_forward/forward_popup`；`MissiveHost` 改为单一 `request_forward(missive_id, cx)`，`ACTION_FORWARD` 菜单点击直接调用；同步改写 `crates/missive-service/src/view/panel_tests.rs`（断言点击 `转发` 发出一次请求、面板不渲染候选 popup、行仍显示 `new`）；验证：`cargo test -p missive-service` 通过
- [x] 5.2 `src/view/shell/mod.rs` 的 `AppMissiveHost` 实现 `request_forward` → `app.begin_forward(id)`；改写 `src/view/shell/missives_tests.rs` 两条转发端到端用例（去掉 popup 断言，改为驱动 dialog 域走 Info Notice / Select 确认 / 取消路径，断言注入与 `PhaseDone` 或零变更）；验证：bin 的 missive 面板/端到端测试通过

## 6. 集成验证

- [x] 6.1 运行 `cargo test -p contracts -p dialog -p agent-service -p workspace-service -p missive-service` 与 `cargo test`（或受影响测试集）全绿；验证：无失败用例，且转发 E2E 覆盖无会话提示、选择确认、取消、无效目标零变更
- [x] 6.2 运行 `openspec validate iterate-handoff-forward-dialog`；验证：校验通过（`agent-service` 既有长需求沿用原文，strict 的长度告警为继承项）

## Workflow follow-up

- 实现完成后按项目流程归档本 change。
