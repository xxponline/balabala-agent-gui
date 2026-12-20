# Design

## Context

见 `proposal.md` - Why。要点：

- 现状内部 path 依赖 13 条（`crates/*/Cargo.toml` 实测）；契约散在 10 个
  `crates/*/src/contract.rs`（workspace 1477 行、missive 779 行、dialog 413
  行、agent 355 行、asset 328 行、notice 285 行、file 153 行、cpp 135 行、
  lua 105 行），且数据里嵌 `oneshot`/`Arc<dyn Fn>`/`VmHandle`；
- 三个基建 crate（`shared-vocab` / `op-schema` / `service-config`）已被
  多个域直接引用，`PanelKind`/`PanelKey`/`Slot`/`OpenObject`/`AssetKind`
  散在宿主与 asset crate；
- 设计依据 `Docs/core-skeleton-design.md` v2（§1/§2/§9/§10 阶段 A，对齐记录
  Q1/Q2/Q4/Q6 + tokio 进 core 已确认）；
- 行为纪律（不得动）：逐域 16/50ms wake 节拍、版本门快照协议、on_crash
  只上报不拉起、开签唯一实现、overlay 宿主常驻、collapse 单写者、
  TypeId 单工件纪律（同一 workspace 构建、同一 features/版本）。

## Goals / Non-Goals

**Goals:**

- `crates/core`（无 gpui）承载全部跨域数据 + 端口 trait + 每域 `Effect`；
  `crates/core-ui` 落面板类型定义（`PanelFactory`/`PanelDecl`/
  `PanelBuildCtx`/`BuiltPanel`）。
- 契约面零 kameo：VM 端口 tell、Service/域间端口 `PortFuture`、推口/回执
  端口命名 trait、数据纯 serde owned。
- 三个基建 crate 并入 `core` 后退役；所有行为测试全绿。

**Non-Goals（留给后续 change）：**

- 不改装配方式：`Domains::bootstrap` 硬编码顺序与 `crate::vm::registry` /
  `ServiceRegistry` 原样（Skeleton `PortKey`/对账/wire 在阶段 B）。
- 不切面板注册：`TabRegistry::builtin()` 静态 9 族表、`App*Host`、宿主动词
  分流原样（阶段 C）；`core-ui` 只落类型不做注册。
- 不做 T1 dylib spike（独立 change）。
- 不合并 `Effect` 为单一枚举、不改任何 spec 的运行时行为语义。

## Decisions

### D1 包布局与依赖门禁

- `crates/core` 模块：`vocab` / `schema` / `config` / `contract`（每域一个
  文件 + `tabs.rs` / `host_ui.rs` / `answers.rs` / `settings.rs` 宿主端口）。
  `Cargo.toml` 依赖仅 `serde`（derive）、`serde_json`、`tokio`（仅
  `runtime::Handle` 类型，Q 已确认）。**禁** gpui-kit / kameo / logging。
- **crate 标识裁决（实现期发现，已落）**：包名/目录仍为 `core`
  （`crates/core`），但**依赖键与代码路径统一用 `app_core`**
  （`app_core = { package = "core", path = "../core" }`）。原因：依赖方
  把 extern 名取为 `core` 会遮蔽 sysroot `core`，proc-macro 展开会炸
  （实测 `schemars::JsonSchema` 生成的 `core::convert::…` 解析到我们的
  crate，missive-subsystem 21 个编译错误）；用 cargo 重命名依赖键
  （`package = "core"`）后两块都可用。设计文档里的 `core::…` 为概念名，
  代码写作 `app_core::…`。
- `crates/core-ui` 模块：`panel`（`PanelFactory` / `PanelDecl` /
  `PanelBuildCtx` / `BuiltPanel`）；依赖 `core` + `gpui-kit`。
- `core::vocab` 额外收拢：`PanelKind`、`PanelKey`（原 `TabKey`）、`Slot`
  （原 `tabs.rs`）、`OpenObject`（原 `src/view/center/mod.rs`）、`AssetKind`
  （原 `asset-subsystem::contract`）——全部 serde owned，以便 `Effect::OpenTab
  (PanelKey)` 等契约可引用。`TabsVM` 账本实现留在宿主。
- 备选：单 core 含 gpui（Q2 已否：`file-subsystem` 零 GUI 依赖破裂、核心
  重编译面被 gpui 拖动）；把 `core` 放仓库根（改 workspace members）——
  取 `crates/core` 以符合 `crate-naming` 既有 `crates/` 惯例与
  `members = ["crates/*"]`。

### D2 端口四形态与签名（Q1/Q6 定案）

| 形态 | 形状 | 例 |
|---|---|---|
| VM 端口（tell） | `&self -> bool`（仅受理）+ `snapshot() -> Arc<S>` + `version() -> u64` + `take_effects() -> Vec<Effect>` | `WorkspaceVm::{open, op, collapse_project, …}` |
| Service / 域间请求-响应 | `fn call(&self, req) -> PortFuture<T>` | `WorkspaceService::call(ActionInvoke) -> PortFuture<Result<TreeSnapshot, OpError>>`；`AgentServicePort::{create, is_idle, query_agents, …}` |
| 推口 / 回执 | 命名 trait：`trait XxxEvents: Send + Sync { fn on_…(…); }`，`Arc<dyn XxxEvents>` 只作方法/构造参数 | `WorkspaceEvents::{push_tree, push_git}`；`AgentEvents::{on_sessions, on_templates}`；`FileEvents`；`DialogReplySink::on_feedback`；`NoticeReplySink::on_feedback`；`SessionLifecyclePort::close_session` |
| Effect | 每域枚举（`core::contract::<域>::Effect`） | `workspace::Effect::{Notice, Completed, OpenLanded, Fatal}`；`dialog::Effect::{Open{id,spec}, Close{id}}`；`notice::Effect::{Show, Close}`；`detail::Effect::OpenTab(PanelKey)` 等 |

- `pub type PortFuture<T> = Pin<Box<dyn Future<Output = T> + Send + 'static>>;`
  放 `core::contract` 顶部；**不**引入 tokio 类型进签名；实现内部仍用
  kameo/oneshot（`async move { … }` + `Box::pin`）。
- 备选：同步返回 `Result<…>`（否：主线程必须 block_on actor，且与「数据出=
  快照」自相矛盾）；保留 `Arc<dyn Fn>` 参数（否：Q6 定案全改命名 trait，
  否则数据仍带通道、T1/T2 要返工）。

### D3 推口替换落点（现状 → 目标）

| 现状 | 目标 |
|---|---|
| `dialog::Show{ reply: ReplyPort }` | `DialogVm::show(&self, id, spec, timeout, reply: Arc<dyn DialogReplySink>) -> bool`；`DialogClient<K>` 退为 `dialog-subsystem` 内部适配器（对 core trait 的实现，内部仍 kameo tell） |
| `notice::Show{ reply: NoticePort }` | `NoticeVm::show(&self, id, spec, reply: Arc<dyn NoticeReplySink>) -> bool`；`NoticeClient` 同上内部化 |
| `agent::Watch{ deliver }` / `WatchTemplates{ deliver }` | `AgentEvents::on_sessions(SessionView)` / `on_templates(TemplatesSnapshot)`（service 构造期注入 `Arc<dyn AgentEvents>`） |
| `workspace/missive/file/asset/lua/cpp::WatchReq{ VmHandle }` + 各自 `PushPort` | 各域 `XxxEvents` 命名 trait（`VmHandle` 退役）；`blanket impl PushPort for ActorRef<Vm>` 退到子系统内部 `adapter` |
| `workspace::OpCall{ reply: oneshot }`、`missive::OpCall`、`cpp::SearchCall{ reply }`、`file::Open`（ask 回执） | 对应 Service 端口返回 `PortFuture<Result<…>>` |
| `workspace::ClosePort` | `core::contract::agent::SessionLifecyclePort::close_session(SessionId)`（实现方 = sessions 域） |
| `agent::inject::{AnswerOutbox, FeedbackSink}` | `core::contract::answers`（共享登记件类型；实例仍由宿主创建，阶段 B 才注册进 Skeleton） |

### D4 数据与文件归位裁决

- `shared-vocab` → `core::vocab`；`op-schema` → `core::schema`（零行为变化）；
  `service-config` → `core::config`（每服务一文件约定原样）。
- `src/vm/settings.rs` 的 `AppSettings` / `SettingsHandle` / `resolve_agent_bin`
  → `core::config::settings`（宿主 `SettingsWritePort`/端口注册留阶段 B；
  阶段 A 只搬类型与纯函数）。
- `SessionFactory` / `SessionIo` / `LaunchOpts` → `core::contract::agent`；
  **先收窄三方类型**：`pi_shell_rs::rpc::QuitOutcome`、`Liveness` 等由 core
  定义等价 serde enum，`RpcSessionIo`（宿主 `src/vm/mod.rs`）做映射实现
  core 的 `SessionIoPort`/`SessionFactoryPort`。
- 留宿主不动：`TabsVM`、`ThemePrefVM`、`MetricsVM`、`ServiceRegistry`、
  `DomainHandles`（阶段 C 才收敛）、`HostAnswerPort` 的实现体（阶段 A 改成
  实现 `core::contract::answers::AnswerDeliveryPort`）。

### D5 迁移顺序（每步可编译、可回滚）

1. 建 `crates/core` + `crates/core-ui` 脚手架与依赖门禁测试（`cargo tree`）；
2. 并入 `shared-vocab` / `op-schema` / `service-config`：先在新路径 re-export
   旧 crate，逐 crate 改 `use`，最后删旧包；
3. 按域迁 `contract`（建议序：dialog → notice → file → asset → lua → cpp →
   workspace → agent → missive → detail）：数据搬 `core::contract::<域>`，
   签名 trait 化，子系统内留 adapter；
4. 改所有调用点（`src/vm/mod.rs` `Domains`、各域句柄、`src/app.rs`、视图
   构造参数类型路径）；`WorkspaceDomain` 等句柄实现或转发 core trait；
5. `core-ui` 落面板类型定义（无人引用亦可，阶段 C 接）；
6. 测试归位（contract 测试迁 core，行为测试零语义改写）与全量回归。

## Risks / Trade-offs

- 契约搬迁体量大（~4300 行 contract） → 按域分步迁移，每域独立编译+测试；
  旧 crate re-export 过渡一步，避免一次性大爆炸。
- `core` 单包重编译面扩大（改任一域契约全图重编） → 接受（阶段 A 已用
  `core` 单包换依赖图可控）；瓶颈出现时按 `core::contract::<域>` 拆小 crate
  重导出（不在本 change）。缓解：契约数据与 trait 分文件，改动局部化。
- `SessionIo`/`QuitOutcome` 三方类型收窄连带宿主 `RpcSessionIo` 与测试桩 →
  先落 core enum + 适配映射，`agent-subsystem` 测试用映射后的类型跑通；
  旧 pi 类型只在宿主适配文件出现。
- 端口签名改 tell/`PortFuture` 可能改变时序假设（原本 `ask` 直答的代码
  改读快照/推口） → 逐域核对：能 tell 的只保留受理语义，需要结果的在
  actor 任务体内 `await PortFuture`；行为测试（尤其 `advance_clock` 的
  wake 测试）作为门禁。
- tokio 进 `core`（仅 `Handle`） → 端口签名不出现 tokio 类型（门禁：core
  的 `contract/**` 不含 `tokio::` 引用；`InitCtx::runtime` 在阶段 B 才用）。
- TypeId/单工件纪律：core 与子系统仍同 workspace 构建、features 统一
  （Cargo.toml 保留注释，不引入新第三方依赖）。

## Migration Plan

- 顺序：D5 六步；每步结束跑 `cargo test --workspace`。
- 回滚：纯结构改动、行为不变，每步可独立 revert；无数据/磁盘格式迁移。
- 验收门禁：`openspec validate core-contracts-extraction --strict` 通过；
  `cargo tree -p core` 无 gpui-kit/kameo/logging；`core::contract` 无
  kameo/oneshot 类型出现在签名；全量测试绿。
