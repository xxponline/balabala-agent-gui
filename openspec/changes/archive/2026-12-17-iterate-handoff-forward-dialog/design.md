# Design

## Context

见 `proposal.md`。现状约束：

- 会话只存 `root`（`SessionHandle.root`），归属 project 关系只活在 workspace 树里；`QueryAgents` 契约因此带 `worktrees: Vec<PathBuf>`，由 bin 的 `resolve_forward_scope` 读树展开。handoff 工具写 `missive.project` 也依赖 bin 注入的 `OwnerSlot`。
- `dialog` crate 的 `DialogSpec` 只有 `Confirm / Input / Notice`（Notice 无级别），`Answer` 只有 `Confirm / Input`；`DialogVM` 排队、超时、单赢家、回执口与 overlay 泵都可复用，`DialogClient<K>` 已有「内嵌在发起方 actor + 同键撤旧」的先例（`AgentService`）。
- 转发投递所需的注入通道是 `src/vm/answer.rs` 的 `AnswerOutbox`（`composite -> Arc<dyn FeedbackSink>`，生产 `CommanderSink` 包 `pi_shell_rs::rpc::CommandSender`）。它在 bin 的会话工厂 `spawn_pi_session` 里登记（spawn 后 `attach_handles()` 纯读；事后 `Attach` 对已挂载会话拿不到句柄）。`pi-shell-rs` 已是 `agent-service` 依赖。
- 转发流水线 `src/vm/handoff.rs`（bin）已实现送达先行、IDLE 二次闸、注入、`UpdateReq` + `Complete`；其中「死目标照记 + 未送达红条」分支与新要求（无效目标零变更）冲突。

## Goals / Non-Goals

**Goals:**

- 会话创建时记录 solution / project / worktree / 工作目录，并使 `QueryAgents` 只按 project 归属过滤；转发流程不再触碰 workspace-service。
- dialog 模块增加 message level 与单选框，供转发使用。
- 转发编排（触发查询 → 选框/提示框 → 对账回执 → 二次读 missive → 二次验证 agent → 注入 → 记录）全部收口在 `missive-service` 的 `MissiveVM`。
- 无效目标零变更。

**Non-Goals:**

- 不迁移 `ask_user` 回答流程的编排（`HostAnswerPort` 留 bin，只换 outbox 类型的 import）。
- 不引入会话持久化/序列化落盘（只保证 `SessionLocation` 字段可序列化、随投影可达）。
- 不改 quit/fatal 原生框、`dialog_op` 单槽、复合身份算法（`composite_id(working_dir, name)`）。
- 不改 `Attach` 配对语义。

## Decisions

### D1 会话归属在创建时落库（反范式化 join）

`contracts::shared` 新增（`Serialize/Deserialize`）：

```rust
pub struct SessionLocation {
    pub solution: Option<String>,   // "solution://<name>"
    pub project: String,            // "project://<root>"（归属）
    pub worktree: Option<PathBuf>,  // 在 worktree 行创建 = Some(wt)
    pub working_dir: PathBuf,       // 工作目录 = 复合身份用的 root
}
```

- `Create { root, trust, location }`、`LaunchOpts { root, trust, location }`、`SessionHandle.location`、`SessionInfo.location` 一路携带；`SessionHandle.root` 保留为 `location.working_dir` 的等价（或统一读 `location.working_dir`）。
- `workspace-service` 视图在渲染 project/worktree 行时本来就在 `sol → project → worktree` 循环内，把 `sol.id`、project root、wt path 传进行构造器，`NewAgent` 事件带 `SessionLocation`；`app.rs` 透传给 `SessionsDomain::create`。workspace 只依赖 `contracts`，不新增依赖。
- `AgentFilter` 删 `worktrees`；`core_query` 比较 `h.location.project == filter.project`。直接/测试创建未提供 location 时，回落 `project = project_node_id(root)`、`solution/worktree = None`。
- `ask_tool` 的 `AskContext.owner: Option<OwnerResolver>` 换成会话自己的 `project`（从 `LaunchOpts.location.project` 进工厂），handoff 直接记它；bin 的 `owner_slot` / `owner_resolver` 与 `OwnerResolver` / `OwnerSlot` 一并删除。
- 备选（否决）：保留 `worktrees` 参数、给 MissiveVM 注入 scope 闭包（join 只是藏起来）；让 `agent-service` 依赖 `workspace-service`（依赖方向更差）。

### D2 dialog 框型扩展

- `MessageLevel { Info, Warning, Error }`；`DialogSpec::Notice { level, title, message }`，语义不变（无反馈、无超时钟）。新增 `options()` / `level()` 读口；`title()/message()` 覆盖全变体。
- `DialogOption { id: String, label: String }`；`DialogSpec::Select { title, message, options }`。
- `Answer::Select { decision: InputDecision, id: Option<String> }`：复用 `InputDecision`（Confirm/Cancel）避免改 `agent-service` 判据；`default_answer` 对 `Select` 返回 `{Cancel, None}`，`needs_feedback = true`。
- `DialogView`：`selected: Option<String>` 本地态，`open/close` 清零；`select(id)` 更新选中；`confirm()` 按 `frame.spec` 分支（Confirm → `Confirm(true)`；Select → 仅在 `selected.is_some()` 时发 `Select{Confirm, Some(id)}`，未选中无动作）。渲染：Notice 按 level 区分视觉（标题色/标记），Select 列一列 `dialog-option-{i}`（仅显示 label）单选行 + `dialog-cancel`/`dialog-confirm`。
- 备选（否决）：为 Select 单独开 `Decision` 类型或复用 `Input` 框（语义/回执形状不符）。

### D3 注入通道类型挪进 agent-service

新建 `crates/agent-service/src/inject.rs`：迁入 `FeedbackSink`、`CommanderSink`、`AnswerOutbox`、`DELIVER_TIMEOUT`（从 `src/vm/answer.rs`）。`pi-shell-rs` 已是其依赖，无新增外部依赖。

- **单实例**：bin `Domains` 创建唯一 `AnswerOutbox`，clone 给（a）会话工厂 `spawn_pi_session` / 测试工厂登记 sink，（b）`MissiveDomain` 注入给 `MissiveVM`。若两处拿不同实例，注入永远找不到通道。
- `src/vm/answer.rs` 的 `HostAnswerPort` 与回答编排不动，仅改 use 路径。
- 备选（否决）：把 `CommanderSink` 留在 bin、只注入一个投递闭包给 MissiveVM —— 需要跨 crate 暴露 pi `CommandSender`，边界更差。

### D4 转发编排收口到 MissiveVM

`crates/missive-service` 新增依赖 `dialog`、`agent-service`（均无环；已确认 `agent-service` 只依赖 `contracts`/`dialog`）。新建 `crates/missive-service/src/forward.rs`，接收 `src/vm/handoff.rs` 的 `handoff_payload`、`deliver_first`、`record_forward`：

- 依赖全部可注入/可桩：`ActorRef<MissiveService>`（已有 `svc`）、`ActorRef<AgentService>`（`IsIdle`）、`SessionsDomain`（投影快照）、`AnswerOutbox`（注入通道）。
- `deliver_first` 语义更新：目标不在新鲜投影 / `Exited` / 非 `Running` / `busy` / `IsIdle` 返回 `false`、`None` 或超时 / 通道缺失 / 注入失败 —— 一律返回「零变更」结果（不注入、不改收件人、不 `Complete`、无红条），调用方只记日志；原 `AnswerNotices` 死路红条臂删除。
- 保留送达先行与 `UpdateReq(to) → Complete` 顺序；`Complete` 撞 `IllegalTransition{from: PhaseDone}` 仍容忍为已记（racing 单记录）。

`MissiveVM`（`crates/missive-service/src/vm/mod.rs`）：

- 注入结构 `MissiveVmDeps { agent, sessions, outbox, dialog }`（全 `Option`，缺位只留日志）；`MissiveDomain::spawn_with_deps(svc, deps)`，保留 `spawn(svc)` 包装减少测试改写。
- `on_start` 用注入的 `ActorRef<DialogVM>` + `me` + `MissiveMsg::DialogFb` 铸 `DialogClient<DlgKey>`；`DlgKey::Forward(i64)`。新增 `Message<DialogFb>` 臂走 `client.received(&fb)` 对账（陈旧回执落空即弃）。
- 触发：`MissiveHost::request_forward(id)` → `app.begin_forward(id)` → `MissiveDomain::begin_forward(id)`（tell）→ `VmBeginForward(id)`：
  1. 取该 missive 的 `project`（当前快照；缺失/无 project → 视为无有效会话直接走 Info Notice）；`svc`/`agent`/`dialog` 缺位只留日志。
  2. spawn 任务 `timeout(QUERY_TIMEOUT, agent.ask(QueryAgents(AgentFilter{ project: Some(project), idle: Some(true) })))`；结果自投 `VmForwardAgents { missive_id, result }`，不阻塞 VM 信箱。
  3. `VmForwardAgents`：`Err` → `show(DlgKey::Forward(id), Notice{level: Error, ...}, ...)`；`Ok([])` → `Notice{level: Info, ...}`；`Ok(list)` → `Select { options: list.map(|a| DialogOption{ id: a.id, label: a.name }) }`，`FORWARD_DIALOG_TIMEOUT = 30s`（同 rename/close 口径）；同键再次触发由 `DialogClient::show` 自动撤旧。
- 确认回执：仅 `(DlgKey::Forward(id), Answer::Select{ decision: Confirm, id: Some(agent_id) })` 才 spawn 任务：
  1. 新鲜读 missive（`svc` 的 `GetState`/`GetChain`），要求 `status == New` 且 `missive_type == HandoffToImplement`；否则只记日志返回。
  2. 调 `forward::deliver_and_record(...)`：内部二次验证 agent（新鲜投影 + `IsIdle` + outbox）→ 注入 `handoff_payload(id, content)` → `UpdateReq(to = Agent{composite})` → `Complete`。无效/失败只记日志，零变更。
- 取消/超时/`Confirm` 无 id 一律零动作（DialogVM 已在回执层折叠为 `{Cancel, None}`）。
- 时间/异步纪律：MissiveVM 跑在 `missive-vm` 1-worker runtime，handler 不直接 `await` 网络/查询，统一 spawn + 自投结果，避免信箱被外部超时卡住（与 `SessionsVM` 的 `VmCreate` 同款）。

### D5 bin 与面板瘦身

- 删除 `src/vm/handoff.rs`、`Domains.forward` 与 `forward_port` 构造、`src/vm/handles.rs` 的 `resolve_forward_scope` + `query_agents`。
- `src/app.rs`：删 `forward_missive(id, agent_id)`，加 `begin_forward(id)` → `self.domains.missive.begin_forward(id)`。
- `crates/missive-service/src/view/panel.rs`：删 `ForwardPopup`、`AgentCandidate`、`forward` 字段/任务、`open_forward/close_forward`、`forward_popup`；`MissiveHost` 只留 `request_forward(missive_id, cx)`；`ACTION_FORWARD` 菜单项点击即调用它。面板不读候选、不开弹框（overlay 属于 dialog 域）。
- `src/view/shell/mod.rs`：`AppMissiveHost::request_forward` 升级 `WeakEntity` → `app.begin_forward`。

## Risks / Trade-offs

- **编译耦合**：`missive-service → agent-service` 让 `cargo test -p missive-service` 连带编译 pi-shell-rs/gpui。可接受（同 workspace 已统一 features）；若后续成为痛点，可把纯契约类型与 outbox 类型再下沉，但不阻塞本 change。
- **outbox 双实例**：bin 若给工厂和 MissiveVM 传了不同实例，注入通道永远缺失且表现为「目标无效」。缓解：`Domains` 内只 `AnswerOutbox::new()` 一次，构造后同时 clone 给两处；集成测试断言注入到目标。
- **服务 actor 重建**：`ActorRef<AgentService>` 若因服务重建换新，MissiveVM 可能持旧句柄（与现状 `SessionsDomain` 由 bin `set_agent` 维护类似）。本仓现状为裸 spawn 不自动拉起，先直注；留 `MissiveDomain::set_forward_deps` 或将来的换绑点作为低成本后续。
- **陈旧快照**：`SessionsDomain` 投影可能略滞后于 `IsIdle` RPC；沿用现有「新鲜投影 + IsIdle 精查」双闸，失效即零变更（留 `new` 可重试）。
- **响应丢失**：确认后 missive 已非 `new` 或目标失效时用户只看到书信留 `new`；符合「零变更、仅留日志」口径，必要时通过再次点 `转发` 重新走弹框。
- **测试卫生**：所有新增弹框走 dialog 域 overlay 效果，测试不触原生窗口；`RecordingSink` 迁到 agent-service 类型后 bin/域测试共用。

## Migration Plan

无数据迁移（会话不落盘）。按依赖顺序落地：契约/会话元数据（D1）→ dialog 框型（D2）→ outbox 迁移（D3）→ missive-service 转发收口（D4）→ bin/面板删旧（D5）→ spec/tests 收尾。每步可独立编译验证；旧转发路径在新路径可用后一次性删除，避免两套并存。

## Open Questions

无（三条口径已在探索中确认：未选中不可确认；查询失败 Error / 空列表 Info；二次验证无效仅日志不弹框）。
