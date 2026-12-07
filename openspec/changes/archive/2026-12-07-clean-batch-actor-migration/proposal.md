# Proposal

## Why

asset 试点（归档 `2026-12-07-asset-kameo-actor-pilot`）已定型"一个域 = service/vm/view 三块 + kameo actor 整对迁移"模板，并验证了 fail-fast 有界信箱、ask future 直答、offload 自投回环、VM 自持定时自愈等全部基础件。疑点扫描确认 missive/lua/cpp 三域无架构分叉：missive 服务已是 asset 同形的 offload+回投结构；lua 的 worker 线程本质是手工 actor（分块+代际守卫），cpp 的搜索本就是异步 pending 配对。迁移它们即可拆掉三条 Envelope 入站桶与对应的泵分发臂，把阶段 4（删 Router 大杂烩）的剩余面收窄到 solution/agent/bus_health。config 域经扫描证实是死账本（`submit_config` 生产零调用，cpp 配置 ask 实际走 cpp 控制台账），顺手退役。

## What Changes

- **missive 整对迁移**：`MissiveService` + `MissiveVM` → kameo actor，三块目录（service/vm/view）。存储 offload+回投原样换 typed 壳；`StoreDone`/`WorkspaceOpened` 回投载荷变 typed 消息，corr/requester 字段蒸发（ask 直答）；watch 握手改 PushPort，VM 绑定自愈改自持定时；debug 结构化调用台账改 ask。
- **lua 整对迁移**：`LuaIndexService` + `LuaVM` → kameo actor。worker 线程、`mpsc::Job` 队列、`Arc<RwLock<ServiceState>>`、毒锁恢复全部退役——信箱即 job 队列，状态即 actor 字段。重活（create_backend）走 spawn_blocking offload；喂文件/诊断扫描改**分块自投**（每块一 handler，代际守卫原样，块间搜索 ask 插队 → "不等待整轮"的部分可见性粒度不变）。
- **cpp 整对迁移**：`CppIndexService` + `CppVM` → kameo actor。clangd 读线程留任（进程 IO 本职），共享 `Arc<Mutex<三件套>>` 蒸发：pending map 进 actor 字段，应答/诊断/EOF 经 PushPort 投 typed 消息。搜索 corr 配对改**嵌入式回执通道**（消息内嵌 `oneshot::Sender`，调用方 await + 5s 截止）。配置落盘唯一写者纪律不变。
- **config 死账本退役**：删除 `ConfigVM`、`ServiceLayer::submit_config`、`InboundBatch.config` 桶及相关测试。零行为变化（生产配置 ask 走 cpp 控制台账，迁移后改 ask 直答）。`service-config` crate（load/save 纯函数库）不动。
- **观测面扩展**：BusHealthVM 的 actor 通路计数从 asset 单域扩到四域（send_fails / ask_timeouts 按域归因）。
- 两个新模式件（分块自投、嵌入式回执通道）在 design.md 定型，供后续 agent/sessions 票复用。

## Capabilities

### New Capabilities

（无）

### Modified Capabilities

- `lua-language-service`: "Service is reachable only through the bus" 需求现文逐字要求 "every interaction SHALL travel as an envelope"、回执 "arrive as replies at the GUI mailbox"——迁移后交互走 typed actor 消息与 ask future，措辞必须改道（行为合同不变：无直调面、ask/tell 语义保留）。其余需求（ask 失败点名、推送节流、部分可见性）行为逐字保留，不动。

不另立 delta 的判定依据：`service-routing`/`view-model-layer` 经试点 sync 已是双通路泛化措辞（"Actor participation path" 覆盖整对迁移/fail-fast/ask 截止/可观测）；`missive-service` 各需求均为行为级（不变量/存储/发布视图），无 envelope 措辞；`cpp-language-service` 的 "bus ask" 措辞通路中立；`service-config` 的配对措辞不绑 corr 机制，死账本退役零行为变化。

## Impact

- **crates**：`missive-service`、`lua-language-service`、`cpp-language-service` 三 crate 目录重组为 service/vm/view 三块 + contract.rs 留根；各自 VM 从 `view-model-layer/src/domains/` 搬回域 crate（vml 退化为纯再导出，保读口路径，asset 同款）。
- **主 crate**：`src/service_layer.rs` 拆 missive/lua/cpp/config 四条入站臂与 submit_* 旧入口；`src/app.rs` 增三域前台 wake watcher（asset 同款 16ms 节拍）；`InboundBatch` 剩 sessions/solution/transport 三桶。
- **依赖**：三域 crate 增 kameo/arc-swap/tokio（asset 同款版本）；vml 对三域的依赖方向反转（再导出）。
- **测试**：各域纯核测试保持"喂消息、断状态"；kameo 驱动测试套 asset 模板（门闩 actor、竞态用例、无窗驱动）；全仓回归须绿。
- **挂账（out of scope，另立票）**：
  1. solution/workspace 混血劈分（LoadState 重试状态机随 solution 迁移蒸发，GUI 半边留主线程——一域两执行流 vs 编排整体搬 SolutionVM，待决）；
  2. agent/sessions（帧豁免 + attach/焦点最脆，D1 原排序最后；嵌入式回执通道可直接复用 pairing.rs 改造）；
  3. bus_health（数据源 = Router 计数器，阶段 4 换血时一起迁）；
  4. GUI 三域（workspace/tabs/theme_pref）spec 豁免措辞（"domain actors" 字面 vs 主线程单写者现实）；
  5. 插件 dylib 边界（ActorRef 泛型过不了 dylib；Envelope ingress 保留 vs typed extern fn，阶段 4 决）；
  6. 阶段 4 统一删除 Router/Instances/driver/InboundBatch/dispatch/Listener。