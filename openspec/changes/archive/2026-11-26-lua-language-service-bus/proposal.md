# Proposal

## Why

`lua-language-service` 是最后一个游离在总线外的领域能力：状态住在进程级
`OnceLock` 单例里，公开面是四个自由函数，debug 节每帧直读直调——而
agent / solution / asset 早已是「contract + `impl Service` + 镜像 + ask」
的统一形态。单例是归档 change `add-lua-language-service` 里明确的 v1 暂缓
项（"graduate to a bus service when a third consumer appears"）；现在没有
新消费者，但形态不齐的代价已经开始计费：状态归属两套口径、GUI 绕过
participant parity 直插服务内部、无 load/unload 生命周期。本次以形态对齐
为唯一动机把它迁上总线。

## What Changes

- **BREAKING**：退役 `set_roots` / `search_symbols` / `diagnostics_all` /
  `index_status` 四个自由函数公开面；状态从 `OnceLock` 单例迁进
  `LuaIndexService` 实例（`Arc<RwLock<ServiceState>>` 作实例字段）。
- 新增 `contract.rs`：`set_roots` / `search` 两个 ask、`watch` /
  `index_changed` 两个 tell，快照 DTO（`IndexStatus` + 诊断，
  `Arc` 带内下传）。
- `ServiceLayer::bootstrap` 注册并装载 `"lua"` 服务（不加
  `cfg(debug_assertions)` 门控，release 常驻 idle 实例）、订阅状态翻转、
  按 `Available` 时序补发 watch 握手；`pump()` 消费回执与推送，
  落 `lua_view` 镜像与搜索结果镜像，新增
  `submit_lua_set_roots` / `submit_lua_search`。
- debug 节 `LuaIndexView` 从直读自由函数改为经窄缝
  `LuaHost` trait（asset `AssetHost` / agent `TerminalBus` 同款）读镜像、
  发 ask；view 与 view 测试留在 crate 内，宿主实现落 `src/shell`。
- 索引 worker 从静态线程改为实例字段、首个 `set_roots` 惰性起线程
  （unload 即自然停线程）；推送语义 = phase 转换必推 + 进度 ≥1s 节流。
- 测试：`TEST_LOCK` 进程级串行锁退役（实例态、测试自建实例并行跑）；
  `service_tests` 改为测试 ctx 驱动 `handle()`，`view_tests` 注入 fake
  host，binary 侧 `lua_index_tests` 改走 `service_layer`。

## Capabilities

### New Capabilities

（无）

### Modified Capabilities

- `lua-language-service`: 新增投递语义层需求——GUI 与服务之间只经
  信封通信（无直调公开面）、root 注入走 ask 并回执失败点名、索引状态与
  诊断经 watch 推送（转换必推 + 节流进度、快照带内）、搜索失败/无
  workspace 一律渲染为空列表不报错。既有五条需求（全量替换、按名搜索、
  全工作区诊断、后台分析、后端中立类型）行为保持不变，仅其承载面从
  自由函数移到契约类型。

## Impact

- **代码**：`crates/lua-language-service`（新增 contract、service 改造、
  view 改窄缝、Cargo 增 `service-core` 依赖）、`src/service_layer.rs`
  （bootstrap/pump/submit/镜像）、`src/shell/mod.rs`（`AppLuaHost`
  实现）、`src/debug/mod.rs`（工厂传 host）、三处测试文件重写。
- **契约**：新增 `lua` 契约名与四个 kind；不动 `contracts` crate、不动
  中间件（service-routing / service-lifecycle 零改动）。
- **不受影响**：`debug-console` spec 的 UI 行为全部保持（注入控件、浏览
  选择器、实时搜索、诊断展示）；`.lua` 只读 viewer（center-tabs）不依赖
  索引，零改动。
- **已知风险**（详见 design.md）：符号搜索从 GUI 线程迁到共享
  `worker_threads(1)` 的 driver 上执行；索引 worker panic 仍不可被
  supervisor 观测（本次不对齐该项，留作已知债）。
