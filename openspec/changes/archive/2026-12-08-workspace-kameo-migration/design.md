# Design

## Context

workspace 域今天的数据链：`SolutionService`（driver task，`ServiceCtx` +
Envelope 分发）→ Router outlet → GUI Listener → 50ms 泵 drain →
`InboundBatch.solution` 桶 → dispatch → `Entity<WorkspaceVM>`（vml crate，
1200 行 + 14 测试）。打开编排三段式：shell `begin_open` 起 epoch + 后台
`probe_open` task → probe 过门后 `LoadState::Pending`（5s 死线 + 50ms
submit 重试闸 + corr）→ 泵拍 `advance_open` 拉回执 → `commit_open` 落树 +
副作用（MRU/cpp watch/missive 绑定/asset 注册/清场）。操作台账 corr→action_id、
load 台账 corr 集合、git 完成事件无 corr 走 notice——全部是自定义消息簿记。

模板已在四域验证（asset 试点 + clean-batch）：service/vm 整对 actor、三态
出口（arc-swap 快照/命令信箱/效果队列）、前台 16ms wake watcher、try-send
fail-fast、嵌入式 oneshot 回执（missive OpCall）、offload 自投回环、
PushPort 订阅、`attach_actor`/`actor_handle` 每实例槽、supervisor 接缝不动。
kameo 0.22.2 / arc-swap 已在编译单元。动机与范围见 proposal.md；行为合同见
specs/workspace-service delta。

特殊约束（merge-workspace-domain 定案，本票必须保全）：
- **P1**：VM 间只允许轻量通知性调用；跨域数据自订阅，不经第三方 VM 转手。
- **T2 双订阅**：WorkspaceVM 与 SessionsVM 各自订阅 agent 投影（sessions
  域未迁，仍在旧通路——共存期桥接是本票独有的新模式件）。
- **B2 清场**：`clear_all_sessions` 判决+发信都在 VM（`&self` 只读、直调
  agent-service），零状态写入。
- **3.2 方案 1**：worktree 门的 canon 比较键在 ingestion 边界（shell）算好
  作参数，raw 字段不动（行 id 锚点）。
- **3.3 单源**：`tree_view_override` 测试缝单源在 VM。

## Goals / Non-Goals

**Goals:**
- workspace 域服务侧+VM 侧整对改道 actor，旧 Envelope 入口/桶/台账 grep
  零活残留。
- 打开编排收敛为 `open(path)` 单 ask：`LoadState`/epoch/submit 重试闸/
  `advance_open`/`abandon_load` 全链蒸发，外部可观察行为逐字保留。
- 共存期桥接定型：未迁域（agent/sessions）的投影如何喂已迁 VM——
  transport 扇出，供阶段 3 反向参考。
- 挂账裁定落地：asset 注册/书信绑定命令归属（保留 shell 同步点）。

**Non-Goals:**
- 不动 agent/sessions 域（阶段 3：pi-N 命名归位、attach/焦点迁移）。
- 不删 Router/Listener/driver/Instances（阶段 4）；不动 TabsVM/焦点对齐。
- 不搬 view 进域 crate（`workspace_overview`/`solution_config` 的
  `WeakEntity<TerminalApp>`/ui-widgets 解耦属正交结构票，见 D8）。
- 不动 launcher 区（LauncherVM 不挂总线，merge 票已定）、supervisor/
  StateChange 生命周期接缝、`AgentTerminal` 高速信道豁免、持久化格式。
- 不做 asset 侧自订阅 workspace 交树（asset 域改动，超出本票）。

## Decisions

**D1 整对迁移，模板照抄，目录两块半。**
`workspace-service/src/` 重组：`service/`（actor + 状态核 + offload +
测试组；`service.rs` 2702 行拆入）、`vm/`（WorkspaceVM actor +
WorkspaceDomain handle + 快照/效果/计数 + 测试；自 vml `domains/workspace.rs`
搬回）、`contract.rs` 留根（typed Message 同居）；`loader.rs`/`git/`/
`lifecycle.rs`/`valid_checker.rs` 纯函数模块留根不动。依赖方向钉死：
vm → service + contract，service → contract，service 不认识 vm。
**view 不搬**（偏离 asset 三块模板，明记）：workspace 两面板持
`WeakEntity<TerminalApp>` 与主 crate ui widgets，搬 crate 需先做宿主缝
解耦（asset view "面板只表达语义"先例）——那是零行为变化的结构票，混进
actor 迁移违背单一关注点刀口（T4 乙同款纪律）。view 读口经 vml 再导出
路径不变，本票只改它拿快照的方式。备选"全三块照抄"被否：爆炸半径
+2000 行视图搬家与宿主缝重构，收益纯结构。

**D2 打开合一 = 服务 `Open(path)` 单 ask + VM 代际守卫。**
- 服务侧：`Open` handler 把 probe（marker 校验，`spawn_blocking` offload）
  与 load（读 solutions + 展开 + git worktree 列举 offload）串成一段，
  产出 `Result<TreeSnapshot, OpenError>` 经嵌入式 oneshot 直答（missive
  OpCall 同款——handler 内不 await 阻塞活，offload 回投后摘台账回信）。
  probe 失败与 load 失败同为 `OpenError`，文案口径逐字保留（"does not
  exist"/"has no workspace marker"/corrupt msg/解析失败）。
- VM 侧：`Open` 命令 handler `gen++`（代际取代 epoch），spawn 任务
  `ask Open(path) + 5s 截止`（调用方持有死线，asset ask 口径），结果自投
  `OpenOutcome{gen, result}`；handler 比对 gen，陈旧即弃（不弹框不落树）。
  latest-wins 语义 = 今天 `two_begin_opens_settle_on_latest_workspace`。
- 服务句柄未就位（未 Available）：VM 自持 50ms tell-after 重试（asset
  register 自愈同款），死线内重试、过线点名失败——取代今天 submit 重试闸
  的可观察行为（失败文案沿用"点名"口径）。
- `LoadState`/`LoadEpoch`/`open_now`/`note_probe_*`/`note_submitted`/
  `next_try`/`note_expired`/`advance_open`/`abandon_load` 全链删除。
  快照携带今天在屏的打开观测面（in-flight 标志 + `open_failure` sticky）。
- 死线语义微移（明记）：今天死线自 probe 过门起算，新死线覆盖 probe+load
  全程。probe 是本地 fs stat（毫秒级），差异不可观察；spec ADDED 需求
  按新口径钉死。
- 备选"probe 留 shell 后台 task"被否：那保留两段式与 epoch 守卫，
  合一收益归零；probe 的 fs 本就是服务侧职责（lifecycle 纯函数已在
  workspace-service）。

**D3 操作台账蒸发 = OpCall 嵌入式回执（missive D5 同款）。**
solution 操作（add/configure/git invoke/worktree create/delete/sync）改
`OpCall{op, reply: oneshot}` typed tell；accepted 即答（git 类秒回
accepted，完成另走 D4 notice）；`corr→(action_id, 标签)` 台账、
`load_results` corr 集合、`note_route_error` 配对臂删除。调用方
（VM actor spawn 任务）持 5s 截止，超时点名。

**D4 推送改道 = PushPort typed tell。**
watch 握手 = 服务记订阅者 `ActorRef`（取代 `Route::Instance(watcher)` +
`solution_watch_sent` 账）；`TreeChanged`/`GitOpFinished{action_id,
statuses, reason}` typed 直达 VM actor。git offload 保留阻塞池纪律
（solution-git-offload D1/D2），`spawn_task` 回投改 actor 自投
（asset 枚举链同款，满即 try-send 失败留痕）。行徽标/notice 文案语义
逐字保留。

**D5 共存期桥接 = transport 扇出（本票新模式件）。**
sessions 投影今天经泵进 `batch.sessions` → SessionsVM 实体。迁移后
dispatch 在同一归组点**另发** typed `SessionsProjection{view, gate_keys}`
tell 给 WorkspaceVM actor：canon 比较键仍在 shell ingestion 边界算
（宿主能力 IO 不进 actor，3.2 方案 1 保全），raw `SessionView` 原样。
**这是 transport 层扇出、不是 VM↔VM 转手**——两个 VM 各自从源头
（agent-service 投影经 transport）取数，P1 与 view-model spec
"neither pulls a copy through the other" 结构性成立。备选
"SessionsVM 转发给 WorkspaceVM"被否：第三方 VM 转手，spec 明文禁止。
阶段 3 agent/sessions 迁移后，此桥自然升级为 WorkspaceVM 直订
agent-service PushPort（扇出臂删除）。

**D6 agent 边保留 envelope 到阶段 3。**
`clear_all_sessions`（B2）与 worktree 门判决读 `sessions_view` 的逻辑
原样搬进 actor handler；对 agent-service 的 close 发信仍走
`Arc<Router>` + `CloseReq` envelope（agent 未迁，没有 typed 入口）。
整对迁移规则不破坏：**本域自己的消息全部 typed**；跨域边指向未迁域
时走旧通路，与 asset 试点期 `sync_asset_registration` 触发仍随泵同款
共存纪律。actor 持 `Arc<Router>` 是 Send 只读句柄，handler 内 try-send
即返，不阻塞信箱。阶段 3 改 typed。

**D7 共享词汇迁 contracts（ActionDesc 先例）。**
WorkspaceVM 搬进 workspace-service 后需要 agent 契约的投影/关闭动词。
迁 `contracts::shared`：`SessionId/SessionStatus/SessionInfo/SessionView/
SessionsChanged/CloseReq/KIND_CLOSE`（7 件，依赖闭包已核，全部自包含
std-only）；agent-service contract 原路径 `pub use` re-export——全仓
既有 use 路径零改写。备选"workspace-service 直依赖 agent-service"被否：
contracts crate 注释明文原则（共享类型不住单一服务，避免服务间编译期
耦合）；且 agent-service 是重 crate（pty/终端总线），为 7 个类型拉整条
依赖边不值。

**D8 GUI 接线（asset D8 同款）。**
- `WorkspaceDomain` handle：`snapshot()/version()/commands/effects/
  counters`；装配期 `actor_handle` 直注服务句柄（每实例槽，无全局表）；
  STATE_CHANGE→Available 臂换绑（typed，幂等）。
- `begin_open` 改 `domain.open(path)` 命令；`commit_open` 编排退役——
  VM 落树后发效果：`OpenLanded{path}`（shell 执行 MRU push/cpp watch 等
  IO 副作用，D25 纪律：IO 在壳、事实作参数）、`Fatal{msg}`（shell 在
  update lease 外 `surface_fatal`，D8 旧纪律保全）、`Notify`。
  清场在 VM 内（B2 不变，open 落地 handler 里判决+发信）。
- workspace wake watcher（`WORKSPACE_WAKE_INTERVAL_MS = 16`，版本号
  两道门，asset 同款）；`notify_panels` 的 workspace 分支退役。
- `service_layer.workspace_of/with_workspace_mut` 读口改快照；
  `submit_solution_load/take_load_result/abandon_load` 退役。
- **挂账裁定：asset 注册/书信绑定保留 shell 同步点**
  （`sync_asset_registration`/`sync_missive_workspace`），触发从
  "每泵拍"改为"workspace 快照版本变化"（wake 后 O(1) 投影比对纪律
  原样）。备选"WorkspaceVM 直推 AssetVM/MissiveVM"被否：交树是数据
  搬运，VM↔VM 推送踩 P1"不互相拉取或搬运数据"灰区；spec 纯正形态是
  asset 侧自订阅 workspace 服务投影——那是 asset 域改动，另立。
  shell 是宿主/transport 不是 VM，同步点不违反任何纪律。

**D9 命名与退役面。**
`SolutionService` → `WorkspaceService`（actor 化顺带归位，crate 名早已
workspace-service）；`KIND_LOAD/GET_TREE/ACTION/WATCH/OP_REPLY/
TREE_CHANGED/GIT_OP_FINISHED` 常量随 Envelope 入口退役（grep 零活残留）；
vml `domains/workspace.rs`/`domains/solution.rs`（worktree_gate 残留）
退役为再导出，`types::solution` 门面与 `view_model_layer::WorkspaceVM`
读口路径不变。`InboundBatch` 收窄至 sessions/transport 两桶。

**D10 观测面按域归因。**
BusHealthVM `actor_counts` 补 workspace 一对（send_fails/ask_timeouts），
debug 第六行按域展开（clean-batch D8 同款）；投递失败/超时落 logging，
不留暗账。

**D11 生命周期接缝不动。**
supervisor 状态机、StateChange 事件、`attach_actor`/`actor_handle`、
loader 接缝原样（asset D11）；kameo 自动重启禁用，崩溃只上报 Supervisor。
服务工厂改 actor 适配壳（asset 同款），`workspace_service_factory`
签名不变。

**D12 测试策略与断言口径。**
- 纯核测试保持"喂消息、断状态"：服务 22 + VM 14 + lifecycle 5 随迁
  直驱 actor 状态核；`tree_view_override` 单源缝随 VM 进 crate
  `cfg(test)`（跨 crate 测试缝按 asset 先例 feature 化，如需）。
- app.rs 打开链集成测试改 wake/`advance_clock` 驱动；门闩 actor
  （`spawn_bridged_gated` 同款）供确定性超时。
- 模板件用例照抄：mailbox-full fail-fast、wake 竞态（版本落在 wake 与
  paint 之间不丢）、latest-wins（两次 open 陈旧不弹框）、死线点名、
  offload 不在 actor 执行流（git 大仓）、EOF/服务停 → 在途 ask 回空。
- **断言口径**：期望值零改写；驱动缝/subject 绑定按新观测面适配
  （asset"泵滞后断言换代"先例），例外逐条记 tasks.md。今天
  `advance_open` 的泵拍时序断言（重试闸烧穿等）换到等价可观测面
  （死线过线点名、重试期内不弹框），语义不变判据换位。

## Risks / Trade-offs

- [打开死线覆盖 probe 后微移] → probe 毫秒级本地 fs，差异不可观察；
  spec ADDED 按新口径钉死，集成测试（startup/switch/reload 失败链）
  逐条对照。
- [双通路共存期 sessions 扇出与树变更时序错位：树先到、sessions 后到
  （或反之）→ 中间帧 join 结果与今天不同] → 终态一致（两投影各自落地
  后 join 收敛）；测试 `run_until_parked` 断终态；中间帧本就无合同
  （今天泵拍粒度同样是任意的）。
- [actor 持 Arc<Router> 被误读为"域分裂两条通路"] → D6 明记：整对
  规则约束本域消息；跨域边随对方域的迁移票改道。spec "Actor
  participation path" 的整对场景按本域口径验收。
- [contracts 迁 7 件引 agent-service 内部 use 断链] → re-export 保路径，
  编译期即验证；全仓 grep 直路径引用为零后收口。
- [git offload 自投满即失败 → 完成事件丢失] → asset 已验证件：重投
  留痕 + 计数；git 完成是 notice 语义，丢失可观测（BusHealth）不可静默。
- [view 不搬被误读为模板破例成常态] → D1 明记偏离与理由；结构票另立
  后归位，阶段 4 前收口。
- [submit 重试闸语义（烧穿点名）在 ask 口径下漂移] → D2 自持重试 +
  死线点名保留可观察行为；D12 时序断言换代逐条记录。

## Migration Plan

1. contracts 共享词汇迁移 + re-export（纯编译面，全仓绿先行）。
2. 服务 actor 落地（状态核搬壳 + Open 合一 + PushPort + offload 自投），
   旧 Envelope 入口同票退役；服务侧测试直驱。
3. VM actor + WorkspaceDomain + wake 接线；`LoadState` 链与
   `InboundBatch.solution` 桶蒸发；dispatch 扇出臂上线。
4. GUI 读口/效果/同步点收口；app.rs 集成测试换代；模板件用例补齐。
5. 全量验证：断言 diff 审计（例外逐条）、clippy --locked、grep 退役面
   零残留、HEAD worktree 场景对照。
6. 回滚 = revert 本 change（旧通路代码随票拆除，revert 整体回退）；
   agent/sessions 与 launcher 全程不受影响。
7. 后续：阶段 3 agent/sessions（pi-N 归位、attach/焦点、D5 桥升级、
   D6 router 边改 typed）；view 搬 crate 结构票；阶段 4 删 Router 大杂烩、
   vml crate 消亡。

## Open Questions

- wake 查检间隔最终数值（初值 16ms，四域同款）——验收后调参，不影响
  行为合同与任务结构。
- `OpenError` 是否细分 probe/load 两型供观测面归因——实现期按日志面
  需要定，不影响 spec（失败文案口径已钉）。