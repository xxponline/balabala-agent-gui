# Design: agent-sessions-kameo-migration

见 proposal.md 的 Why/What。本文只定 HOW。

## Context

- **agent-service**（1743 行）仍是旧 `service_core::Service`：`service.rs`
  968 行按 Envelope kind 分发（select/create/close/attach/watch）、
  `StatusTick` 自寻址信封 25ms 循环、`reply_to(env)` corr 回执、
  `emit_sessions()` 广播 `KIND_SESSIONS_CHANGED` 信封；pi-N 名额计数
  （`counters: root → N`、`format!("{proj}/pi-{n}")`、root 末段兜底）
  已在 `on_create` 内。attach 配对半边**已是 kameo**（`AttachReq/AttachOk`
  持 `ActorRef<TerminalSink>`/`ActorRef<RpcActor>`）。
- **SessionsVM**（`vml/domains/sessions.rs` 197 行）：投影镜像 + **三本
  corr 台账**（`pending_attach` 在途、`pending_ops` op/label 簿记、
  `attached` 挂载集）+ `on_event(&Envelope)`；`wants_submit/mount_wants/
  finish_mount/note_live` 由 sink/app 同步调用（`&mut SessionsVM` 传参）。
- **D5 桥**：dispatch `batch.sessions` 归组点双发——`on_event` 喂
  SessionsVM，同点另发 typed `VmSessions` 扇出给 WorkspaceVM
  （`service_layer.rs:572`）。
- **D6 清场**：`RouterClosePort`（`Arc<Router>` + `CloseReq` envelope）
  实现 workspace contract 的 `ClosePort` trait。
- 基线 **648 passed**；vml 域表只剩 sessions/tabs/theme_pref/bus_health；
  七件会话词汇已在 `contracts::shared`（change workspace-kameo D7）。

## Goals / Non-Goals

- **Goal**：整对迁 kameo（服务半边 + VM 半边 + GUI 接线同票）、D5 桥
  升级直订、D6 清场 typed 化、pi-N 命名语义 spec 归位；行为零变化
  （测试期望值零改写，驱动缝记 5.1 例外）。
- **Non-Goal**：阶段 4（Router/Listener/Instances 删除、vml crate 消亡）；
  view 搬 crate 侧票；TabsVM 与 gpui 焦点对齐（焦点句柄按 view-model
  spec 属界面侧，域 actor 不持）；pi-N **代码**零改（本就住在
  agent-service，只做 spec 归位）。

## Decisions

**D1 整对迁移（沿 workspace D1 先例）。** 服务 actor、VM actor、GUI
接线、D5/D6 升级同票改完，中途接受编译红，不搞双通路过渡缝——
"迁移中不跨两条通路分裂"。备选"先服务后 VM 两票"被否：过渡期投影仍走
旧信封，两票都要动同一接线面，总成本更高且违反整对纪律。

**D2 两半落位：`AgentActor` + `SessionsVM` actor。**
- 服务半边 `AgentActor`：会话注册表、名额计数/命名、active、状态轮询、
  工厂（spawn/shutdown = IO）、attach 配对、控制 ask。
- VM 半边迁 `agent-service/src/vm/`（asset/workspace 同款）：投影镜像、
  挂载/在途状态、notices、三态出口（arc-swap 快照 / 命令信箱 /
  效果队列）、16ms 版本门。
- 备选"并成一个 actor"被否：工厂 spawn 与状态轮询是 IO/时序，投影与
  挂载是视图状态——view-model spec 单写者分层与前两票配对形状要求两半
  分离；vml `domains/sessions.rs` 删除、`domains/mod.rs` 改再导出
  （workspace/solution 先例）。

**D3 控制面 typed 化，三本 corr 台账蒸发。** select/create/close/attach
一律 typed ask + **嵌入式 oneshot 回执**（OpCall 先例）：
- `pending_attach`（corr → id）→ VM actor 内 typed 在途集（key =
  `SessionId`，ask future 的完成即回执到达）；
- `pending_ops`（corr → op/label 簿记，sink.rs `submit()` 登记）→
  发送即命令、回执就地配对，label 失败文案随 ask 的 `Err(ControlErr)`
  到达调用点，notice 文案逐字（spec: failure surfaced naming the
  operation）；
- route_error 认领（`note_route_error`）随 corr 消亡——typed ask 超时/
  失败在调用点生成同文案 notice。
备选"VM 中转 attach ask"之外还有一支：GUI 直问 AgentActor 再回填 VM——
被否，挂载台账是 VM 域状态，回填绕过单写者。选定形状：**GUI 命令 →
VM actor → typed ask AgentActor → 状态落 VM → 效果携 `AttachOk` 回 GUI**
（效果消息是跨线程载具，`ActorRef` 句柄经它交付合法）。

**D4 状态轮询：自寻址信封 → typed 自投。** `StatusTick` 25ms 节奏与
"状态变化才推投影"语义原样保留，改 kameo 自消息（`VmRetry`/自投回环
先例）。备选 tokio interval 任务被否：脱离信箱即脱离单写者顺序，且节奏
常量（25ms，三次回改的验收产物）必须钉住。

**D5 投影出口：信封广播 → PushPort 直订（D5 桥升级）。**
- `emit_sessions()` → `PushPort`（arc-swap `SessionView` 快照 + 订阅者
  typed 句柄表）；**两个直订者**：SessionsVM actor（raw 镜像）、
  WorkspaceVM（agent rows/门判决）。
- dispatch `batch.sessions` 消费臂与扇出臂**整体删除**——agent 投影不再
  进 Listener/transport。
- **D25 保留**：canonicalize 是宿主能力 IO，不进 actor——shell 在
  PushPort 订阅注册边挂适配器（canon 键现算后 typed 投递
  `VmSessions`），与 change 2 的归组点职责同源，只是从旧泵移到订阅边。
  P1 保全：两个 VM 各自从 agent 源头取数，无 VM↔VM 转手；view-model
  spec "neither pulls a copy through the other" 由桥接近似升为字面成立。

**D6 清场 typed 化：trait 保留，Router 实现退役。** `ClosePort` trait
是依赖方向的类型擦除缝（workspace-service 不依赖 service-manager，
也不依赖 agent-service），**保留**；shell 实现从 `RouterClosePort`
（`Arc<Router>` + envelope）改为对 `AgentActor` 的 typed ask（强引用
经启动装配注入）。`RouterClosePort` 与 `Arc<Router>` 清场边退役，
contract 注记同步改写。备选"workspace 直接依赖 agent-service 点名
typed Message"被否：service crate 互不依赖是本仓既有形状（change 2
`cargo tree` 钉过）。

**D7 GUI 接线与焦点。** create/select/close/attach 改命令出口，
select→active→焦点链路 = typed 命令 + 效果消息，`refocus_active` 等
gpui 焦点逻辑**留在 app 侧**（view-model spec：域 actor SHALL NOT 持有
焦点句柄）；agent 工厂改适配壳（裸 spawn + panic 只上报不拉起的
supervisor 重放，asset/workspace 同款）；`batch.sessions` 消费臂、
`KIND_SELECT` 直发、`KIND_CLOSE` 逐 id 循环、`agent_id` 旧总线状态行
随迁退役。

**D8 pi-N spec 归位（选项 2，用户裁定）。** 新建 `agent-service`
capability：`Per-container session naming` 一条 ADDED（首批评级；
命名赋值契约归服务），workspace-overview 两条创建需求 MODIFIED——
**只改描述句**（剥名额规则、指向 agent-service），四个+五个场景逐字
保留（affordance/display/active/行序是 overview 的展示合同）。备选
"塞进 agent-shell"被否：agent-shell 边界是会话运行时渲染（其 Purpose
由 overview 声明），命名是服务侧赋值契约；新 capability 对齐
asset-service/missive-service 惯例，后续服务侧需求持续归位。

**D9 BusHealth 与旧总线退场。** agent 离开旧总线后：`states` 的
agent 行、`agent_service_loads_and_reports_state` 类钉随机制删
（5.1 例外）；BusHealth debug 第六行按域计数**补 agent 对**
（agent-service actor pair，change 2 的 workspace 对同款）+ 新采样钉。

**D10 测试缝与驱动适配。**
- 服务 rig：`MsgLog/Ask/RecPush` 事件镜像（change 2 `service/tests.rs`
  同款）承接原 11 个 service 测试 + attach/pairing 测试换代。
- VM 缝：挂载/attach 流 `ask_sync` 同步注入（set/finish 同步落态）、
  死节拍直接投自消息、`Pred` 后补一拍 poll。
- `agent_service_loads_and_reports_state`、信封 kind 分发钉、corr 台账
  钉 = 机制亡则钉删（逐条记 5.1）；**期望值零改写**：名额、文案、
  三态、绑定/重连场景全部原钉原义。

## Risks / Trade-offs

- [attach 流改异步，GUI 组件挂载时序漂移] → 命令/效果形状保持"取件即
  挂载"的拍内闭环（泵拍取件先例）；`ask_sync` 缝保测试同步性；绑定/
  重连钉（agent-shell 4 条）原样过。
- [25ms 轮询改自投后相位漂移，状态徽章延迟变化] → 节奏常量不改、
  自投在信箱内零排队差；长文滚动类时序验收钉随 5.1 审计，双侧对照。
- [D5 直订后 projection 顺序/延迟变化] → 单跳替代两跳，mailbox 序
  保持 latest-wins；golden-path 场景对照（打开/绑定/清场/门控四组）。
- [corr 台账蒸发丢失败点名] → `ControlErr` 经嵌入回执到调用点，
  notice 文案钉不动。
- [pi-N spec 拆分后两层覆盖缝隙] → 赋值语义在 agent-service 场景钉、
  展示语义在 workspace-overview 场景钉，各自原场景保真。
- [旧总线只剩 core，Router 空转面变大] → 阶段 4 收口（本票只保证
  agent 边退役干净：`cargo tree` 无 service-manager 残留、service-core
  仅剩工厂适配壳面 —— 装载签名 `fn(ServiceCtx) -> Box<dyn Service>`
  由 `register_internal` 钉死，workspace 先例同留，无法清零）。

## Migration Plan

1. **契约与词汇**：typed Message 集（select/create/close/attach/watch/
   status tick/订阅/推送件）落 `agent-service/src/contract.rs`；
   `ClosePort` 注记改写。
2. **服务半边**：`AgentService` → `AgentActor`（kameo），`service.rs`
   旧 Service impl/kind/corr 回执退役；PushPort + 订阅注册；名额/命名
   代码原样随迁；rig 换代。
3. **VM 半边**：`vml/domains/sessions.rs` → `agent-service/src/vm/`；
   三本台账 typed 化；vml 再导出改道；lifecycle 双订阅钉随迁。
4. **GUI 接线**：命令出口、效果取件、工厂适配壳、`batch.sessions` 臂
   删除、BusHealth 补 agent 对。
5. **D5/D6 升级**：订阅边适配器（canon 回灌）、扇出臂删除、
   `RouterClosePort` 退役、清场 typed。
6. **spec 归位**：本 change 两份 delta 已备（阶段 1 工件）。
7. **门禁**：全量测试 ×2、`clippy --locked`、`cargo build` 零警告、
   HEAD worktree 四组场景对照、`openspec validate`、5.1 断言审计。

**回滚**：纯进程内重构 + spec 文本重组，无数据/持久化格式变化，
revert 即回原状。

## Open Questions

（无——pi-N 归位目标已裁定为选项 2；焦点留 GUI 侧为 D7 定案。）
