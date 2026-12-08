# Proposal: retire-router-vml

## Why

四站迁移（merge-workspace → workspace kameo → agent-sessions kameo →
view 搬 crate）后，六服务数据面已全部 typed（kameo ask/tell/PushPort），
旧 envelope 总线只剩**空转面**：vml bootstrap 仍注册装载七实例、
STATE_CHANGE 经 Router→Listener→泵三跳转发、BusHealth 靠 Router 计数器
采样、core.fake/`ask_core` 只服务死信测试、插件 Envelope 装载链依赖整条
Router+driver+loader。clean-batch 既定清单（proposal 40）："阶段 4 统一
删除 Router/Instances/driver/InboundBatch/dispatch/Listener"；merge design
终局注记（D 节）："vml crate 随阶段 4 消亡（Root/InboundBatch/泵分发死），
R1 执法从 crate 边界退到角色边界"。本票 = 迁移计划收官票。

## What Changes

- **service-manager crate 整体退役（BREAKING，架构级）**：catalog/scanner/
  loader/driver/Supervisor/Router/Listener/Instances/LayerRuntime 全删 ——
  envelope 路由、信箱拉模式、DLL 目录装载、每实例状态机随票蒸发。
- **六服务 + core 直起 kameo**：工厂签名换代
  `fn(ServiceCtx) -> Box<dyn Service>` → 直起函数返回 `ActorRef<_>`
  （有界信箱/PreparedActor/裸 spawn 纪律原样）；宿主持运行时句柄注入；
  六个 `impl Service` 适配壳与 envelope 数据面（已退役的 discard 臂）删除。
- **状态登记与 crash 上报另立轻量件**：替代 Supervisor 状态机 + driver
  JoinErr 上报 —— "只上报不拉起、恢复只经显式重起"纪律保留（kameo 裸
  spawn 本就无自动 restart）；GUI debug 的服务状态显示换血到新登记件。
- **vml crate 消亡（BREAKING，架构级）**：
  - `ViewModelRoot`/`bootstrap`/`InboundBatch`/`drain`/泵分发死；
  - `types` 门面退役 —— 主 crate 直连服务 crate（D2 "六服务直连禁令"
    退场，merge 终局注记授权：R1 执法从 crate 边界退**角色边界**）；
  - 域 VM（TabsVM/ThemePrefVM/BusHealthVM）迁主 crate；共享小件
    （16ms watcher、`push_notice`）沉淀 shell helper，不复活"层"；
    `project`/`sink` 各件归位（design 定落点）。
- **BusHealth 换血**：`pending`/`listener_backlog`/`states` 采样源从
  Router 计数器/`root.states` 换新登记件；typed 路 `actor_counts` 既有面
  不动。
- **core.fake / `ask_core` / contracts::demo 退役**：框架自证 ping 面随
  envelope 死；`service-routing` 能力整册退役。
- **插件面退役（BREAKING）**：`example-plugin`/`service-plugin` crate 删除
  （Envelope ingress 依赖整条 Router+driver+loader 装载链）。**插件今后
  不再直挂总线** —— 将来需要插件能力时，另立“插件对外节点”单独 change
  处理（本票不做，Non-Goal）。其 spec 后果随面入 delta：`logging` 的
  插件日志管线要求 REMOVED，五处插件场景经异名改写收窄（apply 期
  发现，见 spec 面）。
- **spec 面**：`service-routing` 整册 REMOVED（能力退役）；
  `service-lifecycle` MODIFIED（目录/装载/指纹/契约身份需求退役，状态
  登记与显式重起语义改写）；`view-model` R1 MODIFIED（bus 专属 → 角色
  边界 + 不透明句柄）；`debug-console` 总线拍 MODIFIED（采样换血）；
  `logging`（插件面退役的连带面：插件日志管线 REMOVED + 五处插件场景
  收窄，apply 期补入）。

## Capabilities

- **Modified Capabilities**：
  - `service-lifecycle`（目录/装载类需求 REMOVED；状态机/事件投递
    改写为新登记件语义）
  - `view-model`（R1 及其 debug 场景改写：crate 边界 → 角色边界）
  - `debug-console`（threads/pipeline 需求中的总线拍采样换血）
  - `logging`（插件日志管线 REMOVED + 五处插件场景异名收窄 —— 插件面
    退役的连带面，apply 期发现补入；另含用户报障的默认档细化：
    `kameo=warn` 滤掉 actor 的 INFO 级 span chatter（`actor.lifecycle`、
    每条消息一行的 `actor.handle_message` —— 用户报障两轮：先 debug 后
    INFO 刷屏），单一权威与 `RUST_LOG` 覆盖口不变）
- **Retired Capabilities**（REMOVED-only，`.openspec.yaml` 置
  `retire_capabilities: true`，asset-service D7 先例）：
  - `service-routing`（envelope/两级寻址/router 持超时/fail-fast 死信/
    参与者对等/mailbox 拉模式 —— 7 需求全退役）
- **New Capabilities**：无（不为过校验发明需求；新登记件的语义并入
  `service-lifecycle` 改写面）。

## Impact

- **删除**：`crates/service-manager`、`crates/service-plugin`、
  `crates/example-plugin`、`crates/view-model-layer` 四 crate；
  `contracts::demo` 模块；service-manager 的 example_plugin 集成测试。
- **service-core 缩身**：`Service`/`ServiceCtx`/`ServiceHandle`/
  envelope 家族（`Envelope`/`Route`/`Corr`/`RouteError`…）随适配器退役；
  存留词汇（`ServiceState` 等）design 定（若归零则 crate 同灭）。
- **六服务 crate**：工厂签名换代 + 适配壳删除；服务本体/VM/typed 契约
  **零行为改动**。
- **主 crate**：`service_layer` 重写（bootstrap 直起 + 无泵无 dispatch）、
  debug 状态面换血、全部 `view_model_layer::` import 改道、
  `disable(core)` 生命周期按钮随面退役。
- **测试**：envelope/路由/生命周期机械面测试随机制删除（逐条记 tasks
  例外清单）；域行为测试期望值零改写；新登记件补钉。
- **无数据/持久化格式变化**；回滚 = revert 本 change。
