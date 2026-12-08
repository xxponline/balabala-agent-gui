# Proposal: agent-sessions-kameo-migration

## Why

actor 迁移四阶段计划第 3 站（前两站 `merge-workspace-domain`、
`workspace-kameo-migration` 已归档）：agent-service 是 Envelope/Router
旧通路的**最后一站数据域**——SessionsVM 仍持三本 corr 台账（attach 在途、
控制 op 标签、挂载集），投影经 `KIND_SESSIONS_CHANGED` 信封过 Listener 泵；
D5 双订阅靠 dispatch 归组点的扇出臂近似成立，D6 清场仍走 `Arc<Router>`
envelope。merge 票挂账的 **"pi-N 命名语义归位 agent 域"** 随本票落地：
命名规则（per-container 名额、永不复用）现嵌在 workspace-overview 两条
创建需求里，与该能力"presentation and UI interaction only"的边界声明不符。

## What Changes

- **agent-service → kameo actor（整对服务半边）**：`service_core::Service`
  退役——typed Message（select/create/close/attach/watch）取代 Envelope
  kind；`StatusTick` 自寻址信封 25ms 循环改 typed 自投；corr `reply_to`
  回执改嵌入式 oneshot（OpCall 先例）；`emit_sessions()` 信封广播改
  PushPort（arc-swap 快照 + typed 直订）；watch 握手改订阅注册表。
  pi-N 名额计数已在本服务（`counters: root → N`），随 actor 迁移零改。
- **SessionsVM → `agent-service/src/vm/`（整对 VM 半边）**：投影镜像 +
  attach 挂载 API 迁域 crate kameo VM（asset/workspace 同款三态出口、
  16ms 版本门、try-send fail-fast 信箱）。**三本 corr 台账蒸发**：
  `pending_attach` → typed 在途、`pending_ops` 标签簿记 → OpCall 就地
  配对、route_error 认领随 corr 消亡。
- **D5 桥升级**：dispatch `batch.sessions` 扇出臂删除，WorkspaceVM
  **直订** agent-service PushPort——两 VM 各自从源头取数，view-model
  spec "neither pulls a copy through the other" 由桥接近似升为字面成立。
- **D6 typed 清场**：`RouterClosePort`（`Arc<Router>` + `CloseReq`
  envelope）退役，workspace `ClosePort` trait 的 shell 实现改 typed ask
  直达 agent actor（workspace-service contract 注记点名的阶段 3）。
- **GUI 接线**：create/select/close/attach 改命令出口，select→active→
  焦点链路随 typed 命令与效果消息走（gpui 焦点句柄仍在 GUI 侧）；
  `batch.sessions` 消费臂退役；service_layer agent 工厂改适配壳
  （裸 spawn + panic 只上报不拉起，前两票同款）。
- **spec 重组（选项 2）**：**新建 `agent-service` capability**——pi-N
  命名语义（per-project 与 per-worktree 名额相互独立、N 从 1 起、同
  容器永不复用、显示名 `<container-last-segment>/pi-N`）从
  workspace-overview 迁入；workspace-overview 两条创建需求改写为纯
  affordance/display（按钮、显示、置 active），行为逐字保真。

## Capabilities

**New Capabilities:**
- `agent-service`：进程内 agent 会话服务的契约——会话生命周期控制
  （create/select/close/attach/watch 的 ask 语义与失败点名）、
  per-container 命名、状态三态与投影推送。首批评级即 pi-N 命名语义
  迁入；后续服务侧需求归位于此。

**Modified Capabilities:**
- `workspace-overview`：`Project session creation`、`Worktree session
  creation` 两条需求剥离命名语义（名额规则移交 `agent-service`），
  `[+ agent]` affordance、行内显示、置 active、行序场景原样保留。

## Impact

- **代码**：`crates/agent-service/src/service.rs`（968 行旧 Service）→
  actor 化并增 `src/vm/`（VM 半边）；`crates/view-model-layer/src/
  domains/sessions.rs`（197 行）退役（再导出改道，workspace/solution
  先例）；`src/service_layer.rs`（agent 工厂/调用面/`batch.sessions`
  桶/D5 扇出臂）；`src/domain_shells.rs` 与 `crates/view-model-layer/
  src/lib.rs`（`RouterClosePort` 退役）。
- **依赖方向**：workspace-service 对 agent 的清场边 typed 化，service
  crate 零 service-manager 依赖保持；agent-service 不新增跨 crate 依赖
  （七件会话词汇已在 `contracts::shared`）。
- **测试**：基线 648 passed ——信封/台账机制钉随机制删（逐条记 5.1
  例外），新钉覆盖 typed 自投 tick、PushPort 直订、名额随迁钉、
  在途 typed 化、latest-wins。
- **不做**：view 搬 crate 结构侧票；阶段 4（Router/Listener/Instances
  删除、vml crate 消亡）；TabsVM 与 gpui 焦点对齐（GUI 侧保留）。
