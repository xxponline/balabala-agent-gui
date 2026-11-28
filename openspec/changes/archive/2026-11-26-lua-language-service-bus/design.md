# Design

## Context

见 proposal.md - Why。以下只列约束现状：

- 归档 change `add-lua-language-service` 的 D2/D5 是本次要兑现的形态：
  单例 `OnceLock<RwLock<ServiceState>>` + crate 私有 std worker + 四个
  自由函数公开面；其 design 明写"bus service = right eventual shape"。
- 总线模板（agent/solution/asset 三例已固化）：`contract.rs`（kind +
  DTO）+ `impl Service`（`start`/`handle`）+ per-instance driver 顺序
  dispatch + `register_contract`/`register_internal`/`load` 进
  `ServiceLayer::bootstrap` + watch 握手（`Available` 后补发，规避
  loading 期 fail-fast）+ tell 推 `Arc` 快照带内 + GUI 侧
  `Listener::poll/drain` 拉模式、`pump()` 消费、`Route::Service(name)`
  发 ask（`Listener::submit`，corr 配对，回复落自己 mailbox）。
- 中间件约束：fail-fast 零缓冲（loading 期 tell 进死信、ask 立即
  `Err`）；GUI mailbox 容量 64；layer runtime `worker_threads(1)`；
  `Listener::snapshot` 按 kind 取最后一条 payload。
- debug 节不在 `notify_panels` 转发名单（非 BasePanel），自带 1s tick
  自行醒来——term_rate / threads_pipeline 同款。
- spec 约束（`debug-console`，行为全保持）：注入后"file count and
  elapsed time **once indexing completes**"、phase 三态可见、实时搜索
  无显式提交、**无 workspace / 搜不到 = 空列表且不显示错误**。

## Goals / Non-Goals

**Goals:**

- 形态对齐：lua 成为与 agent/solution/asset 同构的总线服务
  （契约 + 实例态 + ask/tell + 镜像 + watch 推送）。
- `debug-console` 的全部 UI 行为零变化（用户不可感知迁移）。
- 中间件（service-routing / service-lifecycle）与 `contracts` crate
  零改动。

**Non-Goals:**

- 新消费者：solution 注入 roots、MCP 工具面、工作台搜索框——均不在
  本 change，契约不为它们预留设计。
- worker 线程的 spawn_task 化（使索引 panic 对 supervisor 可见）——
  见 Risks，留作已知债。
- 符号搜索缓存（原 D4 既有延后项）、补全/hover（既有延后项）。
- `debug-console` / `center-tabs` spec 的任何改动。

## Decisions

### D1 — 状态迁进实例，自由函数公开面退役（备选：单例留用、服务做薄门面）

`LuaIndexService` 持 `Arc<RwLock<ServiceState>>` 字段（backend、status、
diagnostics、generation、watcher 一并入内），`set_roots` 等四件套变成
`handle()` 分支。**否决门面方案的理由**：无新消费者时门面 = 总线空转 =
纯仪式；"实例 available 但单例为空"的错位会让 fail-fast 说谎；unload
变成空壳。附带收益：状态不再进程共享 ⇒ 测试自建实例并行跑，
`TEST_LOCK` 串行锁退役；Sender 变实例字段 ⇒ 实例 drop 即 worker
`recv` 出错自然退线程（今天"静态 Sender 永生"的形状消失）。

### D2 — view 留 crate + 窄缝 `LuaHost` trait（备选：迁回 `src/debug/`）

`pub trait LuaHost: Send + Sync + 'static`，方法 ≤5 个：读镜像
（`snapshot` / `hits`）、发操作（`set_roots` / `search`）。binary 侧
`AppLuaHost`（`src/shell`，持 `WeakEntity<TerminalApp>`，读
`service_layer`）实现之；工厂在 `src/debug/mod.rs` 用
`cx.weak_entity()` 构造 host 传入。**先例**：asset `AssetHost`、agent
`TerminalBus`（"面板只表达语义，不触 `TerminalApp` 类型"）。**否决
迁回**：交互式 crate 视图两先例 vs 只读观测节/表单；归档 D1
"view 住 crate" 不必推翻；210 行 view_tests 不搬家。view 的 1s tick
保留（醒来改为读 host 镜像）。

### D3 — 契约形状：两 ask 两 tell，单快照 kind，query 回显

```
contract.rs (crates/lua-language-service)
  KIND_LUA_SET_ROOTS   ask  SetRootsReq { roots: Vec<PathBuf> }
                       ->   KIND_LUA_OP_REPLY  OpResult (ack / Err)
  KIND_LUA_SEARCH      ask  SearchReq { query: String }
                       ->   KIND_LUA_SEARCH_REPLY SearchHits { query, hits }
  KIND_LUA_WATCH       tell WatchReq          (GUI -> 服务, 记 watcher)
  KIND_LUA_INDEX_CHANGED tell IndexChanged(Arc<IndexSnapshot>)
                       IndexSnapshot { status: IndexStatus,
                                       diagnostics: Arc<[LuaDiagnostic]> }
```

- **一个推送 kind**：诊断只在 Idle 那封里变化，`Listener::snapshot`
  按 kind 取恰好够用；`Arc` 带内 ⇒ 逐推零克隆。
- **query 回显**：宿主按 `query == 当前输入` 比对，陈旧回执直接丢——
  超时/迟到的 route error 也走同一路，**不进 notice**
  （spec: no error is shown）。
- 归属：契约住服务 crate 的 `contract` 模块（asset/solution/agent
  惯例），不进 `contracts` crate（无双向共享类型）。
- 契约 marker `LuaContract` + `register_contract("lua", …)`，服务名
  **`"lua"`**（域名风格对齐 agent/solution/asset；section id
  `lua-index` 不动）。

### D4 — 推送语义：phase 转换必推 + 进度 ≥1s 节流，worker 直推

worker 在每个状态写点比较"距上次推送 ≥1s 或 phase 已翻转"，满足才
`ctx.messaging.tell` 到 watcher（`Messaging: Send + Sync`，跨线程可用；
watcher id 存共享状态）。**否决逐变推**：`file_count` 每 32 文件涨一次，
万文件 = ~300 封，mailbox 64 容量下死信风暴。**否决仅转换**：调试节
看着索引进条是存在意义，1/s 成本近零。握手时序沿用
`watch_sent` 模式：bootstrap 订阅状态翻转，`pump()` 见 `Available`
补发 `KIND_LUA_WATCH`（并入现有补发循环的 tuple 数组）。

### D5 — worker 实例字段、惰性 spawn；search 落 driver

`start()` 不起线程；首个 `set_roots` 分支内 `Option<Sender>` 惰性建
（保持"不注入不起索引"，release idle 实例零线程）。代际 abort、分批
喂文件、诊断 sweep 逻辑原样搬家——**本 change 只挪家不改算法**。
search 在 `handle()` 内同步答（读锁 + 线性扫描），与 asset"handle 只做
同步簿记"同纪律；见 Risks 第 1 条。

### D6 — 注册不门控

`bootstrap` 无条件 `register_contract` + `register_internal` + `load` +
`subscribe_state` + 补发元组加一项。release 里是零线程 idle 实例
（无消费者 ⇒ 永不 `set_roots`），换 bootstrap 无 cfg 分支、release/
debug 行为一致，与归档 D6"库为未来消费者留在 release"同向。

### D7 — GUI 侧管路（`src/service_layer.rs`）

- 镜像：`lua_view: Option<IndexSnapshot>`（INDEX_CHANGED 落）、
  `lua_hits: (String /*query*/, Vec<SymbolHit>)`（SEARCH_REPLY 落，
  query 不符即丢）。
- 台账：`pending_search: HashMap<Corr, String>`（新 submit 覆盖式清理
  旧 corr）；`set_roots` 走 `pending_ops` 复用 notice 配对（失败 =
  "注入失败: …"）。
- `submit_lua_set_roots` / `submit_lua_search` 走
  `Route::Service("lua")`，`listener.submit` 默认超时。
- search 的 route error 配对到 `pending_search` 后**静默移除**
  （不 push_notice——spec 禁止显示错误）。

### D8 — 测试策略

- crate 内 testkit（仿 service-core 的 `TestMessaging`）：构造
  `ServiceCtx` 直接 `block_on(handle(env))`，断言出站信封与状态；
  `wait_settled` 变实例方法轮询。**`TEST_LOCK` 删除**——无静态状态，
  service_tests / view_tests 并行互不干扰。
- `view_tests`：注入 fake `LuaHost`（内存镜像 + 记录 submit），
  断言比今天操纵单例更干净。
- binary `lua_index_tests`：改走 `service_layer`（注入 =
  `submit_lua_set_roots`，等待 = 泵循环直到镜像 Idle），与
  `asset_overview_tests` 同构。
- 行文渲染函数（`status_row` 等）不动——渲染与测试同源的约定保持。

## Risks / Trade-offs

- [search 从 GUI 线程迁到共享 `worker_threads(1)` 的 driver，病态大
  工作区的线性扫描会短暂卡住所有服务的 handler] → 现实量级（数千
  decls）为亚毫秒；缓存仍是原 D4 的延后项，API 形状不变。
- [worker panic 对 supervisor 不可见（现状即有，本次不修）] → 记为
  已知债：索引线程死亡时 status 停在 InProgress 且无错误，可观测但
  不自动恢复；后续 spawn_task 化单独成 change。
- [1/s 节流 ⇒ 中途 `files=N` 最多滞后 1s，phase 转换封即时] → spec
  只要求完成后正确，滞后是调试节可接受的精度。
- [启动窗口内注入会收到失败 notice（今天直调无此失败）] → 这正是
  ask 化的目的（用户操作失败必须可见）；窗口为毫秒级，重试即成功。
- [窄缝 trait 是一份额外接口，与契约词汇并存] → 方法返回类型直接用
  契约类型（`IndexSnapshot`/`SymbolHit`），零新词汇；宿主实现约 60 行
  （asset 同量级）。

## Migration Plan

单 change 内按 tasks 顺序推进，每步可编译。过渡形态是**双面并存**：
单例与自由函数原样保留（view 与 binary 侧 `lua_index_tests` 仍依赖），
新实例服务并列而生——两者共享同一份以 `Arc<RwLock<ServiceState>>` 为
参数的核心逻辑（state/worker/代际只写一份），互不接线、互不混用：

1. crate 内契约 + 实例态服务核心（与单例并存）→ 2. `service_layer`
   注册/握手/泵/镜像 → 3. `LuaHost` 窄缝 + view 切换 + 工厂 →
   4. 删自由函数、单例、`TEST_LOCK` 与旧测试，测试重写收口。

回滚：整体 revert 即回到单例形态，无数据迁移、无持久化状态。

## Open Questions

无。
