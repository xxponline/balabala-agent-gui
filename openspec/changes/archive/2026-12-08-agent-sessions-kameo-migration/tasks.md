# Tasks

## 1. 契约与依赖基座

- [x] 1.1 `agent-service/src/contract.rs` 增 typed Message 集（控制
  select/create/close/attach、观察 watch 订阅、`StatusTick` 自投、
  `SessionsChanged` 推送件与 PushPort 句柄），退役面注记同步；
  **验证**：`cargo check -p agent-service -p workspace-service` 通过，
  contract 内不新增旧 Envelope kind。
- [x] 1.2 workspace contract `ClosePort` 注记改写（shell 实现将改
  typed ask，trait 保留为依赖方向缝，D6）；
  **验证**：`cargo check -p workspace-service` 通过，注记与 design D6
  一致。
- [x] 1.3 依赖清点：`cargo tree -p agent-service` 列出
  service_core/service_manager 边与 kameo/arc-swap 现状，写入 5.1
  基线记录；**验证**：`cargo tree -p agent-service` 输出存档（清退动
  作在 2.4）。

## 2. 服务半边：`AgentActor`

- [x] 2.1 `AgentService`（旧 `service_core::Service`）改 kameo
  `AgentActor`：注册表/名额计数/命名（代码原样随迁）/active/工厂/
  attach 配对进 actor；控制面 typed ask + 嵌入式 oneshot 回执
  （D3），`StatusTick` 25ms 自寻址信封改 typed 自投（D4）；旧
  Service impl、KIND 分发、`reply_to(env)` corr 回执退役；
  **验证**：`cargo check --workspace` 通过，service.rs 内零
  `Envelope::new`/`Payload::new` 出站点（适配壳 `spawn_task` 托管
  actor 生命周期除外）。
- [x] 2.2 PushPort 落地：arc-swap `SessionView` 快照 + 推口表
  （closure 注册，中立不点名 VM 类型）；`emit_sessions()` 语义（状态
  变化才推）原样保留，watch 握手改注册即推（D5 出口半边）；
  **验证**：rig 断言"变化才推、注册即收快照"两钉通过
  （`projection_events_carry_full_snapshot_and_active`）。
- [x] 2.3 服务 rig 换代（推口记录器 + 直构核心，change 2 rig 同期
  换代口径）：原 `service.rs` 11 测试 + attach/pairing 测试迁换后跑绿，
  名额/三态/控制失败文案**期望值零改写**；
  **验证**：`cargo test -p agent-service` 全绿（14+4+2）。
- [x] 2.4 依赖清退：service-manager 边随旧 impl 删除（本就无）；
  arc-swap 入列；service-core **保留**为工厂适配壳面（`ServiceCtx`/
  `Service` 装载缝 —— workspace 先例同留；修订自原"service_core
  也清零"措辞：装载签名 `fn(ServiceCtx) -> Box<dyn Service>` 由
  `register_internal` 钉死，清不掉）；
  **验证**：`cargo tree -p agent-service` 无 service-manager（0 命中）、
  service-core 仅剩适配壳面，`cargo check --workspace` 通过（1.3 基线
  对照：+arc-swap，其余同）。

## 3. VM 半边：`SessionsVM` actor

- [x] 3.1 `vml/domains/sessions.rs` 迁 `agent-service/src/vm/`：投影
  镜像、挂载/在途状态 typed 化（三本 corr 台账蒸发，D3）、三态出口
  （arc-swap 快照/命令信箱 try-send fail-fast/效果队列）、16ms 版本
  两道门；vml `domains/sessions.rs` 删除、`domains/mod.rs` 改再导出
  （workspace 先例）；**验证**：`cargo check --workspace` 通过，
  `cargo test -p view-model-layer` 生命周期测试过。
- [x] 3.2 挂载/attach 流换形状：GUI 命令 → VM actor → typed ask
  `AgentActor` → 状态落 VM → 效果携 `AttachOk` 回 GUI（D3 定案）；
  `ControlErr` 失败点名 notice 文案逐字（spec: failure surfaced
  naming the operation）；**验证**：agent-shell 绑定/重连 4 钉 +
  控制失败点名钉**原样通过**（期望值零改写）。
- [x] 3.3 VM 测试缝：`ask_sync` 同步注入（挂载/finish 同步落态）、
  死节拍直投自消息、`Pred` 后补一拍 poll；原 `sessions.rs` 2 测试 +
  lifecycle 双订阅钉换代；**验证**：`cargo test -p agent-service -p
  view-model-layer` 全绿。

## 4. GUI 接线与 D5/D6 升级

- [x] 4.1 命令出口与工厂适配壳：create/select/close/attach 改命令，
  select→active→焦点链路 typed 命令 + 效果消息（`refocus_active` 留
  app 侧，D7）；agent 工厂改适配壳（裸 spawn + panic 只上报不拉起
  supervisor 重放）；**验证**：`cargo check` 通过，app 内 create/
  select/close e2e 钉过。
- [x] 4.2 D5 升级：shell 在 PushPort 订阅注册边挂适配器（canon 键
  D25 现算后 typed 投递 `VmSessions`），dispatch `batch.sessions`
  消费臂与扇出臂整体删除，WorkspaceVM 改直订；
  **验证**：delete-worktree 门判决钉 + view-model "independent
  subscription" 场景通过，`rg 'batch.sessions' src/` 为空。
- [x] 4.3 D6 typed 清场：`RouterClosePort` 退役，shell `ClosePort`
  实现改对 `AgentActor` 的 typed ask（强引用装配注入），workspace
  VM 的 `Arc<Router>` 清场边删除；**验证**：B2 清场钉（idempotent
  close、active 退位）通过，`rg 'RouterClosePort' -l` 为空，
  `cargo tree -p workspace-service` 无 service-manager 增边。
- [x] 4.4 BusHealth 补 agent 对（按域计数 debug 第六行，change 2
  workspace 对同款）；旧总线 agent 状态行退役（`states`/`agent_id`
  及其钉）；**验证**：新采样钉 `bus_health_samples_agent_actor_counts`
  通过，`cargo test --workspace` 无 `agent_service_loads` 残留引用。

## 5. 断言审计与全量门禁

- [x] 5.1 **期望值零改写审计**：逐钉核对无期望值改写；机制随迁删除、
  驱动缝适配、载体替换等例外**逐条记入本节清单**；
  **验证**：`git diff -U0 | grep ±assert`（132 行）逐行对照 —— 每条
  `-` 行期望值在 `+` 行原样出现（仅载体/读点变化）；例外清单与 diff
  一一对应（全量 654 passed / 0 failed，基线 648 + 净增 6 新钉）。

### 5.1 例外清单（机制换代 → 钉随迁；期望值零改写）

**机制随迁删除/改写（行为断言保留原值）**

1. 服务 rig：`ctrl_env`/`last_reply`（corr 信封回执收集）→ 核心方法返回
   值直断；`TestMessaging`/`test_ctx`/`NoToken`（service-core 出站捕获）
   随旧 `Service` impl 删除。原 11 个 service 测试 + attach/pairing 换代，
   期望值（"no such"/"not attachable"/"p3/pi-2"/计数 1/2/5…）逐字保留。
2. `status_loop_emits_ticks_on_host_runtime`：原钉"宿主 runtime 130ms 收
   `status.tick` 信封" → 行为钉：不手动投 tick，注入输出后徽章自行翻
   `Running`（25ms typed 自投在跑）。
3. `start_returns_ok_on_empty_registry` / `factory_yields_startable_service`：
   `Service::start`/`Box<dyn Service>` 面 → actor 构造/`spawn_bridged` 面。
4. `switching_workspace_clears_old_sessions` (b)：router 出站 trace
   `KIND_CLOSE`×2 → sessions 域 `close_sends` 计数 delta == 2（值 2
   不变；专属计数与全命令 `op_sends` 分列 —— attach/select 同窗投递
   不得计入）。
5. `failed_control_reply_shows_notice`：envelope submit + corr 配对 →
   typed 命令 + 域效果（notice 文案断言逐字："切换会话"/"no such session"）。
6. `test_sessions::create_session` 诊断块：`create_trace`（KIND_CREATE
   trace 过滤）删除；`watch_sent` 读点 → `root.watch.agent_watch_sent`。
7. `inject_view` select 驱动：`submit_control` envelope → `sessions.select`
   命令。
8. vml `one_projection_lands_in_both_vms_independently`：sessions 侧
   envelope `on_event` → `set_sessions_for_test` 同步 ask 缝（断言逐字）。
9. vml `control_reply_does_not_enter_workspace_domain`：`KIND_CONTROL_REPLY`
   信封 → typed 控制命令的域效果；"非本域件零 notice" → workspace 零投影/
   零效果 + sessions 侧恰一条点名（语义等价改写）。
10. `domain_shells::unrelated_domain_flip_does_not_wake_a_domain`：gpui
    实体订阅链 wake 计数（1 次/0 次）→ actor 版本隔离钉（实体壳随 D1
    退役，"只醒本域"由 actor 隔离 + 版本门结构性兑现）；首版快照异步
    发布需落定后取基线（否则把自家首发误判成跨域牵动）。
11. `ServiceLayer::pump` 空拍早退 → 空拍也 dispatch（typed 回执/效果
    不经入站件，每拍必取）。
12. `sessions_view` 签名：`Option<&SessionView>`（实体借用）→
    `Option<SessionView>`（快照克隆，字段全 Arc 廉价）；悬垂调用点补
    `.cloned()`。
13. 破坏性读三口（`wants_submit`/`take_successes`/`take_pending_select`）：
    `&mut 实体` → handle `ask_sync`（block_on；调用方须在 vm_runtime 外
    —— gpui 主线程/测试线程满足；workspace ask_sync 先例）。
14. `note_live` 调用点删除 → 收缩折进 `VmProjection` 落地臂（壳侧
    components/sinks retain 不变）。
15. `pending_select`：app 直写实体 → VM 命令受理时点钉住（D10 载体换位，
    成功回执后 `take_pending_select` 同位）。
16. dispatch：`batch.sessions` 桶、D5 扇出臂、route_error corr 认领删除
    （Unclaimed 文案 `服务请求失败: {msg}` 保真）。
17. 契约剪除：`SelectReq`/`CreateReq`/`WatchReq`/`KIND_SELECT`/
    `KIND_CREATE`/`KIND_WATCH`/`KIND_ATTACH`/`KIND_CONTROL_REPLY`/
    `KIND_SESSIONS_CHANGED` 及 agent re-export 的 `CloseReq`/`KIND_CLOSE`/
    `SessionsChanged`（`contracts::shared` 本体不动）；lib.rs 消息契约表
    改 typed 版。
18. 唤醒面换载体：sessions 入站件 → `changed` 改 `last_sessions_version`
    版本门（`notify_panels` 同位）；dispatch 每拍必跑（app 空拍不跳过）。
19. `RouterClosePort` 代码退役（两处注记去 token，`rg` 空）；
    `sessions_changed_env` 构造助手删除；testkit 服务侧桩面收缩为
    StubScript/StubSession/stub_factory。

**新增钉（非改写）**：`bus_health_samples_agent_actor_counts`（4.4）；
vm `select_and_create_flow_through_pair`（VM↔服务对级集成）；
`submit_drain_is_single_pass`/`note_live_prunes_and_finish_is_safe`/
`control_outcomes_pair_without_corr_ledger`/`create_outcome_lands_submit_state`/
`attach_failure_stays_silent`/`silent_close_failure_makes_no_notice`
（自 vml `domains/sessions.rs` 随迁换驱动缝，断言值零改写）。
- [x] 5.2 全量门禁：`cargo test --workspace` ×2 全绿；`cargo clippy
  --workspace --all-targets --locked` exit 0 且 warning 不超基线
  （163）；`cargo build` 主 crate 零警告；`openspec validate` 全过；
  HEAD worktree 四组场景对照（绑定/重连、名额、清场、门控）双侧
  一致；log_guards 4/4（既有 `window not found` ERROR 不计）；
  **验证**：以上命令输出留档，全部达标。

## Workflow follow-up

- 归档：`/opsx-sync` 同步两份 delta（`agent-service` 新建 +
  `workspace-overview` MODIFIED ×2）后 `/opsx-archive`。
- 提交并推送（沿 `8422991` 中文 commit 风格）。
- 阶段 4 另立：删 Router 大杂烩、vml crate 消亡；view 搬 crate 侧票
  另立。
