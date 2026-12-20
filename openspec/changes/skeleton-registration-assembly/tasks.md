# Tasks

## 1. `core::skeleton` 基件与对账测试

- [x] 1.1 实现 `core/src/skeleton/key.rs`：`PortKey<T>`（const `new(id)`、`id()`、`PhantomData` 标记）、`Erased<T>` 载体、`PortDescriptor`、`PortGap`；单元测试覆盖：按同一 `dyn Trait` 类型注册与取回、类型不匹配取回报错/panic 文案、`id` 同名不同类型互不串；验证 `cargo test -p core skeleton`。
- [x] 1.2 实现 `core/src/skeleton/init.rs` + `mod.rs`：`Subsystem` trait、`InitCtx`（`require` / `provide` / `provide_with` / `runtime`）、`InitError`、`Skeleton::{new, declare, validate, wire}`、`SealedSkeleton::get`；单元测试覆盖：缺失提供点名（含子系统与 key）、重复提供点名、依赖环点名、未用提供告警但不阻断、拓扑序构造（A 依赖 B 时 B 先构造）、`provide_with` 失败（`InitError`）传播、`Ports::get` 拒绝未 `require` 的键；验证 `cargo test -p core skeleton`。
- [x] 1.3 在 `core::contract::lifecycle` 落 `CrashReporter`（`fn service_crashed(&self, service: &'static str)`）端口；验证 `cargo test -p core` 且契约面无三方类型（沿用阶段 A 门禁）。

## 2. 宿主端口适配

- [x] 2.1 宿主提供 `SessionFactory` / `AnswerDeliveryPort` / `SettingsHandle` / `AnswerOutbox` / `CrashReporter` 的 core 端口实现（薄适配器，内部仍用现有 `spawn_pi_session`、`HostAnswerPort`、`settings`、`AnswerOutbox`、`ServiceRegistry::mark_error`）；release 下 `CrashReporter` 为空实现 + `log::error!`；验证现有宿主测试（settings/answer/ask_tool/session 生命周期）通过。
- [x] 2.2 宿主装配模块（取代 `Domains::bootstrap` 的硬编码直起）：`Skeleton::new(runtime.handle().clone())` → `declare("host")` 注册 D4 端口 → 逐子系统 `declare` → `wire()?`（失败返回点名的 `Err`）→ 从封表取口构造 `Domains`；验证 `cargo test --workspace`（含 `vm_lifecycle_tests`/`isolation_tests`）绿。

## 3. 子系统 `declare` 与内部依赖边清零

- [x] 3.1 叶子域 `dialog`、`notice`：各实现 `Subsystem::declare`（`provide_with` 内 spawn kameo actor + 适配 core 端口），`Cargo.toml` 确认无内部 path 依赖；验证 `cargo test -p dialog-subsystem -p notice-subsystem` 与 `cargo tree -p dialog-subsystem` 无其它子系统。
- [x] 3.2 叶子服务/域 `file`、`asset`、`lua`、`cpp`、`workspace`：实现 `declare`（service 端口 + VM 端口；workspace 的 `SessionLifecyclePort` 由 sessions 域提供并 `require`），去掉各 crate 对 `core` 之外的 path 依赖；验证 `cargo test -p file-subsystem -p asset-subsystem -p lua-language-subsystem -p cpp-language-subsystem -p workspace-subsystem` 与各自 `cargo tree` 门禁。
- [x] 3.3 根域 `agent`（`SessionsVm` + `AgentServicePort`：`require` dialog.vm、missive.service、SessionFactory、SettingsHandle、AnswerOutbox；`provide_with` 内 spawn 服务与 sessions VM + 注册 `AgentEvents`）、`missive`（`MissiveVm` + `MissiveServicePort`：`require` agent/sessions/dialog/notice/AnswerOutbox）、`detail`（`DetailVm`：`require` file.service、missive.service、AnswerDeliveryPort）；删除 `agent→dialog`、`missive→agent/dialog/notice`、`detail→file/missive` 全部 path 依赖；验证三 crate 测试与 `cargo tree` 门禁（零内部依赖）。
- [x] 3.4 现有 `Watch`/`WatchReq` 双直订接线改经命名 trait 端口（`AgentEvents::on_sessions/on_templates`、`XxxEvents`）在 `provide_with` 内完成；验证 sessions/workspace 投影与各域推送相关测试通过（无注册时序回归）。

## 4. 启动门禁与行为保真

- [x] 4.1 `Domains::bootstrap` 删除，宿主启动入口走新的 Skeleton 装配；`on_crash` 只上报不拉起、`ServiceRegistry` 两态、`ActorRuntime` Drop 语义保持不变；验证启动/崩溃相关测试（`src/vm/registry.rs`、`vm_lifecycle_tests`、`isolation_tests`、`src/app.rs` 启动测试）全绿。
- [x] 4.2 对照行为清单逐项跑测试：逐域 16/50ms wake 节拍与 `advance_clock` 测试、版本门快照、dialog/notice overlay、开签唯一实现（`tab_tests`/`dock_smoke_tests`/`asset_overview_tests`/`missives_tests`）；若因拓扑序变化出现测试耦合，修正测试并记录在 design 风险表。

## 5. 集成与回归验收

- [x] 5.1 依赖门禁：对每个子系统执行 `cargo tree -p <crate> --edges normal` 并断言不含其它子系统/`shared-vocab`/`op-schema`/`service-config`（仅 `core`/`core-ui`/第三方）；把命令写入 CI 清单或脚本。
- [x] 5.2 全量回归：`cargo test --workspace` 绿；`core` 依赖门禁（无 gpui/kameo/logging）仍绿；`openspec validate skeleton-registration-assembly --strict` 通过。

## Workflow follow-up

- 归档本 change 后继续阶段 C 的 `panel-factory-view-registration`。
