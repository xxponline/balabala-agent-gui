# 设计：Core + Skeleton 结构重排（子系统只依赖 Core，注册式装配，DLL 就绪）

> 状态：**方案定案 v2（2026-12-19 探索收敛 + 代码逐条核对 + Q1–Q8 及 tokio 进 core 对齐），待拆 change 实施**
> 关联：`Docs/module-split-design.md`（Dock/Shell 机制，view 侧现状）、
> `openspec/specs/{view-model,service-lifecycle}`（R2 注入纪律 / 服务生命周期——
> 本文不改其行为语义，改的是达成它们的结构）、`crates/op-schema`、`crates/shared-vocab`
> 性质：结构重构（依赖图重排 + 装配方式换代）。**行为保持**；附带退役一批
> 中间层（`App*Host` 皮、手工擦除缝、特设开签队列）。

**变更记录**

- 2026-12-19 v1 初版。源于结构优化讨论：Core crate（契约 trait 化 + 公共件
  归位）+ Skeleton 注册式装配 + view 注册机制（PanelFactory **半擦除**——
  宿主与插件保证 gpui 同源）+ 「命令进、效果出」通信纪律 + DLL 化台阶
  T0/T1/T2。宿主动词 22 个已逐条盘点（§6）。
- 2026-12-19 v2 代码核对修订（对齐记录 Q1–Q8 + tokio 进 core）：
  1. **依赖图勘误**：内部边实为 **13 条**（v1 图只有 5 条且 `service-config`
     归属写错，见 §0.1）；
  2. **端口三形态定案**（Q1）：VM 端口纯 tell；Service/域间请求-响应端口用
     `PortFuture`（std Future，不引 tokio 类型进签名）；推口/回执口用命名
     trait（Q6），**禁止闭包/通道嵌在数据里**；
  3. **注册与解析定案**（Q3）：`PortKey<T>` 类型键 + `REQUIRES/PROVIDES`
     双向对账 + 两段式装配（declare → validate → wire 拓扑序 → seal），
     运行期禁止 `sk.get()`；
  4. **包边界定案**（Q2）：`core`（无 gpui）+ `core-ui`（含 gpui-kit）；
     纯服务 crate（`file-subsystem` 等）只依赖 `core`；
  5. **Effect 分层定案**（Q4）：每域 `Effect` 枚举放 `core::contract::<域>`，
     不合并 god enum；
  6. **面板注册定案**（Q5/Q5b）：**9 族全走 `PanelFactory` 注册**；Console /
     AssetTree / Missives 三族保留「shell 启动期调 factory 预建 + seed」的
     建面时机（B2），行为与测试面保真；
  7. **collapse 判决改回**（Q8）：`toggle_project_collapse` /
     `toggle_solution_collapse` 是 `WorkspaceVM` 单写者状态里的命令（住
     `collapsed_projects`/`collapsed_solutions` 快照），**不是**面板本地视觉
     态；改判入 §6 ① 域端口命令；
  8. **宿主动词表重排**（§6）：补 `HostUiPort`（view→host 窗口动作）与
     `TabsPort`（账本命令）；`focus_active_center_panel` / `close_right_dock`
     归 `HostUiPort`（v1 误判为 VM Effect）；
  9. **DLL 一节重写**（§7）：v1 的「同 Cargo.lock/同 rustc/同 profile」不够
     （cargo 默认把依赖静态编进每个 dylib → TypeId/全局单例分裂）；**Q7
     定案**：T1 目标 = 方案 1（Rust ABI 共享动态库），先做探针 spike（§7.4
     任务清单）；证伪则**放弃独立编译**，降级为「与主工程一起编译」；
  10. 补齐漏项：`OpenObject`/`AssetKind`/`Slot`/`PanelKind`/`PanelKey` 归 core；
      `Subsystem`/`InitCtx`/`InitError` 落位；`runtime_handle` 与 §1 的 tokio
      裁决；`SettingsHandle`、`AnswerOutbox`、`SessionFactory`、`QueueOpener`
      等宿主/共享件的归属；
  11. **tokio 进 `core` 已确认**（§1.2）：`core` 依赖 tokio，仅用
      `tokio::runtime::Handle` 类型供 `InitCtx::runtime()` 分发共享 runtime；
      kameo / gpui-kit / logging 仍不进 `core`。

---

## 0. 目标与终态

**目标一句话**：每个 subsystem 只依赖 `core`（带 view 的加 `core-ui`）；
子系统声明 `PROVIDES` 并注册 service / vm / panel 工厂进 `skeleton`；相互依赖
一律经装配期解析出来的端口；为 dll / 进程化留出同构接入面。

### 0.1 依赖图（代码核对后的真实值）

**现状：内部 path 依赖 13 条**（`crates/*/Cargo.toml` 实测，v1 图漏 5 条、
错 3 条）：

| crate | 依赖（path） |
|---|---|
| `agent-subsystem` | `shared-vocab`、`service-config`、**`dialog-subsystem`** |
| `missive-subsystem` | `shared-vocab`、`op-schema`、**`dialog-subsystem`**、**`notice-subsystem`**、**`agent-subsystem`** |
| `detail-content-subsystem` | `file-subsystem`、`missive-subsystem` |
| `asset-subsystem` | `shared-vocab` |
| `workspace-subsystem` | `shared-vocab` |
| `cpp-language-subsystem` | `service-config` |
| `lua-language-subsystem` | （无） |
| `dialog-subsystem` / `notice-subsystem` / `file-subsystem` | （无） |

宿主（`balabala-agent-gui`）依赖全部 10 个子系统 + `shared-vocab` +
`service-config` + `logging`。

```
现状 (内部边 13 条)                          终态 (内部边 0 条)

  missive ──► agent, dialog, notice, op-schema, shared-vocab
  agent   ──► dialog, service-config, shared-vocab      各子系统 ──► core
  detail  ──► file, missive                             （带 view 的 ──► core + core-ui）
  asset   ──► shared-vocab                               宿主 ──► 各子系统 + core + core-ui
  workspace ──► shared-vocab                           core ──► serde, serde_json, tokio(Handle)
  cpp     ──► service-config                           core-ui ──► core, gpui-kit
  lua     ──► (无)
```

- **行为保持**：逐域 wake 节奏（16ms：asset/workspace/missive/lua/cpp；50ms：
  detail/dialog/notice，`src/app.rs:227-253`）、版本门快照、on_crash 只上报
  不拉起、开签唯一实现（账本记一笔 → align 差集 → build）、dialog/notice
  overlay 宿主常驻、collapse 状态单写者、quit/close 编排留宿主、九族槽位
  与 pinned 三重含义——全部不变（spec 语义不动）。
- **结构换代**：契约集中到 `core::contract`；装配从「`Domains::bootstrap`
  硬编码 13 处跨 crate 引用 + crate 依赖」换成「Skeleton 注册 + 双向对账 +
  拓扑序 wire + 封表」；view 装配从 `TabRegistry::builtin()` 静态 9 行表换成
  9 族 `PanelFactory` 注册（boot 3 族启动期预建）。

---

## 1. Core 布局（两个包）

```
core/                      ← 无 gpui（纯服务 crate 只依赖这个）
  src/
    vocab/       ← shared-vocab 并入（SessionId / ActionDesc / payload…）
                   + PanelKind / PanelKey / Slot / OpenObject / AssetKind（数据）
    schema/      ← op-schema 并入（OpSpec / validate；本就不认识具体操作）
    config/      ← service-config 并入（每服务一文件约定）
                   + settings（AppSettings / resolve_agent_bin / SettingsHandle）
    contract/    ← 每域一文件：数据 struct + VM 端口 + Service 端口 + 推口 trait + Effect
      agent.rs  workspace.rs  asset.rs  lua.rs  cpp.rs  missive.rs
      file.rs   detail.rs     dialog.rs notice.rs
      tabs.rs   host_ui.rs    answers.rs    ← 宿主提供/共享端口
    skeleton/
      mod.rs     ← Skeleton: declare / validate / wire / seal / resolve
      key.rs     ← PortKey<T> / PortDescriptor / Erased<T>
      init.rs    ← Subsystem / InitCtx / InitError
  Cargo.toml     ← serde / serde_json / tokio / kameo / log（facade 折叠 + re-export，见 §1.2）

core-ui/                   ← gpui 面（只有带 view 的 crate 与宿主依赖）
  src/
    panel.rs     ← PanelFactory / PanelDecl / PanelBuildCtx / BuiltPanel
  Cargo.toml     ← core + gpui-kit（facade 折叠 + re-export，见 §1.2）
```

### 1.1 归属表（代码里的现有类型 → 去向）

| 现有位置 | 类型 | 去向 |
|---|---|---|
| `crates/shared-vocab` | `SessionId` / `ActionDesc` / `ExecutedBy` / `payload` … | `core::vocab` |
| `crates/op-schema` | `OpSpec` / 校验器 | `core::schema` |
| `crates/service-config` | 每服务一文件配置约定 | `core::config` |
| `src/vm/settings.rs` | `AppSettings` / `SettingsHandle` / `resolve_agent_bin` | `core::config::settings` |
| `asset-subsystem::contract` | `AssetKind` | `core::vocab`（`OpenObject` 与 `AssetHost` 都引用它） |
| `src/view/center/mod.rs` | `OpenObject` | `core::vocab`（纯数据：path + kind） |
| `src/vm/tabs.rs` | `Slot` / `TabKind` / `TabKey` | `core::vocab`（改名为 `PanelKind` / `PanelKey`；`serde`） |
| `src/view/center/surface.rs` | `BuiltPanel` | `core-ui::panel` |
| `src/view/center/registry.rs` | `KindMeta` / `Builder` / `Claims` | 退役 → `core-ui::panel::PanelFactory` + 子系统/宿主注册 |
| `src/vm/answer.rs` | `HostAnswerPort`（impl `detail::AnswerPort`） | 宿主实现 `core::contract::answers::AnswerDeliveryPort`（注册进 Skeleton） |
| `agent-subsystem::inject` | `AnswerOutbox` / `FeedbackSink` | `core::contract::answers`（共享登记件，见 §3.5） |
| `agent-subsystem::session` | `SessionFactory` / `SessionIo` / `LaunchOpts` | 迁 `core::contract::agent`，但先收窄三方类型（见 §2.6） |
| `src/vm/theme_pref.rs` / `src/vm/metrics.rs` | `ThemePrefVM` / `MetricsVM` | **留宿主**（gpui Entity，不是子系统） |
| `src/vm/tabs.rs` | `TabsVM`（账本实现） | **留宿主**（gpui Entity）；端口 trait `core::contract::tabs::TabsPort` |
| `crates/logging` | 日志漏斗 | **不进 core**（`main` 第一行 init；flexi_logger 不该拖进全图重编译面） |

### 1.2 依赖裁决（含 T1 facade 折叠，2026-12-20 spike 定案）

- **`core` / `core-ui` 是第三方依赖的唯一入口（facade dylib）**：T1 spike
  通过后（§7.4/§7.5，报告 `Docs/t1-dylib-spike-report.md`），进程内只允许
  一份 `core`（无 gpui）与一份 `core-ui`（含 gpui-kit）动态库：
  - `core` 静态折叠 `tokio` / `kameo` / `log` / `serde` / `serde_json` / `schemars`
    并 `pub use` re-export（代码用 `app_core::{tokio, kameo, log, serde,
    serde_json, schemars}`；schemars 为 4.2 追加：missive 契约数据带
    `JsonSchema` 派生）；
  - `core-ui` 静态折叠 `gpui-kit`（及其 gpui 栈）并 `pub use` re-export，
    同时 `pub use app_core`（代码用 `core_ui::gpui_kit::…`）；
  - **宿主与各子系统 crate 只依赖 `core`（带 view 的加 `core-ui`）**，不得
    直接依赖上述第三方 crate —— 直接依赖会把它们静态编入插件 dylib 的第二份
    副本 → TypeId / 全局单例 / `log` logger 分裂（spike §S1–S4 实测）。
  - `app_core` 是 `core` 的依赖键别名（`package = "core"`）：extern 名取
    `core` 会遮蔽 sysroot `core` 破坏 proc-macro 展开（change A D1）。
- **契约签名仍不出现三方类型**：`core::contract` 端口签名不出现
  `pi_shell_rs` / `gpui_kit` / `kameo` 类型（`core-ui` 的 gpui 签名除外）；
  端口 trait 里不出现 kameo 类型（kameo 只在子系统内部适配器使用，经
  `app_core::kameo` 引用）。`core` 依赖 kameo 是 **facade 折叠**需要，不是
  契约面暴露。宿主适配器在宿主侧做三方类型 ↔ core 词汇的映射。
- **`logging` crate（flexi_logger 漏斗）不进 core**：仍在 `main` 第一行
  init；只有 `log` facade 折叠进 `core` 并 re-export。
- **gpui-kit 只在 `core-ui`**：保住 `file-subsystem` 的「零 GUI 依赖」
  （其 Cargo.toml 注释明写）；核心契约不因 UI 变体重编。
- **契约同包的重编译代价**：10 个域契约住一个 `core` 后，改任一契约 = 所有
  子系统重编（现状改 `dialog` 契约只重编 `agent`/`missive`/`detail` 等依赖
  方）。这是「子系统只依赖 core」的固有代价；若日后成为瓶颈，可把
  `core::contract::<域>` 拆独立小 crate、由 `core` 重导出，子系统侧代码
  不动（不在本轮做）。

---

## 2. 契约模型：四种端口形态（Q1/Q4/Q6 定案）

### 2.1 四形态一览

| 形态 | 语义 | 签名形态 | 对应现状（实测） |
|---|---|---|---|
| **VM 端口**（tell） | View / 其它域 → VM 的命令 | `fn cmd(&self, data) -> bool`（sync，返回仅表受理/拒绝入队；无返回数据） | `LuaDomain::search(&self, query) -> bool`（`vm/mod.rs:352`）、`WorkspaceDomain::open(&self, path) -> bool`（`vm/mod.rs:1177`） |
| **数据出**（快照） | VM → View / 其它域的状态读 | `fn snapshot(&self) -> Arc<Snapshot>` + `fn version(&self) -> u64`（无锁 arc-swap） | 各 `Domain::snapshot()` / `version()`（现有形态原样） |
| **Service 端口**（请求-响应） | VM → Service / 域间需要结果的调用 | `fn call(&self, req) -> PortFuture<T>`（`Pin<Box<dyn Future<Output = T> + Send + 'static>>`，std Future，**只在 actor 任务体内 await**） | `svc.ask(SetRootsReq{..})`（`lua/vm/mod.rs:188`）、`missive.ask(GetState)`（`missive/forward.rs:78`）、`agent.ask(IsIdle)`（`forward.rs:149`） |
| **推口 / 回执口**（命名 trait） | Service → VM、VM → 发起方、VM → VM 的推送与回执 | `trait XxxEvents: Send + Sync { fn on_...(…); }`，调用方持 `Arc<dyn XxxEvents>` 作**方法参数/构造参数** | `PushPort` / `ClosePort`（`workspace/contract.rs:764,779`）、`ReplyPort`（`dialog/contract.rs:209`）、`NoticePort`（`notice/contract.rs:150`）、`Watch{deliver}`（`agent/contract.rs:83`）、`WatchReq{VmHandle}`（file/asset/lua/cpp/missive/workspace） |
| **效果**（Effect） | VM → 宿主执行的动作 | `fn take_effects(&self) -> Vec<Effect>`；`Effect` 枚举**每域一个**，住 `core::contract::<域>` | 5 个域 `VmEffect` + dialog/notice 的 `Effect`（见 §2.4） |

### 2.2 规则

1. **VM 端口纯 tell（Q1）**：方法同步返回 `bool`（或 `()`），只表达「受理 /
   信箱满或停 / 参数被拒」；**不返回业务数据**。数据出 = 版本门快照，结果出
   = 快照翻转 + 效果队列。禁止把 `ask` 包成同步返回（现在各 `Domain` 本来
   就是 tell，端口化等于照抄签名）。
2. **请求-响应只在后台上下文**：`PortFuture` 只在 actor 任务体内 await（VM
   spawn 出的任务、service handler 内）；**gpui 主线程禁止 block_on/await 端口**
   （现状唯一 `block_on` 是测试 seam，`workspace/vm/mod.rs:1224` 注释「生产
   命令一律 `send` 异步」）。端口签名只用 std Future（`PortFuture`），不出现
   tokio 类型（`core` 依赖 tokio 仅用于 `InitCtx::runtime()` 的 `Handle`，
   见 §1.2）。
3. **推口 = 命名 trait，数据纯 serde（Q6）**：`Arc<dyn Fn(..)>` / `oneshot` /
   `VmHandle` 一律不嵌在消息数据里：
   - `dialog::Show{ reply: ReplyPort }` → `DialogVm::show(&self, id, spec,
     timeout, reply: Arc<dyn DialogReplySink>) -> bool`，`DialogReplySink`
     为 core trait（`fn on_feedback(&self, fb: Feedback)`）；
   - `notice::Show{ reply: NoticePort }` → 同理 `NoticeReplySink`；
   - `agent::Watch{ deliver: SessionsPush }` / `WatchTemplates{ deliver }` →
     `AgentEvents` trait（`on_sessions(SessionView)` / `on_templates(TemplatesSnapshot)`）；
   - `file/asset/lua/cpp/missive/workspace::WatchReq{ VmHandle }` →
     `<域>Events` trait（`push_tree` / `push_git` / `push_index` / …）；
   - `workspace::OpCall{ reply: oneshot }` → `WorkspaceService::call(invoke)
     -> PortFuture<Result<TreeSnapshot, OpError>>`（回执 = 返回值，通道不内嵌）；
   - `ClosePort` → `core::contract::agent` 里的命名端口（`close_session`），
     实现方 = sessions 域（workspace VM 只认 trait）。
4. **数据 = serde owned struct**：跨边界数据（含快照、Effect、端口参数）
   `Serialize + Deserialize + Clone + owned`；禁止借用、禁止通道、禁止泛型
   参数。闭包/trait 对象只作方法参数或构造参数，不进数据结构。
5. **Effect 每域一个枚举（Q4）**：`core::contract::<域>::Effect`，不合并成
   一个 god enum（理由：业务意图效果与 overlay 生命周期语义不同，合并会把
   notice/dialog 的呈现词汇拖进每个域）。宿主泵逐域 match（加变体 → 宿主
   编译失败 = 期望的穷举保护）。
6. **kameo 从契约面消失**：`blanket impl PushPort for ActorRef<Vm>` 之类的
   适配器退到各子系统内部（`mod adapter` 或 service 模块）；`core` 只有
   trait。
7. **宿主实现的端口也住 core**：`SessionFactory`、`AnswerDeliveryPort`、
   `SettingsWritePort` 等由宿主实现、子系统消费的端口，trait 定义在
   `core::contract`，宿主向 Skeleton 注册实现（§3.5）。

### 2.3 端口清单（按域，示例级；实施期在每域 contract 里固定全签名）

| 域 / 提供方 | VM 端口（tell + 读口） | Service / 请求-响应端口 | 推口 / 回执 trait | Effect |
|---|---|---|---|---|
| workspace | `WorkspaceVm`：`snapshot/version/take_effects` + `open/op/collapse_project/collapse_solution/form_*` | `WorkspaceService::call(invoke) -> PortFuture<Result<TreeSnapshot, OpError>>` | `WorkspaceEvents`（`push_tree` / `push_git`） | `Effect`（Notice/Completed/OpenLanded/Fatal） |
| asset | `AssetVm`：`snapshot/version/take_effects` + `register/refresh/action` | `AssetService::register/refresh` | `AssetEvents`（`push_tree`） | `Effect`（Notice/Retrying） |
| agent | `SessionsVm`：`snapshot/version/take_effects` + `select/create/begin_create/bind_workspace/save_template/delete_template/close/close_silent/quit/ask_idle/attach/finish_mount/…` | `AgentServicePort`：`create/select/close/quit/attach/query_agents/is_idle/bind_workspace/save_template/delete_template/query_templates` | `AgentEvents`（`on_sessions` / `on_templates`）；`SessionLifecyclePort`（`close_session`，接 `ClosePort`） | `Effect`（Notice） |
| lua | `LuaVm`：`snapshot/version/hits/take_effects` + `set_roots/search` | `LuaServicePort` | `LuaEvents`（`push_index`） | `Effect` |
| cpp | `CppVm`：`snapshot/version/hits/take_effects` + `set_roots/search/set_clangd_path/watch` | `CppServicePort` | `CppEvents`（`push_index`） | `Effect` |
| missive | `MissiveVm`：`snapshot/version/view/debug_result/take_effects` + `bind_workspace/debug_op/begin_forward/complete` | `MissiveServicePort`（含 `get_chain` 读面） | `MissiveEvents` | `Effect` |
| detail | `DetailVm`：`snapshot/version` + `open/open_missive/close_missive/answer/reload/close` | — | 消费 `FileEvents` / `AnswerDeliveryPort` / `MissiveQueryPort` | `Effect`（`OpenTab(PanelKey)` 等；取代 `QueueOpener`） |
| file | — | `FileServicePort`：`open/cancel` | `FileEvents`（`on_progress/on_done/on_changed`）；`watch/unwatch` 走 tell 形方法 | — |
| dialog | `DialogVm`：`show/cancel/answer/take_effects` | — | `DialogReplySink`（`on_feedback(Feedback)`） | `Effect`（`Open{id,spec}` / `Close{id}`） |
| notice | `NoticeVm`：`show/click/take_effects` | — | `NoticeReplySink`（`on_feedback(NoticeFeedback)`） | `Effect`（`Show{id,spec}` / `Close{id}`） |
| 宿主提供 | `TabsPort`（`open_tab/open_object/close_tab`） | — | `HostUiPort`（`is_slot_open/focus_active_center/close_dock`） | — |
| 宿主实现 | — | `SessionFactory`（spawn 会话） | `AnswerDeliveryPort`（`deliver` / 记录） | — |

> 表的粒度是「端口面清单」；逐方法签名在阶段 A 的每个 contract 文件里落定。
> `DialogClient<K>` / `NoticeClient`（`kameo ActorRef` + 闭包封装）退化为
> 子系统内部适配器：对 core trait 的实现，内部仍是 kameo tell。

### 2.4 Effect 分层（Q4）

- 每个域自带 `Effect` 枚举，住 `core::contract::<域>`：
  - 业务意图类（现状 `VmEffect`）：`Notice(Option<RouteKey>, String)`、
    `Completed(..)`、`Retrying(..)`、`OpenLanded(PathBuf)`、`Fatal(String)`、
    `OpenTab(PanelKey)`（detail 开签，取代 `QueueOpener`）；
  - overlay 生命周期类（现状 dialog/notice `Effect`）：`Open{id,spec}` /
    `Close{id}`、`Show{id,spec}` / `Close{id}`。
- 宿主泵**分域**取件执行（`DialogVm::take_effects` 归 overlay 泵；域 VM 的
  `take_effects` 归业务泵）。不要求合并成一个枚举、不要求一个泵函数。
- 逐域 wake 节奏不变（16ms / 50ms 常量保持今天的值与归属），测试
  `advance_clock` 行为保真；「单一调度器 vs 逐域任务」是实现选择（Open
  Question，见 §10）。

### 2.5 现状 → 目标 替换映射（关键样例）

| 现状 | 目标 |
|---|---|
| `workspace::GetTree`（ask） | `WorkspaceVm::snapshot() -> Arc<TreeSnapshot>`（现有读口就是快照） |
| `workspace::OpCall{ reply: oneshot }`（ask） | `WorkspaceService::call(invoke) -> PortFuture<Result<TreeSnapshot, OpError>>` |
| `workspace::TreeChanged` + `PushPort` + `VmHandle` | `WorkspaceEvents::push_tree(TreeChanged)`（`VmHandle` 退役） |
| `workspace::ClosePort`（手工擦除缝） | `core::contract::agent::SessionLifecyclePort`（命名 trait，留 core） |
| `dialog::Show{ reply: ReplyPort }` | `DialogVm::show(id, spec, timeout, reply: Arc<dyn DialogReplySink>) -> bool` |
| `agent::Watch{ deliver: Arc<dyn Fn(SessionView)> }` | `AgentEvents::on_sessions(SessionView)`（`AgentService` 注册期拿到 `Arc<dyn AgentEvents>`） |
| `file::Open`（ask 带回执） | `FileServicePort::open(h) -> PortFuture<OpenReply>`；`FileEvents` 收进度/完成/变更 |

### 2.6 迁移风险点：`SessionFactory` / `SessionIo` 的三方类型

`SessionIo` 的签名里出现 `pi_shell_rs::rpc::QuitOutcome`（`session.rs:5`），
`SessionFactory` 依赖它。要让宿主经 Skeleton 注册该端口，先把
`QuitOutcome` / `Liveness` 等收窄成 core 词汇（core 定义等价枚举，宿主适配器
映射 pi 类型）——列阶段 A 工作项；不这样做就只能让 `agent-subsystem` 继续
在内部接宿主闭包，端口纪律留一个口子。

---

## 3. Skeleton：类型化注册 + 双向对账 + 两段式装配（Q3 定案）

### 3.1 API 形状

```rust
// core/src/skeleton/key.rs
pub struct PortKey<T: ?Sized + Send + Sync + 'static> {
    id: &'static str,
    _marker: PhantomData<fn() -> *const T>,
}
impl<T: ?Sized + Send + Sync + 'static> PortKey<T> {
    pub const fn new(id: &'static str) -> Self { … }
    pub fn id(&self) -> &'static str { self.id }
    fn erased_type() -> TypeId { TypeId::of::<Erased<T>>() }
}
/// 存 `Arc<dyn Trait>` 的载体：`Arc<dyn Trait>` 本身不能强转 `Box<dyn Any>`，
/// 用这个 sized 泛型包装按**擦除后的 trait object 类型**取回。
struct Erased<T: ?Sized + Send + Sync + 'static>(Arc<T>);

pub struct PortDescriptor { pub id: &'static str, pub type_name: &'static str }

// core/src/skeleton/mod.rs
impl Skeleton {
    pub fn declare(&self, subsystem: &'static str) -> InitCtx<'_>;
    pub fn validate(&self) -> Result<(), Vec<PortGap>>;   // 缺口/重复/未使用全点名
    pub fn wire(&self) -> Result<(), Vec<PortGap>>;       // 拓扑序执行 provider 闭包
    pub fn seal(self) -> Arc<SealedSkeleton>;             // 封表：运行期只读封存
}
impl SealedSkeleton {
    pub fn get<T: ?Sized + Send + Sync + 'static>(&self, key: PortKey<T>) -> Arc<T>;
}
```

装配协议：

```rust
pub trait Subsystem: Send + Sync + 'static {
    fn id(&self) -> &'static str;
    /// 阶段 1：只声明与登记。**不解析别人的端口**（依赖还没全到）。
    fn declare(&self, ctx: &InitCtx<'_>) -> Result<(), InitError>;
}
// InitCtx（阶段 1 面）：
//   ctx.require(key)                 // 声明依赖（不解析）
//   ctx.provide(key, arc)            // 无依赖、可立即构造的端口
//   ctx.provide_with(key, |deps|…)   // 依赖别的端口才能构造：闭包在 wire 阶段执行
//   ctx.declare_panel(decl, |deps| -> Arc<dyn PanelFactory>)
//   ctx.runtime() -> tokio::runtime::Handle
```

### 3.2 三段时序

```
declare 段（同步、每子系统一次）      validate 段        wire 段（按拓扑序）       seal 后
  ├─ require(key)                     ├─ 缺提供 → 点名   ├─ 逐节点跑 provide_with   ├─ 宿主取口
  ├─ provide / provide_with           ├─ 重复提供 → 点名 ├─ 逐 factory builder 注入  ├─ 视图注入
  ├─ declare_panel                    ├─ 提供无人用 → 告警└─ 端口全部构造完成        └─ 运行期禁止再取
  └─ 只登记，不 cast、不 resolve      └─ 环 → 点名      （依赖闭包参数只能取自己
                                                          require 过的 key）
```

- **对账双向**：`require` 没有 `provide` = 错；同一 key 两个 `provide` = 错；
  `provide` 无人 `require` = 告警点名（揭示死端口 / 漏声明的依赖）。
- **拓扑序**：由 `require`→`provide` 有向图算；当前 13 条边的实际依赖图
  无环（叶子：dialog/notice/file/workspace.service/asset.service/lua.service/
  cpp.service/missive.service；链：missive.service → agent.service →
  sessions.vm → {workspace.vm, missive.vm}，detail.vm ← file.service +
  missive.service + answers）。环 → `validate` 报错；若将来真出现环，再加
  显式 `LateInit` 机制（本轮不做）。
- **封表后纪律**：`SealedSkeleton` 只读；端口一律在 wire 阶段 resolve 成
  `Arc<dyn _>` 存进工厂/VM/适配器字段；**运行期不 `get()`**（无懒解析）。
  这修正 v1「会话工厂每 spawn 懒解析」与「装配期封表」的矛盾。
- **Skeleton ≠ `ServiceRegistry`**：后者是 `cfg(debug_assertions)` 的
  「活着/崩了」状态面（`src/vm/registry.rs`，无生产消费方）；`Skeleton` 是
  「谁在哪」句柄面。两者保持分开，`Skeleton` 可持 `Arc<ServiceRegistry>`
  供 debug 拍。

### 3.3 错误处理

- `validate()` 返回 `Vec<PortGap>`，每项含 `(subsystem, key_id, reason)`；
  启动时失败 = 装配失败（panic 或 main 返回 Err 均可，测试可断言文案）。
- `provide_with` 闭包返回 `Result<Arc<T>, InitError>`：子系统内部构造失败
  （如 service spawn 失败）走同一条报错通路，不静默降级——保持
  「on_crash 只上报不拉起」的纪律（`on_crash_hook` 在子系统 `provide_with`
  内部注册，行为不变）。

### 3.4 宿主作为装配参与者

宿主（`bootstrap()` 的后继）同样走 `declare`：注册
`HostUiPort`（窗口/坞态读 + 窗口动作）、`TabsPort`（账本命令）、
`SessionFactory`、`AnswerDeliveryPort`、`SettingsHandle`，以及宿主自建的
4 族面板 factory（§4.2）。`Domains::bootstrap` 的硬编码顺序被
`Skeleton::wire` 取代；`Watch` 双直订等接线动作变成各子系统 `provide_with`
里的显式 `events` 端口参数（顺序由拓扑序保证）。

### 3.5 共享登记件（非 trait 端口）

`AnswerOutbox`（`composite → Arc<dyn FeedbackSink>` 的共享表，写入 = 会话
工厂，读取 = missive VM 转发）不是消息端口而是**共享状态件**：类型定义
（`AnswerOutbox` / `FeedbackSink`）迁 `core::contract::answers`，实例由宿主
在 `provide` 阶段登记为一个端口（`AnswerOutboxKey`），两个消费方通过
`require` 拿到同一 `Arc`。`SettingsHandle`（`Arc<RwLock<AppSettings>>`）同
形态：类型在 `core::config::settings`，宿主实例化并注册为端口，agent 会话
工厂与设置面板共享同一份。

---

## 4. View 注册：PanelFactory + 9 族统一注册 + 启动期预建（Q5/Q5b 定案）

### 4.1 半擦除与注入面

```rust
// core-ui/src/panel.rs
pub trait PanelFactory: Send + Sync {
    fn decl(&self) -> PanelDecl;                        // kind / slot / pinned / claims
    fn build(&self, ctx: &PanelBuildCtx) -> Option<BuiltPanel>;
}
pub struct PanelDecl {
    pub kind: PanelKind, pub slot: Slot, pub pinned: bool,
    pub claims: fn(&OpenObject) -> bool,                // 纯函数谓词
}
pub struct PanelBuildCtx<'a> {
    pub key: &'a PanelKey,
    pub window: &'a mut Window,
    pub cx: &'a mut App,                                // 建实体走 cx.new；不再借 Context<TabSurface>
    pub ui: &'a Arc<dyn HostUiPort>,                    // 槽位可见性读 + 窗口动作（§5.4）
}
```

- **注入面分两半**：工厂自己的域端口在 `wire` 阶段由 Skeleton 注入（工厂
  构造闭包 `|deps| -> Arc<dyn PanelFactory>` 的参数），存工厂字段；`build`
  每次调用只额外带 `PanelBuildCtx`（key/window/cx/ui）。这补上了 v1 §4 与
  §8.3 的矛盾（「工厂不 sk.get()」但签名里没有注入参数）。
- `claims` 入 `PanelDecl`（纯函数指针）；当前 9 族里只有 File 族有真谓词
  （`detail_content_subsystem::claim_file`，见 `registry.rs:112`）。
- `validate` 同时检查：`PanelKind` 唯一、`PanelKey` 的 kind 必已注册、
  claims 重叠需显式报错（现表只有 File 有 claims，无冲突）。
- 建实体一律 `cx.new(|cx| …)`（`&mut App` 与 `&mut Context<T>` 的 `new`
  同源，**不**触碰 `TerminalApp` 的 lease；`&mut App` 只用于建实体与读注入
  端口，纪律写在 `PanelBuildCtx` 文档里）。

### 4.2 9 族注册归属与建面时机（Q5/Q5b 定案）

| 族（`PanelKind`） | 声明者（注册 factory） | 建面时机 | 面板类型位置 |
|---|---|---|---|
| Console | 宿主 | **启动期预建**（shell 调 factory） | `src/view/console_surface.rs`（宿主） |
| AssetTree | `asset-subsystem` | **启动期预建** | `asset_subsystem::view::AssetOverview` |
| Missives | `missive-subsystem` | **启动期预建** | `missive_subsystem::panel::MissivesPanel` |
| File | `detail-content-subsystem` | 运行期 `align` 差集建面 | `detail_content_subsystem::view::{md,text}` |
| MissiveChain | `detail-content-subsystem` | 运行期 `align` 差集建面 | `detail_content_subsystem::view::missive` |
| LogViewer | 宿主 | 运行期 `align` 差集建面 | `src/view/log_viewer/` |
| SolutionForm | 宿主 | 运行期 `align` 差集建面 | `src/view/solution_config/` |
| ConfigPanel | 宿主（内部仍查 `settings::panel_by_id`） | 运行期 `align` 差集建面 | `src/view/settings/` |
| DebugSection | 宿主（内部仍查 `debug::section_by_id`；`cfg(debug_assertions)`） | 运行期 `align` 差集建面 | `src/view/debug/` |

（左槽 `workspace-overview` 是固定家具，不在九族账本内，不经 factory。）

**boot 3 族的「启动期预建」（B2）**：

1. `shell::build` 不再 `cx.new(AssetOverview::new(...))` 这类直接命名子系统
   类型；改为向注册表按 `PanelKind` 解析三个启动族 factory 并立即
   `build(ctx)` 得到实体（key 固定：`Console:"main"` / `AssetTree:"asset"` /
   `Missives:"inbox"`，与今天 `seed` 的 key 逐字一致）；
2. 照今天的顺序 `add_panel_view` 入 DockArea（left workspace-overview、right
   asset+missives 且默认激活 asset、center console）；
3. `TabSurface::seed` 照旧登记 site 双表 + 补写账本成员；
4. 运行期 `align` 只会遇到另外 6 族的 `Add`，boot 3 族永不进 `align`。

**收益与保留项**：注册面九族统一（`TabRegistry::builtin()` 静态表退役；
壳不再硬编码子系统 view 类型）；行为、wake 任务句柄、`TerminalApp` 字段、
11 个测试文件的直读全部保真。`BootViews` / `seed` / `rebind` 暂时保留
（后续可再收）。**不做**「懒建面」（B1）：启动建面时机后移 = 行为变更 +
wake 句柄懒绑定 + console 换底重做，收益不足。

### 4.3 视图能力纪律（R2 延伸）

- 视图只持：注入的域 VM 端口（`Arc<dyn WorkspaceVm>` 等）、`HostUiPort`、
  `TabsPort`、自己的工厂局部状态；**不读 `TerminalApp`、不持
  `WeakEntity<TerminalApp>`（子系统视图）**、**不 `sk.get()`**。
- 现有 9 个 `*Host` trait（`AssetHost` / `MissiveHost` /
  `WorkspaceOverviewHost` / `SolutionConfigHost` / `MissivesDebugHost` /
  `LuaHost` / `CppHost` / `ClangdConfigHost` / `AgentTemplatesHost`）与
  `src/view/shell/mod.rs` 里 8 个 `App*Host` 实现整批退役：读镜像的方法
  → 直接读注入端口的 `snapshot()`；命令方法 → 域 VM 端口的 tell；窗口
  动作 → `HostUiPort`；开签/认领 → `TabsPort`。
- 宿主自建视图（console / log_viewer / settings / debug / solution_config
  的宿主侧扩展）可继续在宿主 crate 内用 `WeakEntity<TerminalApp>`（它们
  就是宿主的一部分），但同样经注入端口取域数据；`src/view/*` 里的
  `impl TerminalApp` 扩展块（`solution_config` / `debug` / `log_viewer` /
  `settings` 四处）随 §6 动词分流退役。

---

## 5. 通信纪律：四类流向（修订 v1 §5）

### 5.1 四流向

```
① View ──tell──► 域 VM / TabsVM            （域端口 / TabsPort：无返回数据，bool 受理）
② 域 VM / TabsVM ──snapshot+version──► View（版本门：宿主泵比版本，翻转才 notify；render 同步读）
③ 域 VM ──take_effects()──► 宿主泵 ──► Window / DockArea / notice / TabsVM / 退进程
④ View ──HostUiPort / TabsPort──► 宿主（同步主线程：读槽位可见性、交焦、关坞、开签账本命令）
```

- ① **命令进**：View→VM、VM→Service 全是端口方法；VM 端口 tell，Service
  端口 `PortFuture`（只在后台任务 await）。
- ② **数据出**：版本门快照协议原样（v1 不变）。
- ③ **效果出**：域 VM 产出本域 `Effect`，宿主泵取件执行；需要 `Window`/
  `DockArea`/进程的动作只在这里碰窗口。`QueueOpener`（detail 无窗口排队开签）
  退役为 `core::contract::detail::Effect::OpenTab(PanelKey)`（跨线程开签 = 一个
  效果实例）。
- ④ **View→Host**：窗口态读取与同步窗口动作走 `HostUiPort`；开签统一走
  `TabsPort`（账本记一笔 → align → factory.build，开签唯一实现不变）。
  **修正 v1**：`focus_active_center_panel` / `close_right_dock` 是视图点击
  触发的宿主窗口动作（今天由 `AssetHost`/`MissiveHost` 直调），不是 VM
  Effect；`right_dock_open` 这类「槽位是否可见」读取归 `HostUiPort`。

### 5.2 宿主泵

- 逐域节奏保持今天常量（`src/app.rs:227-253`）：`ASSET/WORKSPACE/MISSIVE/
  LUA/CPP_WAKE_INTERVAL_MS = 16`，`DETAIL/DIALOG/NOTICE_WAKE_INTERVAL_MS =
  50`；`advance_clock` 驱动的测试按这些值推进。
- 泵的职责统一为：`for e in vm.take_effects() { match e { … } }` + 版本门
  `if v > painted { notify; painted = now }`。是否合并成单任务不影响语义
  （Open Question §10）。
- 「HostPort 不建」改写：**没有单一 HostPort**；宿主窄缝由四件组成——
  `HostUiPort`（视图→宿主窗态/动作）、`TabsPort`（视图→宿主账本命令）、
  各域 `Effect` 执行器（VM→宿主，宿主私有 match）、`declare` 里注册的
  宿主实现端口（`SessionFactory` / `AnswerDeliveryPort`）。

### 5.3 效果归属与穷举

- 域 Effect 变体由宿主 match 执行：`Notice`/`Completed`/`Retrying` → notice
  端口（级别由宿主泵映射，不按文案判）；`OpenLanded` → shell IO（MRU push /
  asset 注册 / 书信绑定）；`Fatal` → `surface_fatal`（update lease 外）；
  `OpenTab` → `TabsPort::open_tab`。
- dialog/notice 的 overlay 生命周期 Effect 仍由各自 overlay 泵执行（宿主
  常驻视图），语义不变。
- 新增 Effect 变体在宿主穷举 match 处编译失败（期望性质）。

### 5.4 `HostUiPort` 形状（core::contract::host_ui，示意）

```rust
pub trait HostUiPort: Send + Sync + 'static {
    /// 槽位是否可见（取代 AssetHost/MissiveHost::right_dock_open 的渲染闸门）
    fn is_slot_open(&self, slot: Slot) -> bool;
    /// 焦点交回当前中心面板（同步主线程动作）
    fn focus_active_center(&self);
    /// 关右坞（同步主线程动作）
    fn close_dock(&self, slot: Slot);
}
```

视图持 `Arc<dyn HostUiPort>`；宿主实现内部持 `WeakEntity<TerminalApp>` +
`Window` 上下文由 `PanelBuildCtx` 传入的 `cx`/`window` 现取（实现细节，
不外露）。

### 5.5 quit/close 编排留宿主

`quit_intent` / `close_agent` / `on_close_idle` 这一组编排（`AgentPort::quit`
受理 → `ask_idle` → `DialogPort` 确认 → `pending_idle_op`/`dialog_op` 单槽 →
`finish_op`/`finish_close`/`finish_quit`）是「多端口 + 弹框 + 退进程」的宿主
流程，**保持宿主侧编排**与单槽形态，不做成 VM Effect（v1 §6③ 的
`Effect::ExitRequested` 说法删除）。

---

## 6. 宿主动词判决表（按代码逐条重排）

| 动词（`src/app.rs` / `src/view/*`） | 判决 | 去向 |
|---|---|---|
| `toggle_project_collapse` / `toggle_solution_collapse` | **① 域端口命令（Q8 改判）** | `WorkspaceVm::collapse_project` / `collapse_solution`（状态住快照 `collapsed_projects`/`collapsed_solutions`，actor 单写者） |
| `submit_missive_op` / `begin_forward` / `complete_missive` | ① 域端口命令 | `MissiveVm` |
| `open_missive_detail` | ① 域端口命令 | `DetailVm::open_missive` |
| `submit_lua_set_roots` / `submit_lua_search` | ① 域端口命令 | `LuaVm::set_roots` / `search` |
| `submit_cpp_set_roots` / `submit_cpp_search` / `submit_cpp_watch` / `submit_cpp_set_clangd_path` | ① 域端口命令 | `CppVm` |
| `submit_agent_template_save` / `submit_agent_template_delete` / `create_agent` / `close_agent` / quit 受理面 | ① 域端口命令 | `SessionsVm`（`save_template`/`delete_template`/`begin_create`/`close`/`quit`） |
| `begin_open` / `request_create_solution_at` | ① 域端口命令 | `WorkspaceVm::open` / `op`（`action:"create_solution"`） |
| `refresh_assets` | ① 域端口命令 | `AssetVm::refresh` |
| `save_pi_agent_path` | ① 共享句柄写 | `SettingsHandle`（`core::config::settings`，宿主注册端口） |
| `open_object` | ① 账本命令 | `TabsPort::open_object(obj)`（claims 查询 → `open_tab`） |
| `show_assets_panel` / `show_missives_panel` / `show_right_slot_panel` / `open_config_panel` / `open_debug_section` / `open_log_viewer_tab` / `open_solution_config_tab` | ① 账本命令 | `TabsPort::open_tab(kind, key)`（各为一行皮） |
| `copy_enabled` | ② 宿主渲染读 | 窗口选区读（菜单渲染比对翻转才重建，非端口） |
| `focus_active_center_panel` / `close_right_dock` | **④ View→Host 窗口动作（改判）** | `HostUiPort::focus_active_center` / `close_dock`（同步，主线程） |
| `quit_intent` 退进程判决 / `finish_close` / `finish_quit` | 宿主编排（保留单槽） | 宿主流程：`SessionsVm` + `DialogVm` + 窗口关闭/退出（§5.5） |
| `on_open_landed` / `on_workspace_effects` / `enqueue_detail_opens` / `enqueue_missive_opens` / `sync_asset_registration` / `align_surfaces` | 宿主泵执行器 | 各域 `Effect` 的执行 + 版本门 notify（§5.2） |

---

## 7. DLL 化台阶（T0 / T1 / T2）

> T1 目标已定（§7.3，Q7：Rust ABI 共享动态库）；实施以 §7.4 spike 的 go/no-go
> 为前置；未过则降级为「与主工程一起编译」。

### 7.1 T0（本轮做，不受 T1 影响）

内部 crate + Skeleton 注册制；端口形态 = `core` trait + serde owned 数据 +
命名 trait 推口（§2）。T0 的收益立即兑现（依赖边清零、装配显式化、视图注册
统一），且它是 T1/T2 的共同前提。

### 7.2 两个硬事实（v1 §7 保证清单为什么不够）

1. **Rust 无稳定 ABI**：跨 dylib 传 Rust 类型（`Arc<dyn Port>` 的 vtable、
   `Box<dyn Any>` 的 TypeId downcast、泛型单态化、`&mut App`）只有在两侧
   使用**同一份编译产物/符号**时才安全。
2. **cargo 默认把依赖静态编进每个 cdylib/dylib**：即使同一 Cargo.lock /
   同一 rustc / 同一 profile / feature 统一，插件 dylib 与宿主仍各自带一份
   `core`/`gpui-kit`/`kameo` 的静态副本 → `log` 全局 logger、gpui 全局状态、
   `OnceLock` 单例、TypeId、panic hook 全部各一份。所谓「同源同工件」必须
   是「**同一份动态库文件被 dlopen 共享**」，不是「同一份源码编了两遍」。
   此外 `-C metadata`（crate disambiguator）差异也会让同一类型的 TypeId 在
   两份副本里不同。

### 7.3 T1 目标：Rust ABI 共享动态库（方案 1，Q7 定案）

**做法**：`core`、`core-ui` 以及任何被跨界触碰的依赖（gpui-kit / kameo /
 tokio）以 `crate-type = ["dylib"]`（可并存 `rlib`）出货；宿主与插件 exe/so
链接**同一份** `.dylib`（`-C prefer-dynamic` / RUSTFLAGS）；插件本体仍是
cdylib 导出 `extern "C" fn register(...)`。

**能得到**：`Arc<dyn Port>`、`Any` downcast（`PortKey<T>`/`Erased<T>`）、
半擦除 `PanelFactory`（`&mut App` + gpui Entity）、gpui 全局单例、`log` 漏斗
全部原样跨边界 → 「T0 后 T1 只换注册入口、子系统代码零改」字面成立。

**代价/风险**：① cargo 对 `prefer-dynamic` 的依赖构建不完善（第三方依赖默认
只产 rlib，需逐个覆盖 crate-type / 构建脚本 / vendor patch）；② rustc 的
dylib 无 ABI 稳定承诺，升编译器或依赖可破；③ 验证清单长（§7.4）；
④ macOS 打包 / codesign / rpath（`@loader_path`）、CI 产物管理；⑤ 只能同
工具链同 profile 发货。

**降级条款（Q7）**：spike 证伪 → **放弃独立编译**，T1 退化为「**与主工程
一起编译**」：子系统/插件始终随主工程同一次 cargo 构建出货，不再追求独立
编译、独立工具链或 dylib 交付；dylib 产物（`crate-type`、`prefer-dynamic`、
rpath/codesign）全部撤销。**注册式装配与端口契约保留**——它们的目的变成
结构统一（依赖图可控、装配显式化、可替换/可测），而不是独立交付。

**不走的路线（记录取舍）**：方案 2（C ABI 插件边界，显式函数表 + 字节载荷）
与方案 4（WASM component）不作 T1 目标（前者让 `PanelFactory` 不可跨、每端口
加桥接层；后者与 gpui/线程模型不兼容）。T2（跨进程 RPC）是**独立的远期
台阶**，不依赖 T1 结论；端口形态（命名 trait + serde owned + 无通道数据）
已为其铺路。

### 7.4 T1 spike 任务清单（先做探针，go/no-go）

探针工作区 = `core`（含 `PortKey<T>`/`Erased<T>` downcast + serde 数据）+
1 个带 view 的子系统（VM 端口 + 服务端口 + 推口 trait + `PanelFactory`）+
宿主 bin（启动、注册、调端口、建面板）。任务按依赖序：

| # | 任务 | 验收标准 |
|---|---|---|
| T1-S1 | **构建配方**：让 `core`/`core-ui`/gpui-kit/kameo/tokio 以 dylib 产出并被宿主与插件链接同一份 | 可复现的最小 cargo 配方（`crate-type`/RUSTFLAGS/patch 或构建脚本）写进文档；`otool -L` 确认宿主与插件指向同一 dylib 路径、无静态副本 |
| T1-S2 | **TypeId / downcast**：插件注册 `PortKey<T>`，宿主 `get` 取回 `Arc<dyn Port>` | 跨边界 downcast 成功；反向（宿主端口给插件）同样成功 |
| T1-S3 | **trait object vtable**：宿主调 `Arc<dyn WorkspaceVm>` 进插件实现；插件调推口 trait 进宿主实现 | 双向调用正常，无符号缺失/崩溃 |
| T1-S4 | **全局单例唯一**：插件内 `log::info!` 进宿主 logger；`Arc::ptr_eq` 验证 `AnswerOutbox`/`SettingsHandle` 两侧同一份；`OnceLock` 计数两侧同值 | 三条全中（各一份 = 失败） |
| T1-S5 | **panic / allocator**：插件 panic 由宿主 `catch_unwind` 接住不 UB；跨边界 `Arc` 在另一侧 drop，弱引用计数按预期归零 | 无 UB、无泄漏、无 abort（策略写进文档） |
| T1-S6 | **gpui 面**：宿主把 `&mut App`/`Window` 传进插件 `PanelFactory::build`，插件建 Entity 并渲染进宿主 DockArea；gpui 全局状态只有一份 | 无头窗口 + 真实窗口各跑一次；渲染/事件/焦点正常 |
| T1-S7 | **打包/签名**：macOS bundle 装 dylibs，`@loader_path`/rpath + codesign 后启动 | 打包产物可启动、插件可注册 |
| T1-S8 | **工具链回归面**：记录依赖固定方式（rev / `=` 版本）与升级回归成本；尝试升一次 rustc/依赖看破坏面 | 产出升级影响清单（不要求“不破”，要求可知可控） |

**go / no-go 门槛**：
- **通过**（S1 可复现 + S2/S3/S4/S5 全过 + S6 通过）→ T1 按 §7.3 方案 1 实施
  （含视图 dll 化）；
- **部分过**（S2–S5 过、S6 不过）→ 仅「带 view 的子系统」保留在主工程编译面
  （服务侧 dll 化，视图留宿主）；是否采用回写本节；
- **证伪**（S1 不可复现，或 S2–S5 任一不过）→ 按 Q7 降级：放弃独立编译，
  T1 改为「与主工程一起编译」（§7.3 降级条款）。

**spike 结论（2026-12-20）：通过（go）**。探针工作区见 `spikes/t1-dylib/`，
完整证据/失败尝试/命令见 `Docs/t1-dylib-spike-report.md`（基准 rustc/cargo
1.99.1，macOS 27.2.1 arm64；升级测试 rustc/cargo 1.100.1）。

- S1 可复现：`./build.sh --clean`；宿主与插件 `otool -L` 同指向
  `@rpath/libprobe_core.dylib` / `libprobe_core_ui.dylib` / `libstd-*.dylib`，
  `nm` 与 `DYLD_PRINT_LIBRARIES` 证明无第三方静态副本、单映射。
- S2–S5 全过：TypeId/downcast 双向、vtable 双向 + PortFuture(tokio) +
  serde JSON、logger/`Arc::ptr_eq`/OnceLock 唯一、插件 panic 由宿主
  `catch_unwind` 捕获（hook 计数 1）且跨边界 `Arc` drop 归零。
- S6 通过：无头 `TestAppContext` 与真实 macOS 窗口均完成插件建
  `Entity<Panel>`、DockArea 插入、渲染、焦点、事件与共享探针；gpui 全局
  状态仅一份（`App` 的 TypeId 与函数锚点两侧相同）。
- S7 通过：bundle 布局 + `@loader_path`/`@executable_path/../Frameworks`
  rpath + ad-hoc codesign 后启动，插件注册/全量 run/ui 均成功。
- S8 已记录：直接依赖 `=` 精确 pin + `Cargo.lock`；1.100.1 整批重建全过
  （`libstd` hash、TypeId 变化，cargo 1.100 `-C rpath` 行为变化由显式
  `-C link-arg=-Wl,-rpath,@loader_path` 消除）；混用 1.99.1 宿主与 1.100.1
  共享 dylib 会 dyld `Symbol not found` → 升级必须整批重建。

**实施细化（spike 验证的聚合 facade dylib 形态）**：不逐个把第三方依赖变
`.dylib`（vendor 全覆盖在本机实测因 `no_std`/host-target 双份 rlib/同名
install_name 冲突不可复现），而是只让 `core`（无 gpui）与 `core-ui`（含
gpui-kit）以 `crate-type = ["dylib", "rlib"]` 出货；gpui-kit/gpui 栈静态折叠
进 `core-ui`，tokio/kameo/log/serde/serde_json 静态折叠进 `core`，由两者
`pub use` re-export。**宿主与插件只依赖 core/core-ui（经 re-export 使用第三方
API），禁止直接依赖 gpui-kit/tokio/kameo/log 等**——否则会静态编入第二份。
构建配方：`RUSTFLAGS="-C prefer-dynamic -C rpath -C link-arg=-Wl,-rpath,@loader_path"`
+ `--target <host-triple>` + 复制 `libstd-*.dylib` 到输出目录；插件导出
`extern "C" fn probe_plugin_register(*const HostApi) -> *const PluginApi`
（入口不 panic；只走 Rust ABI 调端口）；宿主必须等所有插件端口对象与
插件创建的 gpui Entity 销毁后才可 dlclose 插件；gpui 全局只由宿主
application/init 初始化。生产需 pin toolchain 并整批重建/回归。
**降级条款未触发。**

### 7.5 承诺强度

- **T1 前置已达成（2026-12-20 spike 通过，go）**：现在承诺 T0 与 T1 方案 1
  （按 §7.4 的聚合 facade dylib 形态，含视图 dll 化）；结论已回写本节，
  T1 实施 change = `openspec/changes/t1-dylib-packaging`（依赖 A/B/C 合入后执行）。工具链/依赖升级必须整批重建 host + plugin + 共享
  dylib（见 §7.4 spike 结论与报告 S8）。
- T2 的端口形态前提已在 §2 落地（命名 trait 端口 + serde owned + 无通道
  数据）——**但「子系统代码零改」不成立**：T2 要求服务/视图拆分（视图不能
  跨进程传 gpui），且快照读要宿主侧镜像。文档如实写「端口 trait 不变、
  端口 impl 换远程代理；视图留宿主」。
- 「内部 crate 与 dll 区别不大」的前提清单（v1 四条）作废，替换为 §7.2/§7.4。
- T1 实现边界（spike 实测）：只有 `core` / `core-ui` 两份 dylib；第三方依赖
  折叠其中并经 re-export 暴露（子系统/插件不得直接依赖第三方 crate）；
  `PanelFactory` 等含 gpui 类型的契约住 `core-ui`；发布包必须同带
  `libstd-*.dylib` 并处理 `@loader_path` / bundle rpath / codesign。

---

## 8. 端到端示例：workspace 域（注册 + 三方通信）

### 8.1 `core::contract::workspace`（示意）

```rust
// ---- 数据：serde owned ----
#[derive(Clone, Serialize, Deserialize)]
pub struct TreeSnapshot { /* 项目树快照 */ }
#[derive(Clone, Serialize, Deserialize)]
pub struct ActionInvoke { pub action: String, pub target: String, /* … */ }
#[derive(Clone, Serialize, Deserialize)]
pub enum OpError { Rejected(String), /* … */ }
#[derive(Clone, Serialize, Deserialize)]
pub enum Effect {
    Notice(Option<String>, String),
    Completed(Option<String>, String),
    OpenLanded(PathBuf),
    Fatal(String),
}

// ---- VM 端口（tell + 快照读；无返回数据）----
pub trait WorkspaceVm: Send + Sync + 'static {
    fn snapshot(&self) -> Arc<WorkspaceSnapshot>;
    fn version(&self) -> u64;
    fn take_effects(&self) -> Vec<Effect>;
    fn open(&self, path: PathBuf) -> bool;
    fn op(&self, invoke: ActionInvoke) -> bool;
    fn collapse_project(&self, root: PathBuf, on: bool) -> bool;
    fn collapse_solution(&self, id: String, on: bool) -> bool;
    /* form_* … */
}
// ---- Service 端口（请求-响应，仅后台任务 await）----
pub trait WorkspaceService: Send + Sync + 'static {
    fn call(&self, invoke: ActionInvoke) -> PortFuture<Result<TreeSnapshot, OpError>>;
}
// ---- 推口（Service → VM；VM 实现，service 只认 trait）----
pub trait WorkspaceEvents: Send + Sync + 'static {
    fn push_tree(&self, event: TreeChanged);
    fn push_git(&self, event: GitOpFinished);
}
```

### 8.2 注册（`workspace-subsystem/src/lib.rs` 示意）

```rust
impl Subsystem for WorkspaceSubsystem {
    fn id(&self) -> &'static str { "workspace" }

    fn declare(&self, ctx: &InitCtx<'_>) -> Result<(), InitError> {
        let rt = ctx.runtime();                       // 共享 bin runtime
        ctx.require(AGENT_SESSIONS_VM_KEY);           // ClosePort 后继（SessionLifecyclePort）
        // 服务：无依赖，可立即提供；内部 spawn kameo actor + 适配器包成 core trait
        ctx.provide_with(WORKSPACE_SERVICE_KEY, move |_deps| {
            Ok(Arc::new(ServiceAdapter::spawn(&rt, /* on_crash */)) as Arc<dyn WorkspaceService>)
        });
        // VM：依赖 service 端口 + sessions 端口 → 在 wire 阶段解析
        ctx.provide_with(WORKSPACE_VM_KEY, move |deps| {
            let svc = deps.get(WORKSPACE_SERVICE_KEY)?;
            let sessions = deps.get(AGENT_SESSIONS_VM_KEY)?;
            Ok(Arc::new(VmHandle::spawn(&rt, svc, sessions, /* events impl */))
                as Arc<dyn WorkspaceVm>)
        });
        // 面板工厂：注入端口后构造（不 sk.get）
        ctx.declare_panel(
            PanelDecl { kind: PanelKind::SolutionForm, slot: Slot::Center, pinned: false,
                        claims: |_| false },
            |deps| Ok(Arc::new(SolutionFormFactory::new(deps.get(WORKSPACE_VM_KEY)?))),
        );
        Ok(())
    }
}
```

（`ServiceAdapter` / `VmHandle` / kameo 适配器全在 crate 内部；core 与外部
只见 trait。）

### 8.3 View 工厂（`workspace-subsystem/src/view/`，半擦除签名）

```rust
struct SolutionFormFactory { vm: Arc<dyn WorkspaceVm> }   // wire 期注入

impl PanelFactory for SolutionFormFactory {
    fn decl(&self) -> PanelDecl {
        PanelDecl { kind: PanelKind::SolutionForm, slot: Slot::Center, pinned: false,
                    claims: |_| false }
    }
    fn build(&self, ctx: &PanelBuildCtx) -> Option<BuiltPanel> {
        let vm = self.vm.clone();
        let key = ctx.key.key.clone();
        let view = ctx.cx.new(|cx| SolutionConfigPanel::new(key, vm, /* hostui 若需 */, ctx.window, cx));
        Some(BuiltPanel::of(view))
    }
}
```

### 8.4 通信一圈（用户点「创建项目」）

```
SolutionPanel (View, 主线程)
 ①  vm.op(ActionInvoke{ action:"create_project", … })          // tell: 仅受理
      └─ WorkspaceVM (actor 信箱)
 ②        └─ svc.call(invoke).await                            // PortFuture（actor 任务体内）
               └─ WorkspaceService (actor) 干活
 ③                └─ events.push_tree(TreeChanged(snap))       // 推口（命名 trait）
      VM: 采纳快照（版本 +1），结果入本域 Effect 队列
 ④ 宿主泵（16ms 拍）: for e in vm.take_effects()
       Notice(msg)        → notice 端口（NoticeVm::show）
       OpenLanded(path)   → shell IO（MRU push / asset 注册 / 绑定）
       OpenTab(key)       → TabsPort::open_tab（账本记一笔 → align → factory.build）
 ⑤ 下一帧: panel.render 读 vm.snapshot()（版本门翻转才重绘）    // 数据出
```

跨子系统读（detail 域读文件，原 crate 边 `detail→file`）：

```rust
// detail-subsystem declare:
ctx.require(FILE_SERVICE_KEY);
ctx.require(MISSIVE_SERVICE_KEY);
ctx.require(ANSWER_DELIVERY_KEY);
ctx.provide_with(DETAIL_VM_KEY, |deps| {
    let file = deps.get(FILE_SERVICE_KEY)?;        // Arc<dyn FileServicePort>
    let missive = deps.get(MISSIVE_SERVICE_KEY)?;  // Arc<dyn MissiveServicePort>
    let answer = deps.get(ANSWER_DELIVERY_KEY)?;   // Arc<dyn AnswerDeliveryPort>
    Ok(Arc::new(DetailVmHandle::spawn(&rt, file, missive, answer)) as Arc<dyn DetailVm>)
});
```

---

## 9. 迁移与退役清单

| 项 | 去向 |
|---|---|
| `crates/{shared-vocab,op-schema,service-config}` | 并入 `core::{vocab,schema,config}` |
| 各 `contract.rs` 的 kameo 消息 / `oneshot` / `Arc<dyn Fn>` | 数据迁 `core::contract::<域>`；消息/闭包/适配器留子系统内部；闭包通道改命名 trait（§2.2 规则 3） |
| `ClosePort` / `PushPort` / `ReplyPort` / `NoticePort` / `Watch{deliver}` / `WatchReq{VmHandle}` | 统一命名 trait 端口迁 core（特设缝删除） |
| 9 个 `*Host` trait + 8 个 `App*Host`（`src/view/shell/mod.rs`） | 退役：读→端口快照；命令→域端口；窗口动作→`HostUiPort`；开签→`TabsPort` |
| `src/view/{solution_config,debug,log_viewer,settings}` 的 `impl TerminalApp` 扩展块 | 退役，动词按 §6 分流 |
| `detail_opener::QueueOpener` | `core::contract::detail::Effect::OpenTab(PanelKey)` |
| `TabRegistry::builtin()` 静态 9 族表（`src/view/center/registry.rs`） | 9 族 `PanelFactory` 注册（boot 3 族启动期预建）；`BuiltPanel` 迁 `core-ui` |
| `BootViews` / `seed` / `rebind` | **暂时保留**（B2：启动期预建 + seed 保真） |
| `DomainHandles` cfg 两态（`src/vm/handles.rs`） | 端口全 `Arc<dyn _>` 后收敛为「端口袋」；测试走 fake 端口实现（工作量见 §10 风险） |
| `src/vm/answer.rs` `HostAnswerPort` | 宿主实现 `core::contract::answers::AnswerDeliveryPort`（注册进 Skeleton） |
| `agent::inject::{AnswerOutbox, FeedbackSink}` | 类型迁 `core::contract::answers`（共享登记件端口） |
| `agent::session::{SessionFactory, SessionIo}` | 迁 `core::contract::agent`；先收窄 `pi_shell_rs::rpc::QuitOutcome` 等三方类型（§2.6） |
| `src/vm/settings.rs`（`AppSettings`/`SettingsHandle`/`resolve_agent_bin`） | `core::config::settings`；实例由宿主注册为端口 |
| `TabsVM` / `ThemePrefVM` / `MetricsVM` / `ServiceRegistry` | 留宿主；`TabsPort` trait 在 `core::contract::tabs` |
| `Domains::bootstrap`（`src/vm/mod.rs`） | 被 `Skeleton::{declare,validate,wire,seal}` + `Subsystem::declare` 取代（硬编码 13 处跨 crate 引用清零） |
| `logging` | 不进 core（`main` 第一行 init，不变） |

---

## 10. 分阶段、验收与 Open Questions

> 已拆 change：阶段 A = `openspec/changes/core-contracts-extraction`；
> 阶段 B = `openspec/changes/skeleton-registration-assembly`（依赖 A 合入）；
> 阶段 C = `openspec/changes/panel-factory-view-registration`（依赖 A 合入）。
> T1 spike（§7.4）另开 change。

### 阶段 A：Core 契约 + 端口 trait 化（不改装配方式）

- 建 `core` / `core-ui`；`shared-vocab` / `op-schema` / `service-config` 并入；
  `OpenObject` / `AssetKind` / `Slot` / `PanelKind` / `PanelKey` /
  `SettingsHandle` / `AnswerOutbox` 归位；10 个域 `contract` 迁入 + kameo
  消息内部化；闭包通道 → 命名 trait；VM 端口 tell 形、Service 端口
  `PortFuture`；`SessionIo` 三方类型收窄。
- 验收：`core` 的 Cargo.toml 无 gpui/kameo/logging 依赖；`cargo test` 全绿；
  各子系统编译面仍可独立构建；现有行为测试零改写语义。
- 风险：`SessionIo`/`QuitOutcome` 等三方类型收窄的连带改动；contract 体量
  （`workspace` 1477 行、`missive` 779 行）。

### 阶段 B：Skeleton 两段式装配 + 内部边清零

- `PortKey<T>` / `Skeleton::{declare,validate,wire,seal}` / `Subsystem` /
  `InitCtx`；各子系统实现 `declare`；宿主注册自身端口；`Domains::bootstrap`
  退役；13 条 path 依赖清零。
- 验收：`cargo tree -p <每个子系统>` 不含任何其它子系统（路径依赖检查脚本
  或命令入 CI 清单）；`validate()` 无缺口；启动行为不变（逐域 16/50ms 节奏、
  on_crash 只上报不拉起、wake 泵、版本门）；`ServiceRegistry` 行为不变。
- 风险：拓扑序与现有 bootstrap 顺序差异（`dialog`/`notice` 先于 `agent`、
  `missive` 先于 `agent`、`file` 最后起——拓扑序自动保证，但测试里的
  spawn 顺序断言要核）。

### 阶段 C：View 注册 + 宿主瘦身

- `core-ui` 的 `PanelFactory` / `PanelDecl` / `PanelBuildCtx` / `BuiltPanel`；
  9 族注册（boot 3 族启动期预建 B2）；`HostUiPort` / `TabsPort`；§6 动词
  分流；9 个 `*Host` trait + `App*Host` + `impl TerminalApp` 扩展块退役；
  `QueueOpener` 退役；`DomainHandles` 两态收敛。
- 验收：`src/view/shell/mod.rs` 中 `App*Host` 实现清零；`src/app.rs` 行数
  明显下降（量化目标实施期定）；`tab_tests` / `asset_overview_tests` /
  `missives_tests` / `menu_tests` / `solution_config/panel_tests` 等全绿；
  启动三签行为（console 恒第一签不可关、右槽 asset 默认激活、左槽固定）不变。
- 风险：测试两态改造面（`cfg(test)` 分叉遍布 `handles.rs` 与 `src/vm/mod.rs`，
  需建 `testkit` 放 fake 端口实现）；`PanelBuildCtx` 里 `&mut App` 的租约
  纪律（不读 `TerminalApp`）；`Context<TabSurface>` → `&mut App` 的 `cx.new`
  语义验证（走无头测试先钉）。

三阶段各自可独立合入；A 是 B/C 的前提，B 与 C 可并行。

### T1 spike（与 A/B/C 并行，不阻塞）

T1 目标与降级条款已定（§7.3，Q7）；先做 §7.4 的探针任务（T1-S1..S8）
拿 go/no-go 结论，再决定是否开 T1 实施 change。

### Open Questions（剩余）

1. **Effect 泵形态**：逐域任务（现状 8 个 wake 任务）vs 单一调度器分域
   take_effects——节拍不变的前提下纯实现选择，实施期按测试影响定。
2. **`TabsPort` / `HostUiPort` 放 `core` 还是 `core-ui`**：`TabsPort` 无 gpui
   类型（`PanelKey` 在 core）→ 放 `core`；`HostUiPort` 也无 gpui 类型（动作
   由宿主实现现搭）→ 放 `core`。`core-ui` 只留 `PanelFactory`/`PanelBuildCtx`/
   `BuiltPanel`（含 gpui 类型）。（倾向已定，实施期确认 `HostUiPort` 是否
   需要窗口上下文参数。）
3. **`testkit` 组织**：fake 端口实现放 `core::testkit`（feature 门控）还是
   独立 `testkit` crate（避免生产编译面携带）。
4. **`SessionIo` 收窄的具体形状**（§2.6）。

### 风险清单

| 风险 | 缓解 |
|---|---|
| 端口 ID/类型写错从编译期变运行期 | `PortKey<T>` 类型键 + `validate()` 双向对账 + 装配失败即启动失败（阶段 B 前先写对账单测） |
| 拓扑序改动导致启动时序漂移 | 保留逐域节拍常量；阶段 B 验收逐项对照 wake/on_crash/overlay 时序测试 |
| 测试两态改造量大 | 阶段 C 先建 `testkit` fake；按域逐个迁移（`handles.rs` 字段 → 端口袋） |
| `&mut App` 注入放大面板能力 | `PanelBuildCtx` 只开放建实体与注入端口；子系统的 `PanelFactory` 测试用例断言不触 `TerminalApp` |
| core 单包重编译面扩大 | 接受（§1.2）；瓶颈出现时按 `core::contract::<域>` 拆小 crate + 重导出 |
| T1 dylib 工具链风险 | §7.4 探针 spike 判 go/no-go；证伪则按 Q7 降级为「与主工程一起编译」（撤销 dylib 产物，端口/注册结构保留） |
