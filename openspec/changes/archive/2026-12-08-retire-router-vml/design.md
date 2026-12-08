# Design: retire-router-vml

见 proposal.md 的 Why/What。本文只定 HOW。

## Context

- **旧总线残留面（勘察实录）**：`vml::ViewModelRoot::bootstrap` 仍注册
  装载七实例（core.fake + 六服务 `impl Service` 适配壳）；`drain()` 只剩
  `STATE_CHANGE`（→ `root.states` 快照 + agent 换绑）与 `ROUTE_ERROR`
  （→ notice 认领）两臂；`Router` 全家（pending/trace/dead_letters/
  订阅转发）只剩观测消费（debug `pending` 行、测试钉）与 `ask_core`
  死信测试面；`service_layer::poll_sessions` 每 50ms → `root.drain()` +
  `dispatch`（效果取件与 notice 回灌在此）。生产**无停用/重装载调用方**
  （`.disable` 仅测试），**无实例重建路径**（supervisor 只上报不拉起）。
- **直起模板已备**：六服务工厂同形（clean-batch "asset 同款"）——
  `mailbox::bounded` + `PreparedActor` + 裸 spawn（无 supervision）+
  `Messaging::spawn_task` 监视（JoinErr → supervisor 落 `error`）。
  asset 另持 `SPAWNED: HashMap<InstanceId, ActorRef>` 转口表。
- **service-core 消费谱**（甲案下）：`Service/ServiceCtx/Messaging/
  Envelope/Route/Corr/RouteError/fingerprint/contract_id` 消费方 =
  适配壳 + manager + 插件（全死）；幸存仅 `Payload`（workspace
  `action_args` → `ActionInvoke.args`，bin 消费）、`bootstrap_warn`
  （logging funnel 调用）、`ServiceState/InstanceId`（bin 侧采样/键）。
- **唤醒与效果面**：VM 效果（`VmDrain*`/notice）今天经 dispatch 每拍
  必取；`BusHealthVM` 的 `pending/listener_backlog/states` 由 `sample_bus`
  泵采（threads section 六行文含 `pending=`/`listener积压=` 两行）；
  `BusHealthVM.states` 生产无渲染消费（仅采样入 VM）。
- **既定意图**：clean-batch proposal 40（阶段 4 统一删除
  Router/Instances/driver/InboundBatch/dispatch/Listener）；merge design
  终局注记（vml 消亡，R1 执法 crate 边界 → 角色边界，主 crate 只持不透明
  句柄）；插件边界由用户裁定：**插件面退役，今后不直挂总线，将来需要时
  走单独的"插件对外节点"**。

## Goals / Non-Goals

- **Goal**：中间层三件套（service-core/service-manager/service-plugin）
  与 vml、example-plugin 整册退役；六服务直起；状态登记/crash 上报换新；
  BusHealth/debug 换血；spec 四 delta 落地；域行为测试期望值零改写。
- **Non-Goal**：插件对外节点（未来 change，本票只留注记）；六服务数据面
  行为与 VM/域逻辑零改动（只换句柄来源）；TabsVM 与 gpui 焦点对齐
  （GUI 侧保留，另票）；16ms watcher（已居 `src/app.rs`，无需搬）；
  停用/重装载能力的替代品（生产本无调用方，不为测试保留规格）。

## Decisions

**D1 · 甲案整册清场（用户裁定）+ 中间层归零。**
`service-manager`（catalog/scanner/loader/driver/Supervisor/Router/
Listener/Instances/runtime）、`service-plugin`、`example-plugin`、
`service-core`、`view-model-layer` 五 crate 删除；`contracts::demo` 随插件
面退役。幸存词汇再归位两件：`Payload` → `contracts`（workspace
`action_args` 签名与消费方零改），`bootstrap_warn` → `logging`（自持，
全仓唯一 stderr 豁免点语义不变）。`ServiceState/InstanceId` 不迁移 ——
新登记件自持两态枚举（spec ADDED `Runtime service registry`），bin 内
消费（BusHealth/threads）随之换型。

**D2 · 直起面：工厂签名换代，模板纪律原样。**
每服务 crate 暴露直起函数（替换 `fn(ServiceCtx) -> Box<dyn Service>`）：

```rust
// 各服务 crate（asset 同形 ×6）
pub fn spawn_service(
    handle: &tokio::runtime::Handle,
    on_crash: impl FnOnce() + Send + 'static,
) -> Result<kameo::actor::ActorRef<XxxService>, String>;
```

- 有界信箱（`SERVICE_MAILBOX_BOUND=64`）+ `PreparedActor` + 裸 spawn
  纪律逐字保留（无 supervision ⇒ kameo 自动 restart 结构上不存在）。
- **crash 监视随 spawn 走**：原 driver `JoinErr → supervisor.error` 换为
  —— spawn 侧 await `prepared.run()`，`Panicked`/`Err` → `on_crash()`
  （登记件落 `error` + `log::error` 留痕，**只上报不拉起**）。
- 六个 `impl Service` 适配壳、asset `SPAWNED` 静态表、
  `agent_factory` 注入缝（cfg(test) 可检视会话）随签名换代改写：测试
  构建直起可检视 actor，登记表按 root 隔离语义保留。
- `service_core::Payload` 依赖改 `contracts::Payload`（workspace 契约
  单点改 import）。

**D3 · 运行时归宿：LayerRuntime 语义原样迁主 crate。**
`src/actor_runtime.rs`（新，主 crate 模块）：1 worker、`thread_name
("service-layer")`、`Drop → shutdown_background()`（真机百万级关窗残留
复盘钉随迁）—— 由主 crate 创建持有，`&Handle` 经 bootstrap 传入六个
`spawn_service`。服务 crate 测试自持 tokio（既有 `vm_runtime()` 等不动）；
插件 D12 ambient-token 故事随插件面消失。

**D4 · 登记件 `ServiceRegistry`（bin 小模块，无 gpui 可无头测）。**
`src/service_registry.rs`：`name → RegistryState { Available, Error }`
两态（`loading/offline` 退役）+ `mark_available/mark_error/snapshot`。
装配：bootstrap 直起成功 → `mark_available`；`on_crash` 回调 →
`mark_error` + 日志（spec `Runtime service registry` / `Supervisor-only
recovery` 的 MODIFIED 面）。**无状态事件投递通道**（spec REMOVED）——
消费 = debug 可见时读快照（D6）。删除仅从 `error`（spec 场景钉测试
覆盖）。

**D5 · vml 消亡再归位表（逐件定落点）。**

| vml 件 | 归宿 |
|---|---|
| `ViewModelRoot`/`bootstrap`/`InboundBatch`/`drain` | `ServiceLayer` 重写：直起 + 域 spawn + PushPort 注册 + registry 装配；无 listener/pump/dispatch |
| `types.rs` 门面 | 死 —— 主 crate 直连服务 crate（D2 六服务禁令退役，merge 终局注记授权；`view_model_layer::types::x::y` → 对应服务 crate 前缀替换，`rg` 收口） |
| `domains/tabs.rs`（TabsVM） | `src/tabs_vm.rs`（真身已在 `TerminalApp.tabs`，类型随消费方走） |
| `domains/theme_pref.rs` | `src/theme_preference.rs`（既有文件同居） |
| `domains/bus_health.rs` | `src/service_layer/bus_health.rs`（换血见 D6） |
| `project.rs`（Module/Project 注册胶） | `src/project_model/`（消费方同居；asset crate 直连） |
| `sink.rs`（SinkRef） | `agent_service::pairing::SinkRef`（纯薄壳：spawn + 不透明柄语义原样，kameo 面本就在该 crate） |
| `push_notice`/`Notice` | `src/shell/` helper（merge 注记：共享小件沉淀 shell，不复活"层"） |
| `WatchLedger`/`SessionsClosePort`/`CtrlOp` re-export | `ServiceLayer`（transport 事实与 typed 清场口随装配走）；`CtrlOp` 改直取 `agent_service::contract` |
| `bootstrap_tests` | 死（重写为直起/registry 新钉） |

**D6 · BusHealth 换血 + 唤醒面收缩。**
- `sample_bus(pending, backlog, states)` → `sample_states(&registry)`：
  `pending/listener_backlog` 字段与两行文删除（spec debug-console
  MODIFIED 授权）；`states` 真源改 registry 快照；`actor_counts`/
  env 拍（threads/dropped/sessions）**同门可见时回灌**（apply 修订：
  spec debug-console MODIFIED 的 "Values SHALL be sampled only while
  the section is visible" 为全称约束 —— 原 D6 "actor_counts 不动" 与
  之冲突，以 spec 为准；两拍一并迁 threads section 可见门）。
- 采样时机：泵死 → 归 threads section **可见时**路径（与 `sample_env`
  同门同脏门；states 变化仅 crash，可见时读足够）。
- `poll_sessions`（50ms 循环保留 —— sessions 版本门 + 会话轮询仍需
  拍）收缩为：各域 VM **效果取件**（原 dispatch 每拍必取的 typed 效果，
  改 service_layer 直取各域 handle）+ sessions 版本门 notify ——
  envelope 入站/notice 回灌臂删除；失败 notice 走既有 typed 调用点直写
  （`with_bus_health_mut` 路径已存在）。
- `STATE_CHANGE` 三消费者全死：`root.states`（→registry）、agent 换绑
  （**无重建路径**，typed Watch 注册即推已覆盖）、调试翻转测试（机制
  测试随机制删）。

**D7 · 调用点改道与 import 面。**
- 主 crate ≈30 文件的 `view_model_layer::` 前缀 → 服务 crate/本地模块
  纯前缀替换（`types::solution::view` → `workspace_service::view` 等，
  与 workspace-view-crate-move 的门面通道同形反向）。
- `ask_core`/`CorePing/CorePong`/`core.fake` 注册/装载、`has_service/
  instance_count/disable/retry` 观测与操作面全删（生产零调用方核实）。
- debug threads section 六行文 → 四行文（`pending=`/`listener积压=` 行
  删；行文变化为 spec 授权驱动缝，记 5.1 例外）。

**D8 · 测试面处置（三类分账）。**
1. **随机制死（删除）**：service-manager 全部（flow_tests/supervisor/
   catalog/instance/router/loader/example_plugin 集成）、service-core
   echo/fingerprint 测试、vml `bootstrap_tests`、service_layer 的
   catalog/states 翻转/ROUTE_ERROR 注入/`ask_core` 死信测试。
2. **期望值零改写（域面）**：六服务/VM/debug threads 主体/面板等域测试
   —— 仅 import 前缀与构造缝适配。
3. **新钉**：直起六服务 → registry 全 `available`；spawn 失败/模拟崩溃 →
   `error` 且日志留痕、无自动重起；删除仅从 `error`；BusHealth 采样源 =
   registry（无 pending/backlog 行）；`shutdown_background` 钉随迁；
   log_guards 既有 4 钉不动。
- 驱动缝/删除/行文变化逐条记 tasks.md 5.1 例外清单（±assert 对照）。

**D9 · 落地序（依赖方向：词汇 → 直起 → 装配 → 删除）。**
1. 词汇归位：`Payload`→contracts、`bootstrap_warn`→logging（先动两叶，
   全仓照常编译）。
2. 六服务直起面（D2 签名 + 适配壳删 + SPAWNED 退）——服务 crate 独立
   `cargo check -p` 先行。
3. 主 crate 换代：actor_runtime + ServiceRegistry + bootstrap 重写 +
   门面 import 改道 + 域 VM 归位（D5 表逐件）。
4. 唤醒/效果面收缩 + BusHealth 换血 + debug 行文（D6）。
5. 删五 crate + `contracts::demo` + Cargo.lock 清面；`cargo build`
   零警告收口。
6. 测试三类分账落地 + 全量门禁。

**Risks / Trade-offs**

- [直起时序差异（load→loading→InitOk→available 异步翻转 → 同步
  available）] → 无生产消费者依赖旧事件序（agent PushPort 注册即推、
  workspace `ensure_service` 现查句柄、VM 命令 fail-fast）；翻转测试属
  机制测试（D8-1 删除重写）。
- [依赖重排引发循环/漏改] → 分组落地每组 `cargo check`；门面删除配
  `rg "view_model_layer"` 全仓空门；`rg "service_core|service_manager"`
  空门（除归位后的 logging 注记）。
- [crash 监视换位丢上报] → `on_crash` 回调必达钉（模拟 panic actor →
  registry `error` + log 断言）；"只上报不拉起"语义 spec 场景钉。
- [关窗语义丢失] → LayerRuntime Drop 原样迁 + 既有
  `drop_returns_while_blocking_task_pending` 钉随迁。
- [大删除误伤域面] → 三类分账（D8）+ 每组全量测试；域测试断言
  `git diff ±assert` 对照零改写。
- [log 漏斗断链] → `bootstrap_warn` 迁 logging 自持；log_guards 4 钉
  不动。

## Migration Plan

按 D9 六步推进（每步全绿再进下一步）；回滚 = revert 本 change（无数据/
持久化格式变化）；spec 四 delta 随归档同步（`retire_capabilities: true`
仅 gate `service-routing` 退役路径，其余为 MODIFIED/REMOVED+ADDED 混合，
无冲突 —— asset-service D7 注记同款核对）。

## Open Questions

（无 —— `sink.rs` 落点、registry 形态、采样时机、测试分账均已在 D2-D8
定案；实施中若发现新的消费点只记 5.1 例外，不改方法与任务拆分。）
