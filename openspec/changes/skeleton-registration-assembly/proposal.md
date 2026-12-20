# Proposal

## Why

阶段 A（`core-contracts-extraction`）把契约抽进了 `core`，但子系统之间仍是
13 条 Cargo path 依赖边，且 `src/vm/mod.rs` 的 `Domains::bootstrap` 用硬编码
顺序与具体类型手工跨 crate 接线（`dialog` 先于 `agent`、`missive` 先于
`agent`、`file` 最后起等）。依赖方向靠人背、启动顺序靠行序、换实现/换装配
无从下手。

阶段 B（本 change）引入 Skeleton 注册式装配：每个子系统只依赖 `core`，
用类型键 `PortKey<T>` 声明需求（`require`）与提供（`provide`/`provide_with`），
装配期做双向对账 + 拓扑序 wire + 封表；内部 crate 依赖边清零。**行为保持**：
服务直起语义（成功 `available` / 失败 `error` / 崩溃只上报不拉起 / 无自动
重启）、逐域 16/50ms wake 节拍、版本门快照、overlay、开签唯一实现全部不变。

设计依据：`Docs/core-skeleton-design.md` v2（§1/§3/§9/§10 阶段 B）。

## What Changes

- `core` 新增 `skeleton` 模块：
  - `PortKey<T>`（phantom typed，`Erased<T>` 承载 `Arc<dyn Trait>` 的
    downcast）、`PortDescriptor`、`PortGap`；
  - `Skeleton::{declare, validate, wire, seal, get}`；
  - `Subsystem` trait（`fn id()` + `fn declare(&self, ctx: &InitCtx)`）、
    `InitCtx`（`require` / `provide` / `provide_with` / `runtime()`）、
    `InitError`；
  - 两段式协议：**declare** 只登记不解析 → **validate** 双向对账（缺提供 /
    重复提供 / 依赖环 → 启动失败点名；提供无人需求 → 告警点名）→ **wire**
    按拓扑序执行 `provide_with` 闭包（闭包参数只能取自己 `require` 过的键）
    → **seal** 封表（运行期只读，无 `sk.get()` 懒解析）。
- 十个子系统实现 `Subsystem::declare` 并自报 `require`/`provide(_with)`；
  `on_crash` 钩子与 `ServiceRegistry`（`available`/`error` 状态面）行为不变，
  仍由子系统在 `provide_with` 内注册。
- 宿主作为装配参与者注册自身提供的端口：`SessionFactory`、
  `AnswerDeliveryPort`、`SettingsHandle`、`AnswerOutbox` 共享件、
  `CrashReporter`（`ServiceRegistry` 的上报面）；`HostUiPort` / `TabsPort`
  的注册与消费随面板接入在阶段 C 落地。
- 13 条子系统间 Cargo path 依赖清零：每个子系统只依赖 `core`（带 view 的
  加 `core-ui`）。`Domains::bootstrap` 的硬编码直起与跨 crate 接线被
  「`Skeleton::{declare, validate, wire, seal}` + 各子系统 `declare`」取代；
  `dialog→agent`、`missive→agent` 等顺序由拓扑序保证。
- 装配期校验成为启动门禁：端口缺口、重复提供、依赖环在启动前点名失败，
  且在任何服务实例构造之前完成。
- 装配/接线期的读口解析一律在 wire 阶段完成并注入为 `Arc<dyn Port>` 字段；
  运行期代码不持有 Skeleton、不做懒解析。
- 测试：子系统间联调改经注入的端口 trait（fake 或真实实现）；新增装配对账
  与拓扑序的单元测试。

## Capabilities

### New Capabilities

（无。）

### Modified Capabilities

- `service-lifecycle`: 「Runtime service registry」中启动入口从「显式
  bootstrap 调用」改写为「装配期 `declare`/`wire` 显式直起」（状态机、崩溃
  只上报不拉起、无隐式拉起语义不变）；新增「Assembly-time port validation」
  要求：端口对账（缺失/重复/环）在构造任何服务实例之前点名失败，未使用
  提供方告警，提供方按拓扑序构造。

## Impact

- 新增：`crates/core/src/skeleton/{mod.rs,key.rs,init.rs}`。
- 修改：十个子系统的 `lib.rs`（实现 `Subsystem::declare`）、各子系统
  `Cargo.toml`（去掉全部子系统间 path 依赖，只依赖 `core` / `core-ui`）、
  `src/vm/mod.rs`（`Domains::bootstrap` 退役 → 宿主装配模块基于 Skeleton
  wire；`Domains` 改为从封表取口）。
- 行为门禁：服务状态机（`src/vm/registry.rs`）、`on_crash` 钩子、
  `WorkspaceDomain` 等 VM 句柄、逐域 wake 常量与版本门协议保持不变。
- 验收门禁：`cargo tree -p <每个子系统>` 不含其它子系统；`validate` 对账
  测试覆盖缺失/重复/环/未用/拓扑序；`cargo test --workspace` 全绿。
