# Design

## Context

见 `proposal.md` - Why。阶段 A（`core-contracts-extraction`）已完成时：

- 十个子系统契约（数据 + 端口 trait + `Effect`）住 `core::contract::<域>`；
- 但各子系统 `Cargo.toml` 仍有 13 条内部 path 依赖，`Domains::bootstrap`
  （`src/vm/mod.rs`）按硬编码顺序直起服务：dialog → notice → missive →
  agent → workspace → asset → lua → cpp → file，随后逐域 spawn VM 句柄并注入
  跨域句柄（`SessionsDomain`、`ClosePort`、`Watch`/`WatchReq` 接线）；
- 现有运行时对象：宿主 `ActorRuntime`（tokio multi-thread，1 worker，Drop
  `shutdown_background` 不等阻塞任务）、`ServiceRegistry`（仅在
  `debug_assertions` 下存在，`available`/`error` 两态）、`on_crash_hook`；
- 行为纪律：直起语义、on_crash 只上报不拉起、逐域 wake 16/50ms、版本门
  快照、overlay 常驻、开签唯一实现均不得改变；
- 依赖门禁（阶段 A 已立）：`core` 禁 gpui/kameo/logging；tokio 仅
  `runtime::Handle`。

## Goals / Non-Goals

**Goals:**

- `core::skeleton`：`PortKey<T>` + `Skeleton::{declare, validate, wire, seal}`
  + `Subsystem`/`InitCtx`/`InitError`；双向对账、拓扑序 wire、封表后只读。
- 13 条子系统间依赖清零；每个子系统只依赖 `core`（带 view 另加 `core-ui`）。
- 宿主作为装配参与者注册自身端口；`Domains::bootstrap` 退役。
- 行为保持与启动前校验门禁（缺失/重复/环点名失败，未用告警）。

**Non-Goals（留给阶段 C / 其他 change）：**

- 不切面板注册与 `TabRegistry::builtin()`、不退役 `App*Host`、不瘦身
  `app.rs`、不收敛 `DomainHandles` 两态（阶段 C）。
- 不改任何域 VM 逻辑、快照格式、wake 节拍、Effect 执行器语义。
- 不做 `HostUiPort`/`TabsPort` 的注册与面板消费（阶段 C）。
- 不做 T1 dylib spike。

## Decisions

### D1 `PortKey<T>` 的表示与 downcast

```rust
pub struct PortKey<T: ?Sized + Send + Sync + 'static> {
    id: &'static str,
    _marker: PhantomData<fn() -> *const T>,
}
impl<T: ?Sized + Send + Sync + 'static> PortKey<T> {
    pub const fn new(id: &'static str) -> Self;
    pub fn id(&self) -> &'static str;
}

/// `Arc<dyn Trait>` 不能强转 `Box<dyn Any>`；用 sized 泛型载体按**擦除后的
/// trait object 类型** `T` 取回。
struct Erased<T: ?Sized + Send + Sync + 'static>(Arc<T>);
```

- 表内存储 `Arc<dyn Any + Send + Sync>`（内容 = `Erased<T>`）；`get<T>` 按
  `TypeId::of::<Erased<T>>()` downcast 出 `Erased<T>` 再 clone 内层 `Arc<T>`。
- 注册要求 `T` 与取口时**同一 trait object 类型**（`register::<dyn
  WorkspaceVm>` 存 `Arc<dyn WorkspaceVm>`）；这与「端口 = trait 对象」的
  契约模型一致。
- 键的身份 = `(id: &'static str, TypeId)`；`id` 用于报错点名与对账，`TypeId`
  用于类型正确性。重复提供/类型不匹配在 `provide` 时即报错。
- 备选：字符串 `PortId` + 手工 `REQUIRED` 清单（Q3 已否：依赖错误后移到
  运行期、清单与真实依赖双份维护）；`PortKey` 携带 `fn() -> TypeId` 而非
  `PhantomData`（更啰嗦，无额外收益）。

### D2 两段式协议与 API

```rust
pub trait Subsystem: Send + Sync + 'static {
    fn id(&self) -> &'static str;
    fn declare(&self, ctx: &InitCtx<'_>) -> Result<(), InitError>;
}
// InitCtx（declare 段）:
//   require<T>(key: PortKey<T>)
//   provide<T>(key: PortKey<T>, port: Arc<T>)                  // 无依赖
//   provide_with<T>(key: PortKey<T>, f: impl FnOnce(&Ports)
//       -> Result<Arc<T>, InitError> + Send + 'static)         // wire 段执行
//   runtime() -> tokio::runtime::Handle                         // 共享 bin runtime
impl Skeleton {
    pub fn new(runtime: tokio::runtime::Handle) -> Self;
    pub fn declare(&self, subsystem: &'static str) -> InitCtx<'_>;
    pub fn validate(&self) -> Result<(), Vec<PortGap>>;
    pub fn wire(self) -> Result<Arc<SealedSkeleton>, Vec<PortGap>>; // 内部先 validate
}
impl SealedSkeleton {
    pub fn get<T: ?Sized + Send + Sync + 'static>(&self, key: PortKey<T>) -> Arc<T>;
}
```

- **declare 段只登记**，不 cast、不 resolve、不构造实例；`provide_with`
  闭包在 wire 段才运行，其参数 `&Ports` 只暴露该子系统 `require` 过的键
  （`Ports::get(key)` 对未声明依赖返回错误 → 阻止隐式依赖）。
- **validate**：缺提供 / 重复提供 / 依赖环 → `Vec<PortGap>`（每项含
  `subsystem`、`key_id`、`reason`）；提供无人需求 → 告警项（不阻断，
  `wire` 仍成功，宿主 `log::warn!` 点名）。validate 通过前不进 wire，
  **任何服务实例都尚未构造**。
- **wire**：按 `require`→`provide` 出边算拓扑序，逐个执行 `provide_with`
  闭包构造端口（返回 `Result<Arc<T>, InitError>`，如 service spawn 失败）。
- **seal**：返回 `Arc<SealedSkeleton>`，只读；宿主与各子系统只在装配/接线期
  用 `get` 取 `Arc<dyn Port>` 存进字段；运行期不持 Skeleton。
- 备选：允许懒解析（持 `Arc<Skeleton>` 调用时 get，Q3 已否：封表纪律破口、
  失败后移运行期）。

### D3 拓扑序与现状依赖图

当前 13 条边的真实依赖（经阶段 A 端口化后仍成立的逻辑依赖）：
- 叶子端口：`dialog.vm`、`notice.vm`、`file.service`、`workspace.service`、
  `asset.service`、`lua.service`、`cpp.service`、`missive.service`（均无需
  他人端口即可提供）；
- `agent.service` ← `dialog.vm` + `missive.service` + `SessionFactory` +
  `SettingsHandle` + `AnswerOutbox`；
- `sessions.vm` ← `agent.service`；
- `workspace.vm` ← `workspace.service` + `sessions.vm`（`SessionLifecyclePort`）；
- `missive.vm` ← `missive.service` + `sessions.vm` + `agent.service` +
  `dialog.vm` + `notice.vm` + `AnswerOutbox`；
- `asset.vm`/`lua.vm`/`cpp.vm` ← 各自 service 端口；
- `detail.vm` ← `file.service` + `missive.service` + `AnswerDeliveryPort`。

无环；拓扑序由 Skeleton 计算（不写死子系统顺序）。若日后出现环，
`validate` 点名环上键并拒绝启动；显式 `LateInit` 机制本轮不做。

### D4 宿主作为装配参与者（阶段 B 注册的宿主端口）

- `SessionFactory`（`core::contract::agent`，宿主 `spawn_pi_session` 适配）；
- `AnswerDeliveryPort`（宿主 `HostAnswerPort` 适配）；
- `SettingsHandle`（`core::config::settings`，宿主初始化 `AppSettings` 后
  注册；启动回灌仍由 `TerminalApp::new_inner` 做，行为不变）；
- `AnswerOutbox`（共享登记件，`Arc<AnswerOutbox>` 单实例注入 agent 工厂与
  missive VM、detail）；
- `CrashReporter`（`core::contract::lifecycle`：`fn service_crashed(&self,
  service: &'static str)`；生产实现 = `debug_assertions` 下
  `ServiceRegistry::mark_error` + `log::error!`，非 debug 空实现；子系统
  `provide_with` 内 `spawn_service(&rt, move || crash.service_crashed("x"))`，
  **只上报不拉起**不变）。
- `HostUiPort` / `TabsPort`：定义在 `core::contract::{host_ui,tabs}`（阶段
  A/B 可先落），注册与消费留阶段 C。
- 宿主自持对象不动：`ActorRuntime`（Skeleton 构造期传入其 `Handle`）、
  `ServiceRegistry`、`TabsVM`、`ThemePrefVM`、`MetricsVM`。

### D5 子系统改造形态

- 每个子系统 crate 增加一个装配入口（`impl Subsystem for <Domain>Subsystem`），
  `declare` 里只做：`ctx.require(...)`、`ctx.provide(_with)(...)`；服务 actor
  spawn、`on_crash` 钩子、适配器（`Arc<dyn Port>` 包装 kameo `ActorRef`）
  全在子系统内部。
- 宿主装配模块（取代 `Domains::bootstrap` 内的硬编码行序）：
  1. 建 `ActorRuntime`、`ServiceRegistry`、`SettingsHandle`、`AnswerOutbox`
     等宿主共享件；构造 `Skeleton::new(runtime.handle().clone())`；
  2. `sk.declare("host")` 注册宿主端口（D4）；
  3. 逐子系统 `subsystem.declare(&sk)`；
  4. `let sealed = sk.wire()?`（validate 失败 → `Err(String)` 启动失败，
     点名缺口）；
  5. 用 `sealed.get(...)` 取宿主需要的口（如 `SessionsVm`、`WorkspaceVm` …），
     构造 `Domains`（字段类型收敛为 `Arc<dyn XxxVm>` 或保留现有句柄壳但
     内部只持端口）；
  6. 现有 `Watch` 双直订（sessions/workspace 投影）改由 `SessionsVm` 端口
     的注册口（`Arc<dyn AgentEvents>` 在 `agent.service` 的 `provide_with`
     里注入）完成，顺序由拓扑序保证。
- 现有 `Domains::bootstrap` 的 `#[cfg(test)]` 分支与测试缝（`cfg(test)`
  字段）本 change 保持原样语义；`DomainHandles` 两态收敛留阶段 C。

### D6 迁移顺序与验证

1. `core::skeleton`（key/init/mod + 单元测试：缺失/重复/环/未用/拓扑序/
   downcast 类型错误）；
2. `core::contract::lifecycle::CrashReporter` 与宿主端口适配（SessionFactory/
   AnswerDeliveryPort/SettingsHandle/AnswerOutbox）；
3. 从叶子往根逐子系统加 `declare` 并去掉其对外 path 依赖
   （dialog → notice → file → asset → lua → cpp → workspace → agent →
   missive → detail），每步 `cargo test`；
4. 宿主装配切到 Skeleton（`Domains::bootstrap` 删除），保 `on_crash` /
   wake / overlay 行为；
5. 门禁：`cargo tree -p <子系统>` 无其它子系统；全量测试绿；`openspec
   validate skeleton-registration-assembly --strict` 通过。

## Risks / Trade-offs

- **启动顺序变化**（拓扑序 vs 现有硬编码行序）→ 逐项核对启动相关测试
  （`vm_lifecycle_tests`、`isolation_tests`、dialog/notice 联调、workspace
  打开链）；若某测试依赖旧顺序的副作用，判为测试耦合而非行为契约，修正
  测试并记录。
- **`Erased<T>` downcast 的类型一致性**：`register::<dyn Trait>` 与
  `get::<dyn Trait>` 必须同类型 → 单元测试覆盖错误类型取口 panic/报错文案；
  端口键集中定义在 `core::contract` 各域模块（单一常量清单防写错 id）。
- **`provide_with` 的 `Send + 'static` 约束**：闭包只能捕获 `Arc` 句柄与
  `'static` 数据；kameo `ActorRef` 是 `Clone` 句柄、`handle` 是 `tokio::
  Handle` 克隆，满足。
- **宿主端口与子系统的循环依赖**：宿主先建共享件再 declare；子系统闭包
  只在 wire 期取口，不会提前引用宿主状态。
- **未使用提供方告警噪声**（阶段 B 里 `HostUiPort`/`TabsPort` 尚未消费 →
  不注册即可避免；已注册但暂无人用的端口在日志点名）。
- **`ServiceRegistry` 仅 debug 存在** → `CrashReporter` 在 release 编译为
  空实现 + `log::error!`，保持现有「只上报不拉起」行为面一致。

## Migration Plan

- 六步（D6）逐步合入；每步可独立 revert。
- 回滚：纯装配结构改动、无持久化格式变化；回滚只需恢复 `Cargo.toml` 与
  `Domains::bootstrap`。
- 验收门禁：依赖门禁脚本/命令、`validate` 对账测试、`cargo test --workspace`、
  `openspec validate --strict`。
