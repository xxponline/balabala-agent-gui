# Design

## Context

见 proposal.md - Why。试点归档件（`openspec/changes/archive/2026-12-07-asset-kameo-actor-pilot/design.md` 及其实施补记）已定型：kameo 0.22.2 裸 `prepare` + `tell().try_send()` fail-fast、`Messaging::attach_actor` + `manager.actor_handle::<A>(id)` 句柄通道、VM 三态出口（arc-swap 版本化快照 / 命令信箱 / 效果队列）、前台 16ms wake watcher、VM 自持 50ms 定时自愈、offload + 自投回环重投留痕、三块目录模板。本票全部复用，不重复论证。

现场关键事实（扫描实锤）：
- **missive**：`handle()` 只分派，存储触摸全在 `spawn_blocking` → `missive.store_done` 回投自己；`StoreDone{seq, corr, requester, result}` 带工作区代数守卫。已是 asset offload 同形。
- **lua**：单 worker 线程 + `mpsc::Job` + `Arc<RwLock<ServiceState>>`；`run_reindex` 五阶段每段自带代际检查点；喂文件 32/批短写锁、诊断逐文件短读锁；搜索持读锁直读活后端（部分可见性 spec）。
- **cpp**：搜索本就异步——`PendingSearch{id, env, query, generation}` 进 `Arc<Mutex<Pending>>`，写帧即返回；`cpp-lsp-reader` 读线程经 `Shared{state, pending, outbound}` 摘台账直接 reply；EOF 摘本代 pending 回空（"谁先摘到谁回"）。进程停止 = Drop（`client = None` 即杀+收尸）。
- **config**：`submit_config` 标 `#[allow(dead_code)]`，生产零调用；cpp 配置 ask 走 `submit_cpp_set_clangd_path` → cpp 控制台账（`CtrlOp::CppSetClangdPath`），不进 `pending_config`。

## Goals / Non-Goals

**Goals:**
- 三整对迁上 actor 通路，行为合同逐字保留（部分可见性粒度、节流、代际中止、失败点名、单一写者）。
- 定型两个可复用模式件：**分块自投**（长任务 = 有界 handler 消息流）与**嵌入式回执通道**（异步请求配对 = 消息内嵌 oneshot），供 agent/sessions 票直接复用。
- 拆四条入站桶/分发臂，`InboundBatch` 收窄到 sessions/solution/transport。

**Non-Goals:**
- 不动 supervisor/StateChange 生命周期接缝（试点 D11 同款）；不动 Router/Instances/driver 本体（阶段 4）。
- 不迁 solution/workspace、agent/sessions、bus_health（挂账清单见 proposal）。
- 不改 GUI 三域（workspace/tabs/theme_pref）与插件 dylib 边界。
- 不做行为调参（CHUNK=32、PUSH_INTERVAL=1s、5s 截止等常数原样）。

## Decisions

**D1 批次内顺序：config 退役 → missive → lua → cpp。**
config 是零行为删除，先做清场；missive 零新模式件，纯套模板热身；lua 定型分块自投；cpp 定型嵌入式回执（其读线程形态最接近 agent/sessions，放最后为下一票铺路）。备选"lua/cpp 先行"被否：新模式件应在最简单的域上先验证模板件无回归。

**D2 分块自投（lua）：信箱即 job 队列，chunk 内联跑。**
`SetRoots` handler 做同步半边（gen++、清后端、即刻推），`create_backend` 重活走 `spawn_blocking` offload → 回投 `BackendBuilt{gen, backend, files}`；装入后自投 `IndexChunk{gen, remaining}`，每 handler 喂 ≤32 文件 + 节流推 + 自投下一块；诊断扫描同形 `DiagChunk`。代际守卫逐段原样（handler 入口比对，不符即弃）。**chunk 内联在 handler 跑**（有界 CPU）：今天搜索最坏等一记批写锁，迁后最坏等一个 chunk handler——粒度逐字相同。备选"每块 spawn_blocking"被否：后端要搬进搬出，且粒度收益为零；备选"后端留 Arc<RwLock> 共享"被否：那是把旧结构供起来，违背迁移初衷。自投满即 `try_send` 失败 → 重投留痕（asset offload 已验证件）；每代至多一块在途，信箱压力天然有界。worker 线程、`mpsc::Job`、`RwLock`、毒锁恢复函数全删。

**D3 嵌入式回执通道（cpp）：oneshot-in-message 替代 corr 台账。**
`SearchReq{query, reply: oneshot::Sender<SearchHits>}` typed tell 进 actor；handler 记 `{lsp_id → (reply, query, gen)}` 进 actor 字段、经 `ClangdBackend.request` 写帧即返回；读线程应答经 PushPort 投 `SearchResponse{gen, id, hits}`，handler 摘台账 `reply.send`；写帧失败 handler 内立即摘台账回空（同今天）。调用方 `await oneshot + 5s 截止`（试点 ask 口径，超时常量同 `VM_ASK_TIMEOUT`）。EOF 投 `Eof{gen}`，handler 摘**本代**台账回空——"谁先摘到谁回"由信箱串行天然保证不双回执。备选"kameo ask 延迟回复"被否：handler 内 await 会串行阻塞信箱；oneshot 把等待挪到调用方，信箱永远即答。此模式即 agent-service `pairing.rs` 的迁移答案，本票定型一次。

**D4 cpp 读线程留任，Shared 三件套蒸发。**
读线程是进程 IO 的本职执行流（与终端帧读线程同形），保留；它不再共享 `Arc<RwLock<State>>`/`Arc<Mutex<Pending>>`/`Arc<dyn Messaging>`，改持 PushPort + 出生代际，一切产出（握手应答/诊断/搜索应答/EOF）投 typed 消息并 stamped gen，actor 侧比对丢弃陈旧。actor 独占 `ClangdBackend`（stdin 写侧 + Drop 杀进程）；解析/起进程的重活（find_clangd、spawn、握手写）走 offload，`Started{gen, backend}` 回投装入。首推门/opener 轮询等既有缝原样换 typed 壳。

**D5 missive 纯套模板。**
`StoreDone`/`WorkspaceOpened` 变 typed 消息，`seq` 守卫原样，`corr`/`requester` 字段蒸发（ask future 直答）；`SharedStore = Arc<Mutex<Box<dyn MissiveStore>>>` 保留（SQLite 单连接纪律在 offload 侧，不变）；watch → PushPort；VM 工作区绑定自愈改自持 50ms 定时（试点件）；debug 结构化调用台账（`pending_missive_debug` corr）改 ask + 序号回执原样。

**D6 VM 侧三域同模板。**
各域 VM actor 三态出口（arc-swap 快照 / 命令信箱 / 效果队列）、前台 16ms wake watcher（asset 同款，`*_WAKE_INTERVAL_MS` 常量）、watch 握手改 PushPort + 自持定时自愈、控制台账（lua/cpp 的 `CtrlOp`）改 ask 直答。vml 对三域退化为纯再导出（asset 同款，保 `view_model_layer::LuaVM` 等读口路径）。

**D7 config 退役 = 删除，不是迁移。**
删 `ConfigVM`（27 行）、`ServiceLayer::submit_config`、`InboundBatch.config` 桶、drain 的 config 归组臂、相关测试。验证：grep 生产零引用 + 全仓回归绿。`service-config` crate（load/save 纯函数）不动——它是 cpp 配置落盘的依赖，与死账本无关。

**D8 观测面按域归因。**
BusHealthVM 的 `asset_send_fails`/`asset_ask_timeouts` 泛化为按域计数（四域各一对，或 `HashMap<域, 计数>`——取后者，debug 签第六行按域展开）。脏门采样纪律不变（试点 D9）。

**D9 句柄通道与生命周期接缝原样。**
`attach_actor`/`actor_handle` 每实例槽随 manager 生死；supervisor 状态机、StateChange 事件、loader 接缝不动（试点 D11）。三域旧 Envelope 入口（`handle()` 的 KIND 分发）退役，grep 无活残留。

**D10 测试策略。**
纯核测试保持"喂消息、断状态"（lua 五阶段、cpp pending 配对、missive 不变量链原样直驱 actor 状态核）。新增模式件用例：lua **块间插队**（索引进行中发搜索 ask，断言拿到部分状态且不等整轮）、**代际中止**（chunk 在途时新注入，断言陈旧块不落地）；cpp **EOF 摘台账回空**、**写帧失败立即回空**、**oneshot 超时点名**；三域各一 mailbox-full fail-fast 用例；VM 无窗驱动 + wake 竞态用例套 asset 模板。门闩 actor（`spawn_bridged_gated` 同款）供确定性超时。

**D11 目录模板照抄。**
三域 crate 各重组为 `service/`（mod.rs + 状态核 + offload + tests）、`vm/`（mod.rs）、`view/`（原 panel/view），`contract.rs` 留根。依赖方向钉死：vm → service + contract、view → contract、service → contract。

## Risks / Trade-offs

- [chunk 内联占 tokio worker] → 有界（32 文件/块，与今天锁粒度同量级）；CHUNK 常量可调；重活只有 create_backend，已 offload。
- [自投 chunk 遇信箱满] → fail-fast 重投留痕（asset 已验证）；每代至多一块在途，压力天然有界；重投失败计数进 D8 观测面。
- [cpp 读线程比 actor 活得久] → PushPort 投递失败即留痕丢弃（actor 已死 = 实例已卸载，进程随 Drop 收尸）；读线程 EOF 自然退出，无泄漏形状（与今天同）。
- [lua 诊断扫描中途中止的部分收集落地] → 代际守卫在每文件 handler 入口比对，陈旧收集随消息丢弃（今天"已收集部分不落地"逐字保留）。
- [config 删除误伤] → 死代码实锤（`#[allow(dead_code)]` + 生产 grep 零调用）；删除独立成组先行，回归绿再继续。
- [三域同票体量] → 按域分组、组间回归闸；任一域受阻不拖累已绿域（任务组可独立验收）。
- [模式件定型偏差] → D2/D3 各配专属用例（块间插队、EOF 摘台账），agent/sessions 票复用前已有实证。

## Migration Plan

1. config 退役（独立组，零行为变化，回归闸）。
2. missive 整对（模板件验证，回归闸）。
3. lua 整对（分块自投定型 + 专属用例，回归闸）。
4. cpp 整对（嵌入式回执定型 + 专属用例，回归闸）。
5. 观测面泛化 + 主 crate 接线收口（三域 wake watcher、入站臂拆除、InboundBatch 收窄）。
6. 全仓回归 + 链路验收（三域各走一遍真实业务链，日志确认零泵相位）。

回滚：每组独立 commit 序列，域组内旧入口在新链路验收前保留编译可达（asset 同款过渡纪律）；组验收后删旧入口。

## Open Questions

（无阻塞项。lua chunk 内联 vs offload 已在 D2 拍板；cpp 配置小写盘内联 vs offload 随 D4 的 offload 纪律统一走 offload，实施时若测得 µs 级可在组内复议，不改任务结构。）

## 实施补记（apply 期定案，不改行为合同）

- **missive 操作 = 嵌入式回执通道（D3 模式件，非 kameo ask）**：spec
  "Message handler never blocks on storage / Slow storage does not stall
  other requests" 要求存储 offload 期间信箱不阻塞 —— kameo ask 在 handler
  内 await 会串行阻塞信箱，故 `OpCall{op, reply: oneshot}` tell 进信箱，
  handler 起 offload 即返回，`StoreDone` 落地时经 oneshot 直答（调用方
  自持 5s 截止）。D5 "ask 直答" 的落形 = oneshot 直答，corr/requester
  蒸发不变。`GetState` 纯内存读仍走 kameo ask。
- **missive VM 效果出口退化**：旧域 `note_route_error` 落 debug 结果而非
  notice（无红条需求）——新 VM 不设效果队列，失败一律落 debug 回执
  （操作）或计数+日志（绑定自愈），行为逐字保留。
- **纯核测试缝**：`self_ref` 缺位时存储工作内联跑、结果直接落地
  （`#[cfg(test)]`）——状态机语义与 actor 通路逐字一致；慢存储不阻塞
  信箱 / fail-fast 的钉在 `actor_tests` 真 actor 上验。
- **实拍验证环境偏差（task 2.4 / 6.2）**：Launcher 自动恢复已退场、原生窗口
  需点击交棒（bootstrap 在主窗开启时才起 actor），而本机 shell 无辅助功能
  权限（AppleScript -1743）——`cargo run` 实拍改由等价测试面兑现：
  bin 侧真窗集成测试（`missive_panel_renders_a_missive_from_the_service_mirror`、
  `lua_index_section_open_dedup_and_render`、`cpp_mirrors_land_via_actor`、
  `asset_tree_changed_fills_the_mirror`）走真实装配链 + 真 actor + 真服务
  （lua/cpp 用真桩子进程）断言全链；域 VM 纯 actor 测试（无泵快照落地）
  钉零泵相位。kameo `actor.handle_message` INFO 日志面在位，用户手动点选
  workspace 可补 headed 实拍。
- **cpp 起进程 await 而非 Started 自投（D4 细化）**：注入/配置 ask 须保留
  失败直答合同（spec: injection failure surfaced）——handler 内解析（fs
  metadata，µs 级）+ begin 同步，起进程经 `spawn_blocking` 离载并 **await**
  （等价旧 driver 阻塞语义）；读线程/opener 仍留任进程 IO，经 `ReaderPort`
  投 `ReaderEvent` 回 actor。代际原子 + 首推门集合（wire 级协调）仍与线程
  共享；`flush_trailing` 旧线程退役改 actor 自投 `send_after`。
- **观测面按域归因（D8 落形）**：`BusHealthVM.actor_counts:
  BTreeMap<&'static str, ActorDomainCounts>`（四域 send_fails/ask_timeouts），
  `sample_actor(domain, …)` 同脏门；debug 第六行按域展开。
- **missive bind handle 侧去重（headed 实拍回归修复）**：GUI 每泵拍调
  `sync_missive_workspace`；初版把去重全放 VM 内，handle 仍每拍投
  `VmBindWorkspace` + 计数（实拍日志每 50ms 一条，虽 VM 内 no-op 但
  冗余消息/计数失真）。修复：`Shared.last_bind` handle 侧同值去重
  （投递成功才记，失败不记下拍重试 —— 旧 GUI `missive_workspace`
  去重纪律逐字）；回归钉入 `unchanged_bind_is_noop`（同值重调 5 次
  零命令零计数）。