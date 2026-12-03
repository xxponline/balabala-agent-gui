# Design

## Context

> 术语基准:本变更新立的四分区(界面区 / 模型区 / 宿主能力 / Service 区)、
> 对齐两型、账本-现场-回边、签身份三件套等词,一律以
> **`Docs/glossary.md`** 为准;该表是跨 change 耐久档,含【已定】/【待定】
> 分区与禁用说法列表。行文不再用"shell"指代 `TerminalApp` 本身。

当前 GUI 与总线的接缝形态(探索阶段实证):

- `src/service_layer.rs`(3,124 行)= 上帝门面:`pump()` 约 20 个 `KIND_*`
  分支的巨型 match,六域"五件套"(实例 id / watch 握手守卫 / 镜像 / corr
  台账 / 回执队列)全部平铺一个 struct;`submit_*` 15 个裸 `&mut` 入口。
- `src/app.rs`(6,436 行,其中 ~5,000 为测试)= `TerminalApp` 约 50 字段,
  `poll_sessions` 一拍内做九类事(镜像同步、attach 编排、关签、notice、
  菜单、主题、焦点…);4 张 dedup 表 + 2 个 Option<Entity> 句柄字段。
- View 越界实证:`src/shell/mod.rs` 三个宿主缝经
  `WeakEntity<TerminalApp> → service_layer.submit_*`;
  `src/solution_overview/mod.rs:278` 渲染时现读 `sessions_view()`;
  `src/solution_config/mod.rs:128` 直读 `tree_view()`。
- 开签链路 5 份手抄:`open_object` / `open_debug_section` /
  settings / log_viewer / solution_config,各自"查表→add/select→显式交焦
  →on_removed 摘表",不变量靠注释人肉同步。
- 硬约束(gpui 租约纪律,现有三处 `cx.defer` 注释是用 panic 换来的教训):
  Entity 单租约;`App::defer` 的 effect 只在最外层 update 收尾 flush;
  面板 `on_removed` 回调内重入 `TerminalApp.update` = double-lease panic。
- 泵节奏(既有行为合同):50ms 主循环 + 输入/控制后 8ms×10 burst,
  "取到帧即停"(design D7 of prior changes)。
- 总线纪律(既有 spec):`service-routing` / `service-lifecycle` 原样,
  各服务 crate 只认 Route,不认消费方身份。

### 追加实证(2026-12-02 探索,逐条经代码/上游源码核对)

早期 Context 的实证有四处不准或不全,后续决策(D5-D8、D18-D24)以本节为准:

1. **宿主缝是 6 条,不是 3 条。** `src/shell/mod.rs` 内以
   `WeakEntity<TerminalApp> → app.service_layer.submit_*` 形态穿透的适配器有
   `AppAssetHost`(57)、`AppMissiveHost`(112)、`AppMissivesDebugHost`
   (150/176/188)、`AppLuaHost`(217/226/236/242)、`AppCppHost`
   (268/277/290/297)、`AppClangdHost`(320/334/348)。原 proposal 只点名
   lua/cpp/clangd 三条。
2. **存在第七处裸总线访问,且不在 `submit_*` 面上。** `src/app.rs:607`
   (commit_open 清场段)直接 `self.service_layer.manager.tell(Envelope::new(
   Route::Service("agent"), listener.address(), KIND_CLOSE, …))`。它没有对应
   的 `submit_*` 方法,**"机械搬家 + 薄壳转发"接不住它**,必须先收敛成 VM 命令
   (见 D24)。
3. **泵有三个驱动者,不是两个。**除 50ms 主循环(`app.rs:1054`)与输入 burst
   (`app.rs:1033`)外,`begin_open` 的轮询循环在 `app.rs:510` 每 5ms 起一次
   `app.service_layer.pump()`(REPLY_TRIES=1000,SUBMIT_TRIES=100)。
4. **`DockArea` 可以枚举现场。**`dock_area.rs:189 pub fn layout(&self,
   placement) -> Option<&PaneTree>` 只要 `&self`;`PaneTree` 是无 window、无
   App 的纯布局代数(`new/insert_panel/remove_panel/move_panel/set_active/
   contains_panel/normalize/root().walk()`),`PanelId` 是 `u64` 值类型
   (`Copy+Eq+Hash+Ord`,`from_u64/as_u64`,上游注释:
   "so the layout algebra can be exercised without an `App`")。
   → **不需要影子表,也不需要自建假面**(D21)。
5. **notify 在同一次更新内按实体去重。**`gpui app.rs:2124 push_effect`:
   `Effect::Notify { emitter }` 若 `pending_notifications.insert` 返回 false 即
   丢弃。→ 拆更多实体对减少 notify 次数零收益(D6/D21)。
6. **`Window::observe` / `Window::defer` 自带我们要的相位语义。**
   `window.rs:2828 observe(…FnMut(Entity<T>, &mut Window, &mut App))` 回调直接
   拿到 window;`window.rs:2818 defer` = `cx.defer` + `handle.update(…).ok()`
   → "同拍收尾 flush"(`app.rs:1440 if pending_updates == 1 { flush_effects() }`)
   与"窗口已毁静默跳过"是库语义。**代价:回调内窗口根被租**(见 D18)。
7. **关签在库里不可拦截。**`tab_group.rs:297` 的 `on_close` 硬接
   `group.close_panel`,`dock_area.rs:1212`
   `TabGroupEvent::ClosePanel{…} => remove_panel_id(…)`;`DockEvent` 只有
   `LayoutChanged | DragDrop`,无否决点;`TabGroupSkin` 是 `pub(crate)`,
   自绘 tab bar 无法委托 → 关签只能走现场回边(D20)。

需求见 `proposal.md - Why`;行为合同见 `specs/view-model-layer/spec.md` 与
`specs/center-tabs/spec.md`。

## Goals / Non-Goals

**Goals:**

- 总线收发资格收窄到 `view-model-layer` 一处;主 crate 代码不再出现
  envelope/Route/Listener 类型。
- 六域五件套 + Workspace/Config/Tabs 状态有唯一宿主(VM),View 只剩
  render + 命令转发。
- 界面侧只保留一种机制:**对齐 (alignment)**——读模型状态、读现场事实、
  算差集、应用差集;不设工单队列(取代早期设想的 effects 工单制,见 D5-D8)。
- 散例 `cx.defer` 不升格为"执行相位",而是各归其位:界面世界变更由
  `Window::observe` 在对齐里做;阻塞式 OS 调用留在翻转点(D16/D22)。
- 中槽开签单点(签族注册表 + SlotLedger + TabSurface),
  `property_detail_manager` 化石名与 `static HANDLERS` 一并清除。
- 域逻辑测试无头化(不开窗、不经 gpui),主 crate 只留壳层冒烟。

**Non-Goals:**

- 不改任何服务 crate 的契约、kind 族、载荷形状(VM 是既有总线的新参与
  者,不是新服务语义)。
- 不改用户可见行为(VM 生命周期的"签关状态续存"是把既有隐式行为显式
  定案,不是新交互)。
- **不实现工作区切换入口**:生产中 `begin_open` 唯一调用点是 Launcher
  交棒(app.rs:319),`commit_open` 的切换清场分支在首开时恒不成立;
  切换是既有测试缝而非用户场景,其重置语义按 D13 裁示留给后续 change。
- 不做可写编辑器/保存(仍是 read-only viewer,spec 未动)。
- 不改泵节奏与线程模型(仍是主线程拉模式,无回调、无第二运行时)。
- 不重排 dock 布局引擎(`dock-layout` 能力原样)。

## Decisions

### D1  crate 布局:`crates/view-model-layer`

新 crate 命名与既有 `-service` 后缀**刻意划清**:本仓 `*-service` 指
实现 `Service` trait、由 `service-manager` Catalog 装载、受
`service-lifecycle` 状态机管辖的总线服务;VM 层不属该类——它是 **host 侧
参与者**(自建 listener、自 pump、不由 manager 装载),`service-lifecycle`
的需求一条都不落在它身上。取 `view-model-layer` 与能力名
`specs/view-model-layer` 一对一,crate ↔ 能力延续既有形状
(lua-language-service ↔ lua-language-service)。内容:

```
view-model-layer/
├─ transport    (ServiceManager + Listener + pump→KIND 分发,原 ServiceLayer 的骨架)
├─ root         (ViewModelRoot:持有全部域 VM + 50ms/burst 泵入口)
├─ domains/     (sessions / solution / asset / lua / cpp / missive
│                / workspace / config / bus_health — 各自五件套 + 命令方法 + 镜像字段)
├─ tabs.rs      (Slot / TabKind / TabKey / SlotLedger — 纯数据,零 gpui)
└─ align.rs     (plan(members, &tree) -> Vec<TabEdit> — 纯函数;apply 在 shell)
```

注:**无 `effects.rs`** —— 早期设想的工单枚举随 D5 的裁示取消而不存在;
`TabEdit` 是对齐每轮重算的差集,不是入队的动作。

VM 为纯 Rust 状态机:**本 crate 零 gpui 依赖**——镜像可克隆可比较,
无头测试直接喂 envelope 驱动 `pump_once()`。替代方案(VM 直接建成
`Entity<SessionVM>` 等 gpui 实体进本 crate):被否——会把 gpui 拖进域
测试面,且域逻辑的可测性退化回"必须开 app"。

### D2  依赖清零:总线类型在主 crate 编译期不可达

`ViewModelRoot::bootstrap(plugins_dir)`(原 `ServiceLayer::bootstrap` 的
扫描/注册契约/装载 core.fake+六服务/建 listener/订阅状态)全留在
view-model-layer,主 crate 只在 `TerminalApp::new` 调一次工厂。

**主 crate Cargo.toml 删除 `kameo` / `service-manager` / 六个服务 crate
的直接依赖**,只留 `view-model-layer` + `gpui-kit` + `pi-shell-rs`
(终端组件与数据面豁免需要)。配套两点:

- VM crate 出 `types` 模块 re-export 契约类型(`AssetKind`、各快照、
  `Corr` 等),消费方一律 `view_model_layer::types::_` —— 契约形状
  变更时主 crate 有单一适配点;
- sink 起停包成 `root.spawn_sink(session) -> SinkRef`(内部转
  `agent_service::pairing::{spawn_sink, TerminalSink}`),`SinkRef` 是
  不透明 newtype:`components`/`sinks` 两张表在 shell 持有它、drop 它,
  但**摸不到 kameo 类型**。

替代一(保留依赖 + 注释圈禁 + grep 审计):grep 纪律会被绕过,编译期
不会;本 change 的核心承诺就是"谁能碰总线"可审计,不该停在自觉。
替代二(只删 kameo/service-manager,契约类型仍直连服务 crate):
"主 crate 依赖六个服务 crate"的既有形状不变,服务契约演进时仍要全仓改
import。用户裁定取最严:编译期清零。

实施注记(4.5 落地, 2026-12-03):`types` 门面形态定为**子模块 glob 镜像**
(`types::agent` = `pub use agent_service::*` 等六块 + 总线词汇平铺)——
主 crate 改写退化为纯前缀替换 (19 文件), 深路径 (`::contract::…`)
原样可用, 零逐件清单维护;cpp 的 `test_support` 桩经 VM 的
`test-support` feature 由主包 dev-dependencies 点亮 (生产不沾)。
SinkRef 落地时把 `submit_control` 一并下沉 root (attach 载荷需内藏
actor 柄), ServiceLayer 留转发薄口;`tests/embed_terminal_sink.rs`
的"GUI 能命名 TerminalSink"探针随能力迁移作废, 改在 VM 层钉
`SinkRef: Send+Sync+'static` (门面 tests/sink_send.rs)。

实证依据:主 crate 的 `kameo::` 仅 1 处(app.rs:38 的 `ActorRef` 字段
类型),`service_manager::` 非测试代码仅 7 处(app.rs 6 + shell 1),收敛成本低于
预期;`spawn_sink`/`TerminalSink` 本就在 `agent-service::pairing`,包装
层不新增机制。

### D3  单一 listener,KIND 分发(不每 VM 一订阅)

保留 GUI 一个 mailbox:pump drain 后按 `KIND_*` 前缀路由进域 VM 的入站
方法。每 VM 自订阅要动 service-manager 的订阅面,战线无必要地扩大,且
"一条 50ms 泵 + 一个 drain 循环"是既有 D9 拉模式纪律。分发即今天
`pump()` 的 match,搬进 transport 后每臂缩为一行 `vm.on_event(env)`。

**实施修正(2026-12-02,task 1.3 选项 B)——分发按「台账归属」而非
「载荷归属」**:三个臂与域边界不对齐,例外登记如下:

```
控制台账族 (CONTROL / LUA_OP / CPP_OP reply) → sessions.on_event
    载荷可属 lua/cpp, 但配对的台账 pending_ops 归控制面 (这俩 op 走
    submit_control) —— 台账拥有者配对, 故 sessions 会 downcast 邻居载荷
STATE_CHANGE → 留 root (transport 层)
    触碰六域 watch 守卫 + 要 manager.tell 发握手 —— 域 VM 摸不到 transport
ROUTE_ERROR → 留 root (transport 层)
    一个臂横扫五张台账 (pending_ops / sol_ops / config / search / loads)
配置回执先行配对 → 留 root (transport 层)
    载荷形状归 service-config, 配对键在 root.config
```

其余 15 臂(纯镜像写入)按设计逐域一行分发。另:`pump_once` 先
`collect` 再逐件处理——`drain` 的可变借用不跨循环体,域方法调用(整体
借用)才能与 `listener` 字段并存(原代码为此把载荷提取内联,迁移后不再
需要);`events_seen` 合并到循环顶逐件计数(原每臂 `+=1` 的等价)。
返回的 `InboundBatch` 按域归组(含 transport/config 桶),无 effects 字段。

### D4  Entity 包装壳:每域一 Entity,root 单泵

主 crate 为每个域 VM 建薄壳 `Entity<DomainModel>`(内含 D1 的纯 VM),
`TerminalApp` 持有句柄集;面板构造期注入各自句柄。

**所有权(D4a)**:纯 VM 由 **Entity 壳持有**
(`pub struct SessionsModel { vm: view_model_layer::domains::SessionsVM }`,
newtype 字段 pub),即 VM 的宿主是 gpui 实体而非 root。泵一轮的形状
(2026-12-02 修订:去掉 effects 半截,改为"状态翻转即唤醒对齐"):

```
app.update:                                  // 一次更新:纯状态
  batch = root.pump_once()                   // 零 gpui: 按域归组的入站件
  for (domain, items) in batch.batched:
      ent.update(cx, |m, cx| {               // 只更新有件的域
          if m.apply(items).is_changed() { cx.notify(); }   // 翻转才 notify
      });
  // 界面侧: 每个对齐者经 Window::observe(该实体) 在同拍收尾被唤醒
  //         → plan(模型, 现场) → apply(差集)。见 D5/D6。
```

`notify` 在同一次更新内按实体去重(追加实证 5),故高频回执不需要额外合并
机制;`is_changed` 门只为**跨拍**省唤醒(BusHealthVM 这类每拍都采样的域必需,D14)。

**实施修正(2026-12-02, task 1.5 裁示 B)——宿主暂留 root, 状态迁壳并入 4.x**:
上图"状态住 Entity"是终态, 落地时撞两堵墙: ①`ServiceLayer` 的
bootstrap/submit/take/getter 全是**无 cx 同步方法**, 状态进壳则 ~30 个
方法签名 + ~60 个调用点全要穿 cx; ②`service_layer` 的 ~1800 行测试是
**零 gpui 纯测试**(50+ 处 `ServiceLayer::bootstrap(&dir)` 连 App 都没有),
状态进壳即断 —— 等于把 4.1/4.2 的测试搬迁提前到现在。且 task 4.1 验收
文字"`root.pump_once()` + stub 服务驱动 corr 配对"本就假定状态在 root。
故本次落位的是**机制**: 壳类型 + `apply`/`Changed` + 隔离通知测试
(`src/domain_shells.rs`, spec 场景 "An unrelated domain flip does not wake
a domain" 有测试钉); 生产状态仍在 root、`pump_once` 在 root 落地; 状态
迁壳与 cx 改造随 4.x 测试搬迁一并做(那时纯测试本来就要重写)。
spec "实体壳承载其状态" 在 change 归档前(4.x)兑现。

VM crate 全程零 gpui 类型,可无头测(直接对 `SessionsVM` 喂 `apply`);
`apply` 返回 `Changed` 位,壳据此决定是否 notify。
替代一(root 持 `Arc<Mutex<Domain>>`,壳只持共享句柄):gpui 的
`read(cx)` 里拿 std Mutex = 优先级反转与毒化面,否决。
替代二(root 拥有 VM,壳是纯"信号实体"、字段镜像一份):双 owner 必然
漂移,否决。
替代三(root 一个 Entity 全包):任一高频翻转惊动全部 View,且"本域
notify"合同无法表达,否决。

### D5  界面侧只有一种机制:对齐(取代"effects 工单制")

**裁示**:VM 不投递一次性动作;界面侧读模型状态与现场事实,算差集,应用差集。
早期设计的 `Effect` 枚举(14 臂)、`exec_effect` 咽喉、以及为"工单可能扑空"
而引入的 `epoch` 作废位、`AttachOk` 侧表、以及保序/不重放/竞态容忍四条合同,
**整体删除**。

为什么工单是复杂度来源而非必要机制:

- 工单要表达的东西,本来的形状是**状态**。`Effect::MountTerminal{sid,…}` 说的是
  "该会话应当有组件",而"该不该有"本就是 VM 已有字段。一旦进队列,就必须再
  回答"这条还有效吗"(→ epoch)、"扑空了怎么办"(→ 静默跳过)、"两条谁先"
  (→ FIFO)、"重放吗"(→ 不重放)——**四条合同全在为队列本身服务**。
- 差集每次从当前状态重算,上述四问同时消失;而"同拍落地"与"窗口已毁静默
  跳过"由 `Window::observe`/`Window::defer` 免费提供(追加实证 6)。
- 内部证据:本设计自己的 D16(菜单)已选"比对翻转才应用"的派生路径。同一个
  设计对同一问题给出两种机制,是形状错误而非权衡。

对齐的合同(替代旧五条):

- **同拍**:经 `Window::observe` 在该 VM 实体 notify 后的同一次更新收尾运行;
  泵拍尾再兜一次全量对齐(D19),使"偏差活不过一拍"成为系统性质。
- **幂等 / 无记忆**:`align(align(x)) == align(x)`;`plan` SHALL NOT 读跨轮状态
  (记住"上次发到哪儿"会与现场回边形成自激——`LayoutChanged` 每次编辑都发)。
- **差集为空即不动作**:不发 dock 调用、不 notify。这是切断
  `LayoutChanged → align → commit → LayoutChanged` 循环的唯一断点。
- **回边幂等**:现场报告"某签已不在",对账本里不存在的条目 SHALL 静默无事。
- **顺序不是合同**:结构性差集先应用、交焦后做,由对齐函数自身次序保证。

### D6  对齐分两型:收敛型与跟随型

不设"通道分类表";界面事实按维护方式二分,二分本身就是设计判据:

| 型 | 界面事实 | 模型侧状态 | 现场侧真相 | 动作时机 |
|---|---|---|---|---|
| 收敛 | 哪些签在场 | SlotLedger 成员集 | `layout(slot)` 的 `PaneTree` | 差集非空即纠 |
| 收敛 | 终端组件挂载 | SessionsVM attach 判决 | `ConsoleSurface.components` | 同上 |
| 收敛 | sink actor 起停 | 同上 | `ConsoleSurface.sinks` | 同上 |
| 收敛 | 主题应用 | ThemePrefVM.mode | 已应用值(翻转门) | 同上 |
| 收敛 | 换底容器 | SessionsVM 判决 | `console_panel` 位 | 同上 |
| 跟随 | 键盘/IME 焦点 | 本槽 active(回读自树) | `applied_active` 位 | 仅翻转那一次 |
| 跟随 | 致命打开失败 | WorkspaceVM.open_failure | `fresh` 门(已有) | 仅 None→Some |

**为什么焦点必须是跟随型**:若按差集("焦点 ≠ active 面板 → 交回去"),用户在
表单输入框 / 树 / debug 命令行打字时,任何一次无关对齐都会把键盘抢回签面板。
焦点的真值既不在模型也不在 active 位,而在窗口——它只能"跟随变化一次",
不能"持续收敛"。今天 `pending_select`、`copy_enabled` 的纪律都在绕这个坑。

**为什么需要已应用位**:`applied_active` / `fresh` 把差集退化成边沿检测;它们与
`components`/`sinks`、布局树一同构成"现场"一侧,SHALL NOT 进 VM 状态。

原则不变:**只装事实,不装文案**。`save_error`、`notice`、repo 徽标一律是 VM
可读状态(View 走 notify 通道读)。`copy_enabled` 例外留 shell 本地(D16)。

### D7  attach 链:判决与回执全在 VM,挂载由对齐涌现

```
create 成功 ─▶ SessionsVM 记账 ─▶ 该域 apply 内 submit attach ask
           ─▶ 回执进 corr 台账配对(同拍) ─▶ session.attach = Attached{ok}

ConsoleSurface 对齐(observe 该实体,或拍尾兜底):
   for sid in vm.wants_mount():   if !components.contains(sid) {
       get_state 探活 → from_parts 建组件 → 换底 → 交焦(若 active 翻转)
   }
   for sid in components.keys():  if !vm.is_live(sid) { 摘组件 → drop sink → 摘 sinks }
```

- corr 台账、"何时该挂/该摘"、以及 **`AttachOk` 本身**归 SessionsVM(它是回执,
  是状态,不是工单载荷)。早期设想把 `AttachOk`(`contract.rs:102`,内怀
  `ActorRef<RpcActor>` + `CommandSender`)塞进 `Effect::MountTerminal` 会连带
  引入 kameo 类型、毁掉整拍可比性;按对齐模型这个问题不存在。
- `components`/`sinks` 两张表归 **ConsoleSurface**(不是窗口根,理由见 D18)。
- dock 变更、Entity 构造、焦点执行归 shell 区。数据面(帧流)按 spec 豁免直连。

### D8  签族注册表 + SlotLedger:五份抄本归一,且次序归树

**先修正一处早期判断**:四张 dedup 表(`open_tabs`/`debug_tabs`/
`settings_tabs`/`log_viewer_panel` + `sol_config_panel`)分开它们的轴
**不是槽位而是签族**——实测五处全部开在 `DockPlacement::Center`
(`app.rs:878`、`debug/mod.rs`、`settings/mod.rs`、`log_viewer/mod.rs`、
`solution_config/mod.rs`);而 `Right` 早就是多签槽(asset 树 + missives,
`shell/mod.rs:366` "右槽 tab group 的第二签"),只因签是启动期钉死的才没建表。

```rust
// ── VM 侧:纯数据,零 gpui ────────────────────────────
pub enum Slot { Center, Left, Bottom, Right }            // D19:镜像库 DockPlacement

pub enum TabKind {          // 签族 = 身份命名空间 = 权威源标签
    File, DebugSection, ConfigPanel, LogViewer, SolutionForm,
    AssetTree, Missives, Console,
}

pub struct TabKey { kind: TabKind, key: TabKeyBody }  // 不含槽位、不含句柄
pub struct SlotLedger { members: IndexSet<TabKey> }   // 只答"该有哪些"

// ── shell 侧:签族注册表(取代 static HANDLERS)────────────
struct KindMeta {
    kind:   TabKind,
    slot:   Slot,                              // 槽位是签族的属性,不是独立轴
    pinned: bool,                              // 启动期钉死 vs 运行期开合
    claims: fn(&OpenObject) -> bool,           // 纯谓词(今天 claims_rust 即此)
    build:  Builder,                           // (spec, &mut Window, cx) -> 面板
}
```

开签的唯一实现 = **VM 记一笔成员**,别的什么都不做:

```
用户双击 a.rs ─▶ TabsVM.open(File, "a.rs")
      ├─ 已在 members → 无事(去重在此,不靠查找表)
      └─ 未在        → members.insert + notify
             │ Window::observe(该实体)
             ▼
  TabSurface::align(): plan(members, layout(slot)) → 建面板 → 尾插 → active 翻转 → 交焦
```

由此得来三条性质,正是本次要的:

- **位置不在 VM**:VM 不发 `at`,落点由 `slot` + `pinned` + 该 group 尾插决定
  (注册表策略)。因此用户拖拽换位后不会被下一次对齐"改回去"。
- **次序与 active 的真相在 `PaneTree`**,VM 只镜像成员集;"pinned 排前"
  由注册表字段推得,取代今天"console 保 index 0"的注释纪律。
- **摘表是 O(1)**:回边报的是 spec(面板构造时就持有它),不再是
  `open_tabs.retain(|_, id| *id != panel_id)` 的值反扫(`app.rs:902`)。

`OpenHandler::create_panel` 去掉 `Context<TerminalApp>`(不再需要弱引用回跳);
面板 `on_removed` 改投 TabsVM,且必须幂等(D5)。

### D9  服务 crate 宿主缝由 VM 适配器承接(六条,不是三条)

lua/cpp/clangd/asset/missive/missives-debug **六条** `*Host` trait 保留
(服务 crate 零改动 ⇒ trait 不能动),实现从"经 TerminalApp 跳板
service_layer"改为"持 `Entity<DomainModel>` 句柄直读直发"。适配器不是 View
(不 render、无 widget),归入 VM 消费侧;边界纪律按"View 禁总线"执行,
适配器天然合规。

**修正 proposal 措辞**:原文写"三个宿主缝删除",实际要的是 D9 的形状——
trait 保留、实现改接。对齐模型下这些适配器的 `submit_*` 调用退化为"调 VM 命令
方法",与面板走的是同一个入口,不再需要单独归类。

lua/cpp/clangd 的 `LuaHost`/`CppHost`/`ClangdConfigHost` trait 保留,
实现从"经 TerminalApp 跳板 service_layer"改为"持 `Entity<DomainModel>`
句柄直读直发"。适配器不是 View(不 render、无 widget),归入 VM 消费侧,
边界纪律按"View 禁总线"执行,适配器天然合规。服务 crate 零改动。

### D10  命令入口纪律

域 VM 只暴露命令方法(`fn command(&mut self, …) -> CommandAck` 形态),
`ViewModelRoot` 不对主 crate 暴露 transport 的 `&mut` 逃逸口,也 SHALL NOT
暴露 `manager` / `listener` 成员(追加实证 2)。界面侧的审计面因此收窄成
三条:**命令方法**(界面→VM)、**状态读取**(VM→界面)、**对齐入口**
(surface 的 `align`,每个 VM 实体至多一两个订阅者)。
乐观态(如表单 inflight)翻转由命令入口内建 notify。

### D11  命名与目录清理

`src/property_detail_manager/` 拆分退役:handler 注册表 + OpenObject →
并入中槽模块(建议 `src/center/`,editor_panel/md_panel 同迁);开签编排
→ 签族注册表(shell)+ SlotLedger(VM)。能力名 `center-tabs` 已存在,目录随名。

### D12  测试分层迁移

- 域断言(五件套行为、corr 配对、watch 握手、陈旧回执丢弃)→
  view-model-layer 无头测试:`root.pump_once()` + 手写 stub 服务,
  不开窗;
- 壳断言(一步焦点/dock 形态/主题热切/挂载链)→ 主 crate 保留,
  `open_app` 样板一份共享(现 debug/panel_tests 的"本地副本"收敛);
  **但"签序"不再属于壳断言** —— 对齐的假面就是库自己的 `PaneTree`
  (D21),签序/去重/摘账全部下移无头层,主 crate 只留 3~5 条真 dock
  冒烟钉库语义(尾插、单签不画标题栏);
- 测试观测面字段(`asset_register_sends` 等)随五件套迁进各 VM,断言语义
  不变;
- 迁移期允许双轨(app 测试暂经壳读 VM),逐域摘除。

### D13  工作区切换:裁示记录在案,本 change 不实现、不立合同

用户裁示:**未来若出现工作区再入口,切换 = 全量归零** ——
`unload()` 六个实例 → `load()` 重装载 + 签全清(仅留 console)+ VM root
重建。可行性已验:`unload` 是 `service-lifecycle` spec L4 既有行为(停
driver、移出实例表、不 dlclose),且 `unload_releases_contract_slot_for_reload`
测试钉住"卸载后契约槽可再装载",**服务 crate 零改动**即可支撑。

本次不落成 spec 场景的理由:无生产调用路径 ⇒ 无法验收用户可观察行为;
且全量归零必然踩上 `service-lifecycle` 的 fail-fast(loading 期 submit
被拒),由此派生的"重启窗口 UX / boot replay"属独立设计题。

因此本 change 的 spec 只覆盖**与切换无关**的生命周期合同(签关闭不毁
VM 状态、在途回执不丢);`TabKind` 的族设计保留"作用域"扩展位,后续
change 落切换入口时按本裁示补齐 reset 编排与重启窗口策略。

### D14  总线自省数据经 BusHealthVM,边界零例外

debug 的 pipeline 段今天直读 transport:
`src/debug/threads_pipeline.rs:77-78` 取 `manager.pending_count()` 与
`listener.len()`。本 change 立 **BusHealthVM**:每拍泵顺带采样
`{pending, listener_backlog, states: HashMap<InstanceId, ServiceState>}`
成 VM 状态,debug 面板与其他 View 同规——只读注入的 VM 句柄。

理由:采样成本 O(1)(两个 lock + 一张表),换来"View 不得触达总线"
这条边界**不需要任何豁免条款**;而豁免一旦为 debug 开了口,它就会爬进
release 面板。附带收益:`threads_pipeline` 现有的
`#[cfg(test)] static OVERRIDE` 注入缝可以退役,改由无头喂 root 驱动,
与该文件的测试分层(D12)一并解决。`debug-console` 能力的需求文本
(OS 真值、本地深度)不变,故不出 delta。

**追加(2026-12-02)**:notify 去重只在同一次更新内生效,**跨拍不去重**。
BusHealthVM 每拍值都在抖,若不设脏门就会每拍唤醒 debug 面板——所以
**脏门(采样值未变则不 notify)对 BusHealthVM 是必需,不是优化**。

### D15  workspace 状态族整体归 WorkspaceVM,壳不留字段

`TerminalApp.workspace`(72 个使用点)与 `load_epoch` / `open_failure` /
`save_error` 同属"工作区打开生命周期",四者整体迁入 **WorkspaceVM**:
epoch 竞态守卫、打开失败记录、持久化红条状态全部成为 VM 状态
与命令(历史列表也是,但**写盘不是** —— 见下修正 2)。shell 侧
**不保留 `workspace` 字段,也不保留只读转发方法**——
消费方(solution_overview / project_model / shell 宿主缝 / debug)改读注入
的 WorkspaceVM 句柄。

理由:留字段(D15-c)等于承认"壳可以拥有域事实",刚立的边界当场破;
留转发方法(D15-b)三个月后必然被当字段用。`workspace-management` 能力的
五条需求行为不变,故**不出 spec delta**;测试侧以既有
`inject_test_workspace`(app.rs:1459)为唯一注入缝改写,避免 72 处各写
一套构造。

**修正(2026-12-02)**:原排期理由"与 effects 同期,因 `RunWorkspaceOpen`
effect 正是该族的出栈动作"随工单机制删除而失效。新落点:本族迁移与
TabSurface 对齐同期(迁移第 3 段);而 `load_epoch` 的**计数本身住在
WorkspaceVM**(`fn begin_attempt(&mut self) -> LoadEpoch`),shell 只拿
返回值喂后台 task 与回灌口——否则 D15"壳零字段"与 D23"begin_open 起 epoch"
自相矛盾。

**修正 2(2026-12-02,D25)**:`History::load_at` / `save_at`(app.rs:620/622)
是磁盘 IO,按 D25 不得进 VM:WorkspaceVM 只持 history 列表(整合数据 ✓),
读写走宿主能力,结果以参数回灌。`save_error` 红条仍归 VM(它是状态),
但它的成因(写盘失败)是宿主回灌的参数。

### D16  菜单是派生 View,`copy_enabled` 留 shell 本地

- `theme_preference`(偏好实体 + 文件镜像 + 系统外观订阅)→ **ThemePrefVM**;
  `set_theme_mode` / `on_system_appearance_changed` 的判决入 VM,
  主题应用是**收敛型对齐**(D6):比对已应用值,不等则 apply。
- `copy_enabled` **留在 shell 本地一位**:它的真值是 `GPUIAgentTerminal`
  的窗口选区,属 D7 豁免区,VM 既看不到也不该看(为它补一条选区上报回边
  = 给帧数据面开反向通道,且 Copy 灰显要跨 50ms 泵慢一拍)。
- **菜单重建不是界面工单**:`menu::build(copy_enabled, theme, registry)`
  本就是纯函数,沿用今天 `render` 内"比对翻转才 `set_menus` +
  `AppMenuBar::reload`"(app.rs:1370、design D3 of app-menu-bar)的派生
  路径,归入"View 读状态"一侧。

替代(保留 `RebuildMenus` effect):选区翻转 VM 无从得知,只能由 shell 自造
工单给自己——工单制出现第二种作者,概念污染。替代二(选区进 VM):
一致性最高,代价是逐事件回边,属净损失。
`app-menu-bar` 需求文本(Copy 灰显只看选区、View>Theme 三选一)不变,
故不出 delta。

**修正(2026-12-02,D25)**:"ThemePrefVM 持偏好实体 + **文件镜像** +
系统外观订阅"越界了:`theme_preference::load_at` / `save_at`
(app.rs:269/431)是磁盘 IO。按 D25:**VM 只持 `mode` 与判决**;
读写归宿主能力,启动时 shell 读完以参数灌入,存失败以参数回灌成状态。

### D17  Launcher 不建 VM,磁盘行为抽成纯函数模块

Launcher **先于总线存在**:`main.rs` 只开 Launcher 窗口,
`ServiceLayer::bootstrap` 发生在 `TerminalApp::new` 内 —— VM root 那时
还不存在。它零 `service_layer` 引用(不碰总线),但体内有三处磁盘副作用:
`History::load_at`(new)、`seed_history`/legacy marker(mod.rs:228)、
`on_create_decision` 写工作区标识。

裁定:**不建 LauncherVM**,把上述磁盘调用抽到 `launcher::model` 纯函数
模块(无头可测),`LauncherView` 只剩 rfd 胶水 + 渲染。

理由:为一个"生一次、交棒即死、无总线下属"的门去立 VM,必须给
`view-model-layer` 能力补一条"VM 不必挂总线"的例外,等于让原则为特例
让路;而 View 越界的实质(在渲染体里做 I/O)由纯函数抽取直接消除。
`launcher` 能力的既有需求(Launcher 先于任何工作区出现、legacy 只读)
行为不变,不出 delta。

替代一(建 LauncherVM):原则字面最整齐,代价是能力定义扩边界,否决。
替代二(完全不动):残留三处 View 体内 I/O 与新纪律相冲,否决。

**追加(2026-12-02)——分区的定名**:本设计里的 **shell 是一个"区"而不是
一个结构体**:凡能持 gpui 句柄、能改变界面世界的逻辑均属之。区分轴**不是
线程**(VM 与 shell 同主线程同节拍,Non-Goals 已钉),而是句柄资格。

```
shell 区  = 窗口根 TerminalApp + 各 TabSurface + ConsoleSurface + 面板视图
          + 菜单 + 终端组件 + 豁免两表 + 主题 apply + OS 出口
模型区    = ViewModelRoot 与十二个域 VM 实体(零 gpui,同线程)
产房门    = Launcher(先于 shell 与总线存在,交棒即亡;既不属区也不建 VM)
```

实测 OS 出口共 6 处:`launcher/mod.rs:106/127/277`、`app.rs:1357`
(surface_fatal)、`solution_config/mod.rs:226`——**无一处生产者在 VM 里**,
这是 D5 能整体删除工单队列的实证依据。另:术语上建议不用"shell"指代
`TerminalApp` 本身;`src/shell/` 目录名与上游 crate `pi-shell-rs`(终端组件
来源,豁免区两张表持的就是它的句柄)叠名,易误读。

### D18  装配拓扑:窗口根不持被对齐的状态

依据追加实证 6:`Window::observe` 的实现是
`window_handle.update(cx, |_, window, cx| …)`——**回调运行时窗口根被租,而根
本身不递给回调**。因此在 align 里 `terminal_app.update(cx, …)` 等于
double-lease panic(与本文件 Context 里"面板 on_removed 内重入 TerminalApp"
同形,只是踩雷位置换到新代码)。由此得硬约束:**凡对齐要读写的现场表,一律
不得住在窗口根。**

```
TerminalApp(窗口根) : 只剩 Render + 注入句柄 + Subscription 持有
ViewModelRoot         : 由 TerminalApp 持有(= 今天的 service_layer 字段位)
dock_area             : 由根持有,由各 TabSurface 克隆句柄操作
components / sinks    : **迁 ConsoleSurface**(接 D7)
spec → 现场            : 不另存——直读 layout(slot) 的 PaneTree(实证 4)
```

替代一(两表留根,align 只在泵拍尾跑):可行但放弃事件驱动——用户双击开签
要等最多 50ms 才出签,违反"用户可见行为不变"(Non-Goals)。否决。
替代二(引入独立 `Entity<Workbench>` 持 root 与全部域句柄):最干净,但
app.rs 有 ~5,000 行测试,同时改两件手术会让第三段 diff 不可 review。
→ **列入后续 change**,本次只把"被对齐的状态不在根"这条约束落实。

### D19  槽位枚举镜像库;每槽一个 TabSurface

`enum Slot { Center, Left, Bottom, Right }` —— **四值直接镜像库的
`DockPlacement`**(gpui-base `state.rs:161`,带 `#[serde(rename)]`),
`From<Slot> for DockPlacement` 一对一(不把库类型拖进 VM crate)。
当前无 `KindMeta` 指向 `Bottom`,即实用三格;将来开底槽 = 注册表加一行,
**不改枚举**。

构建期由枚举产出该建几个 surface、每格钉哪些 pinned 签;VM 侧按同一个
枚举分区账本(`SlotLedger` per slot)。

**TabsVM 仍是一个实体**(三格共享"签"这个业务概念及其跨槽不变量:
同一 `TabKey` 不得在不同槽重复、pinned 排前、去重语义)。因此三个
TabSurface 都订阅它;无关那格的唤醒会重算一一次差集,但**差集为空即零
动作**(D5)——代价是 O(3) 的纯计算,换来不变量单点。center-tabs delta
里对应场景已按此改写为"其它槽位不产生任何界面调用"。

泵拍尾固定兜一次全量对齐。目的不是补拖漏,而是把"偏差自消"变成系统性质:
将来某处忘了 notify、或回边被门控挡住,最多 50ms 自愈——而"账本与屏幕长期
不一致"正是本 change 立项要火灭的那类 bug。

**反转(2026-12-02,取代早期登记的"将来换 interned id")**:库对
`DockEvent::LayoutChanged` 的注释是 "Subscribe to persist it",而它自己
把槽位身份做成了 **serde 字符串**("center"/"left"/"bottom"/"right")。
→ 真到布局持久化那天,需要的是**可序列化的稳定名字**,而 interned id
每运一次就变、写盘即废。**`enum Slot` 是正解,不是债**。
同理 `TabKind`(&'static str,可落盘)/ `TabKey`(运行时数据,进自定义
`PanelState`)的分形也不是我们发明的——库的 `PanelSource` 就要求
`fn panel_name(&self, id: PanelId) -> &'static str` + `fn dump(id) ->
PanelState`(仓内已有实现:`editor_panel.rs` 返 `"viewer"`)。

### D20  关签与选签:账本唯一在 VM,现场回边只有一条

库侧事实(实证 7):`TabGroupSkin` 是 `pub(crate)` 不可委托,`on_close` 硬接
`group.close_panel`,`DockEvent` 无否决点 → 自绘 tab bar 要接 over 皮肤的全部
交互(数百行 + 跟上游版本)。因此采**双向对齐 + 单条回边**:

```
正向(VM→界面):业务从账本摘条目 → align 差集 → dock.remove_panel
                  ⇒ "从业务层改变视图层"成为一等公民(表单自关、投影脱落)
回边(界面→VM):订阅一次 DockEvent::LayoutChanged → 重读 layout(slot) 的 tree
                  → 与 members 对差 → 回写 VM
                  ⇒ 用户点 X / 点签 / 拖拽换位 / zoom 四个事件一条边覆盖
```

两条必写纪律:**回边幂等**(正向 remove 会触发 on_removed → 再写 VM,不幂等
即递归);**VM 不持次序与 active**(它们回读自 tree,见 D8/D19)。早期设想的
"工单扑空自正"场景不再存在——没有工单可扑,故 center-tabs delta 对应场景已重写。

### D21  实体切分判据与测试面

**判据顺序(2026-12-02 修正,取代早期"读者集合不相交"的单一判据)**:

```
① 业务边界    一个 VM = 一组共同演化的不变量(首序判据)
② IO 归属     碰磁盘/进程/对话框的东西不进 VM(D25,硬约束)
③ 读者集合    以上两条打平时才当 tie-breaker
```

第 ③ 条为什么只能当次级考虑:实证 5 说明 notify 在同一次更新内按实体
去重,**拆实体在减少唤醒上几乎买不到东西**;而每多一个实体就多一份注入面
与一条可能跳实体的不变量——那正是本 change 要清算的债。

按此重测六域,三条结论(其中两条反转了上一轮的初判):

```
missive  **不拆**。pending_missive_debug / _debug_seq / _debug_result 记的是
        "书信域一次 op 的在途与回执",与 missive_id / missive_workspace
        同一实例、同一条"未绑定 → NoWorkspace"不变量链。上一轮按
        "右槽面板与 debug 视图读者不相交"提的拆法作废。
lua/cpp  **不拆**。clangd 配置面板读 `cpp_view` 是**同域同一事实的两处消费**
        (面板要看索引 phase 才能定"改完路径要不要重建"),
        对应既有场景 "All panels of a domain see one truth",不是耦合债。
sessions/solution/asset  不拆。一个服务一个业务域,本就是六个。
```

**VM 清单(定案)**:六服务域(Sessions/Solution/Asset/Missive/Lua/Cpp)
+ 五 GUI 域(Workspace/Config/Tabs/ThemePref/BusHealth)= **11 个实体**。
`Bottom` 格无签,不影响实体数。BusHealthVM 必须独立且**带脏门**
(它每拍值都在抖,而去重只吃同拍重复、不吃跨拍——D14 追加)。

### D21b  测试面:plan 纯函数 + 真 `PaneTree` 当假面

对齐劈两截:纯 `plan(members, &tree) -> Vec<TabEdit>`(零 window,无头可断)
+ dumb `apply(&edits, &DockArea, &mut Window, cx)`(只调库的四个公开操作:
`add_panel_view`/`remove_panel`/`move_panel`/`select_panel`)。

关键红利(取代早期"`Effect` 可 derive PartialEq 是无头测试最大红利"的说法,
那随队列一并删):**假面就是库自己的 `PaneTree`**(实证 4:无 window、无 App、
`insert_panel/remove_panel/set_active/walk` 全公开)。因此假面与真面**同一类型**,
不存在漂移。无头断言旳是"对齐后的最终现场"(签序、去重、摘账)而不是中间步骤,
并附带两条性质测试:

```
align(align(x)) == align(x)            // 幂等
plan(members, tree(members)) == []    // 已一致时零动作(切断自激)
```

主 crate 仅留 3~5 条真 dock 冒烟,钉"库语义与假面一致"——尤其
`InsertTarget::Tabs{ix: None}` 的尾插语义,以及 `render_tab_bar` 的
单签 + `title_bar()==false` 不画标题栏分支(`solution_overview/mod.rs:103`
靠它),假面模拟不出来。`SurfaceTarget` 类接口 SHALL 保持小(4 方法,
不做布局/尺寸/拖放),否则反而制造新的漂移面。

### D22  键盘焦点:翻转触发,已应用位归 surface

库的 `select_panel`/`add_panel_view` **不内建交焦**(只有点击 tab 的
`TabGroup::select_tab` 才 `focus_active_panel`,见 `app.rs:887` 注释),所以
程序化开签/选签必须自己交焦。但按差集做会抢走用户在表单/树/命令行里的焦点
(见 D6)。定案:

```
TabSurface { applied_active: Option<TabKey> }      // shell 本地,非 VM 状态
align():  let now = tree 的 active
          if now != applied_active { applied_active = now; 交焦给 now }
```

即**跟随翻转,不跟随差异**。三条既有行为因此自动成立:one-step focus、
Keystrokes follow the active tab、以及 `app.rs:866` 的"右键入口不抢键盘"
(它 select 后 active 翻转,交焦目标就是那个签,不再需要显式特判)。
`pending_select`(D10 钉的回执/投影竞态)留在 SessionsVM,属判决侧。

实施补记(3.4/3.5 接线, 2026-12-03, 三坑当场踩实):

- **基线时机**:`applied_active` 的"首见不交焦"必须在**构造点**采 ——
  挂到首次 align 会把 boot 后第一次真开签的翻转当成基线吞掉(焦点测试
  当场败)。程序化开签另走入口显式 `refocus_active`(one-step focus 同今),
  边沿机制只管用户侧(点签/关签回落)。接线当天实测:右槽基线"asset"
  若在首见时交焦,会把键盘刚从中槽抢回去 —— spec"无关对齐不得抢焦"
  的坑不是假想,是现实。
- **`is_dock_open(Center)` 恒 false**:中槽是根区,不在库的 `docks`
  折叠表里(dock_area.rs:293 只查该表)。回边守卫若按"开且树在"判,
  中槽整条被挡 → 关签永不回写账本。修正:中槽以树在否为准,折叠门
  只适用左/右/底。
- **回边只对账、不交焦** (3.7 场景测试当场逼出的修正): 用户点签/点 X
  的键盘交接库已完成 (`select_tab→focus_active_panel`; `remove_panel`
  有 candidates 焦点兜底), surface 在 `note_layout` 里再交一次即跨槽
  抢焦 —— 右槽"View > Missives"选签把键盘从中间表单输入框抢走, 正是
  spec"无关对齐不得抢焦"的反例。定案: 焦点交还只存在于**本面 align
  的增删臂后**与**开签入口 `refocus_active`** (程序化翻转), 回边臂纯
  对账。`unrelated_align_keeps_form_input_focus` 钉死。
- **`remove_panel` 的 typed 墙**:库签名只吃 `Entity<P: Panel>`(具体
  类型擦除不可逆,库自陈 gpui-component panel.rs:112)。BuiltPanel 在
  类型还在场时捕获**摘除闭包 + 交焦闭包 + notify 闭包**,site 存
  `Rc<dyn Fn>`;交焦必须走 `Arc<dyn PanelView>::focus_handle`(与旧
  `area.panel(id).focus_handle` 逐字同路径)——实体默认 Focusable handle
  不等价,面板普遍覆写为内层视图 handle。

替代(保留 `Effect::Focus{…}` 变体):为了"将来可能想开签但不抢键盘"这一句
假设,保住整套一次性语义。不值得——真到那天,`KindMeta` 加一个
`steals_focus: bool` 就够了,分层不动。

### D23  工作区打开:LoadState 进 **WorkspaceVM**,删掉第三个泵驱动者

实测(追加实证 3 + 清单):`begin_open`(113 行)里除 spawn 外,还有一个
`std::thread::sleep(5ms) × 1000` 的轮询循环在反复驱动 `pump()` 并摸 corr 台账
(`take_load_result(corr)` / `abandon_load(corr)`)。它不是"需要搬家的逻辑",
它是应当被状态机取代的代码——git log 里的 `7f4ce9d`与 `fbb4ac2` 两次
flaky 修复都在它四周。

```
WorkspaceVM { load: LoadState }        // 不是 SolutionVM!
LoadState::Idle | Pending{ corr, deadline: Instant, submit_tries_left }
          | Ready(TreeSnapshot) | Failed(String)

begin_open(path):
  1. epoch = WorkspaceVM.begin_attempt()      // 计数也在 VM
  2. shell 起一个只跑 probe_open 的后台 task   // fs 属宿主能力(D25)
  3. 结果回灌 VM;此后每拍 pump_once 顺带推一格(回执到了就翻转,过线则 abandon)
```

**为何是 WorkspaceVM 而非 SolutionVM**(D25 的边界判据):它的 transport
走 solution-service(`LoadReq` / `SolOpResult`),但它的业务是"打开工作区
走到哪一步",与 `load_epoch` / `open_failure` / `save_error` / `workspace`
必须同拍翻转。**VM 边界不等于服务边界** —— 按 transport 归 SolutionVM 会让
"epoch 与失败记录一致"这条不变量跳实体。

**取墙钟而非拍计数**(用户裁示):`deadline: Instant` 保持 5s 墙钟语义不变,
只是改为每拍比较。理由:proposal 承诺泵节奏与用户可见行为不变,而输入 burst
期泵是 8ms — 若超时按拍计,同一句"未响应"会比今天早到约 6 倍。`Instant` 属 std,
不破零 gpui;无头测试预置一个已过期 `deadline` 即可走超时臂,不必装假时钟。

实施补记(2.8 落地时, 2026-12-03):

- **草图偏差**:不设驻留 `Ready(TreeSnapshot)` —— 快照经 `note_reply`
  一次过交壳喂 `commit_open`,成功即回 Idle;大对象不在 VM 过夜。
- **重试改时间闸**:`Pending.next_try_at += 50ms`(非按拍扣),8ms burst
  期不会提前烧完 `SUBMIT_TRIES`;常量 100 留作"重试烧穿"兜底臂
  (余次 0 且无 corr → 立即点名"不可达",不等满 5s)。
- **死线两段共用**:原实现 submit 5s + 回执 5s 各计,最坏 10s;现自
  进入 Pending 起 5s 一把闸。实测正常路径 <100ms 落定,不可见差异;
  真要 10s 的场景本身就是要放弃的场景。
- **对话框 lease 位移**:超时/服务判死在 `advance_open`(update lease
  内)只记 `TerminalApp.open_fatal`,50ms 主循环与 8ms burst 在
  update 返回后取走执行 `surface_fatal`(D8 合同不破);probe 失败支
  仍在 spawn task 里 lease 外直调,同今。
- **换 attempt 即清账**:`open_now` 返回被覆盖 attempt 的在途 corr,
  壳立刻 `abandon_load` —— 旧实现靠旧 task 自然超时回收,状态机
  化后无残留路径。
- **测试驱动面**:泵是唯一驱动者后,`wait_startup_settled`/两处等待
  助手每轮代泵一次(`poll_sessions`),`two_begin_opens` 等竞态测试
  **断言零改写**;非测试区 `thread::sleep` 随两轮询删除归零。

附带收益:**"切换清场"不再是第五条手抄链路**。换 workspace ⇒ SessionsVM 成员
清空 ⇒ 账本空 ⇒ align 摘签、摘 sink、销组件。今天 `commit_open` 里逐 id
`tell(KIND_CLOSE)` 的手写循环(D24)变成判决的推论。因 D13 本 change 不实现
切换入口,此收益属"构造上成立、验收待后续"。

### D24  依赖清零补步:裸 transport 访问先收敛成命令

实证 2:`app.rs:607` 的 `manager.tell(...)` 无对应 `submit_*` 方法。
若按 tasks 1.2 原计划"五件套机械搬家 + `ServiceLayer` 改薄壳转发"做,
`manager` 字段会并到搬家后仍然留在主 crate,4.4 的"删 Cargo 依赖即编译
失败"门当场红。因此:**1.2 之前必须先把裸 transport 访问收拢成 VM 命令**
(至少:`close_all_sessions()` / `pending_count()` / `listener_len()`,
后两者已由 D14 BusHealthVM 覆盖)。同理 `shell/mod.rs` 的六条缝(D9)均需
覆盖,不能只做 proposal 点名的三条。

**实施期清单（task 1.0 完成时盘点,`grep -rn "service_layer\.\(manager\|listener\)" src`
全命中,交 2.x 逐条销）**：

```
src/debug/threads_pipeline.rs:77-78   生产读 (pending_count/len)     → 5.5 BusHealthVM(原 2.5)
src/app.rs:2118、2912                测试读 (trace_entries 观测)    → 4.x 测试下移
src/service_layer/test_sessions.rs:159 测试 helper                    → 1.2 随域迁走
src/app.rs:610-613 裸 manager.tell      生产写                        → 1.0 已销
                                                (收敛为 close_all_sessions())
```

收敛后生产面零命中（只剩 `threads_pipeline` 两行待 5.5）。

### D25  VM 职责四件、零 IO,以及第四个区「宿主能力」

**定义(用户裁示,本设计的分级基础)**:

```
VM 只做四件事                       VM 不做
──────────────────────────────────────────────────────────
① 沟通 Service(总线往来)          ✗ 文件 / 进程 / 弹框等一切 IO
② 整合数据,供 View 读取          ✗ 复杂计算与领域规则 —— 那是 Service 的事
③ 管理 View 的状态
④ 提供 View 对外操作的接口
```

于是四个区(补 D17 的三区划分,第四区详见 D25):

```
shell 区      持 gpui 句柄,能改界面世界(窗口根 / 三格 TabSurface /
              ConsoleSurface / 面板视图 / 菜单 / 豁免两表)
模型区 VM     上述四件事;零 gpui、零 IO
宿主能力      磁盘 / 进程 / 对话框 / 路径规范化:纯函数或窄接口,
              无 gpui 依赖,无头可测(TempDir 直接喂),由 shell 调用
Service 区    总线另一侧,本次零改动
```

**接口形态:只回灌,不发起**。VM 永不主动调用宿主能力;shell 调 IO,
把结果作为**命令参数**送进 VM(`note_theme_saved(msg)` /
`note_history_entry(path)` / `record_load(outcome)`)。inflight 态由 VM
在命令入口自置(表单今天就是这个形状)。理由:

- 它让"VM 零 IO"成为**grep 可审计**的约束,而不是靠端口设计自觉;
- 与本设计已有的入站形态同构:总线回执回灌、布局变更回灌、宿主结果回灌
  —— **外部事实只有一种进法:作参数进 VM**;
- 无头测试不需要造假端口。

实测需覆盖的生产态 IO:`theme_preference::load_at/save_at`(269/431)、
`History::load_at/save_at`(620/622)、`probe_open → marker_status`(1338)、
`rfd 错误框 + process::exit`(1357/1362)、Launcher 的 marker 与选框、
`solution_config` 的 pick_folder。开端口注入(B)被否:VM 控制流里
就会含 IO 时延与失败面,grep 门失效。"IO 上总线"(C)最贴本原则但要改
服务,撞 Non-Goal —— 记为后续方向。

### D26  `project_model` 切两半

`src/project_model/` 是仓里**已经写对形状**的模块:`mod.rs` 自称"纯数据层
— 不依赖 gpui,可无头单测",有独立能力 spec `project-model`,且已经过
solution-service / asset-service 两次"逻辑迁出、只留数据"的瘦身。它只是
住错了 crate。按 D25 一刀切在两文件之间:

```
project.rs (192 行) → 模型区  Project/Module + from_desc + to_registration
                        (后者自注:"纯字段映射 —— 不读文件、不构造过滤集")
files.rs   (171 行) → 宿主能力 marker_status / create_workspace_files /
                        WorkspaceMarker / MARKER_FILE / SOLUTIONS_FILE
```

~~**白拿的好处**:WorkspaceVM 可直接持 `Option<Project>` 而不是
`Option<Workspace>`~~ —— **实施期证伪(2.10)**:`Workspace`(path +
两组折叠态)是"打开生命周期"的载体,`Project`(name/root/modules/
is_git)是 solution 树的瞬态元素(app.rs 里只活到 `to_registration`
为止,从不落地成状态) —— 两者不是同一个槽位,`WorkspaceVM` 不换持,
`project.rs` 迁移的真实收益只是"模型区住户 +1、re-export 缝零改点"。
分两批(2.6/2.10)做也并未多改一次:2.6 动的是 `Workspace`,`project.rs`
全程无人跨引用改路径(`Project` 消费面只有 app.rs:736 与两条测试)。

**顺带发现第三类越界**(不是"View 碰总线",而是"判决里混了 IO"):

```rust
// app.rs:694  worktree_delete_blocked(delete-worktree 会话前置门, D3 路线 A)
let canon = |p| std::fs::canonicalize(p).unwrap_or_else(|_| p.to_path_buf());
```

按 D25,VM 不得做 IO,而这本该是 Service 的活(路径归属是领域规则)但
"服务 crate 零改动"是 Non-Goal。处置:shell 侧宿主函数先规范化,再把
规范后的路径作为命令参数交给 SolutionVM,判决本体退化为纯路径比较。
**不开"这算输入归一化不算 IO"的白名单** —— 一旦开了,下一个特例永远存在。

### D27  零 IO 门的测试例外面:fixture 住 `*_tests.rs`

实施期发现(选项 2 全量体检, 2026-12-02):冒烟测试需要真实存在的
`scan_dir`(`ServiceManager::new` 走 `std::fs::read_dir`,目录缺失 =
`UnreadableDir` = bootstrap 直接 Err),故 `temp_scan()` 里有
`create_dir_all` + `process::id`。这是**调用方**的 fixture,不是 VM 逻辑 ——
外部事实以命令参数进 VM 这条原则未被破坏(参数由测试代码备好)。

处置(二选一时取前者,后者会逼出 fake manager 这种第二套装载面):
- 测试模块从 `lib.rs` 内联 `mod tests` 提为独立文件
  `crates/view-model-layer/src/bootstrap_tests.rs`(`#[cfg(test)] mod
  bootstrap_tests;`),命名跟主 crate 既有惯例(`*_tests.rs`,如
  `service_layer/test_sessions.rs`、`settings/panel_tests.rs`);
- 门命令改为**排除测试文件**,而不是放过 IO:

```sh
grep -rn "std::fs::\|rfd::\|process::" crates/view-model-layer/src \
  --include=*.rs | grep -v "_tests.rs"      # 期望零命中
```

**不开 `#[cfg(test)]` 行级豁免** —— grep 读不懂作用域,行级判断会退化成
"人眼审";文件级例外能被命令本身表达,且新写测试想偷 IO 就得改名越门,
改名在 review 里显眼。日后若测试增多,统一进 `tests/` 目录(该目录本就在
门路径之外),`src/` 下保持生产码纯净。

### D28  "零 gpui"门的落地口径:直接依赖零命中,不是传递闭包

选项 2 体检(2026-12-02)实测:`cargo tree -p view-model-layer` 里
**gpui-kit 经服务侧 crate 传递流入**(`agent-service` /
`asset-service` / `cpp-language-service` / `lua-language-service` /
`missive-service` 均直接依赖 gpui-kit —— 它们是自带渲染层的服务,
见 `crates/agent-service/Cargo.toml:8` 注释"gpui-kit 为 AgentTerminal
渲染层预置")。

判定:这**不算**违反 spec"域 view-model SHALL 是不含任何 gpui 类型的
纯状态机,可不开窗口驱动与断言" —— spec 的判据是**类型面 + 可无头驱动**,
不是依赖图闭包。三条可执行门:

```sh
grep -n "^gpui\|gpui-kit\|gpui" crates/view-model-layer/Cargo.toml \
  | grep -v "^9:\|^10:\|^#"                 # 声明面零命中
grep -rnw "Entity\|Context\|Window\|AsyncApp\|TestAppContext" \
  crates/view-model-layer/src --include=*.rs | grep -v "_tests.rs" \
  | grep -v ":[0-9]*: *//"                  # 类型面零命中(注释面提及不算)
cargo test -p view-model-layer              # 无头可驱动(已绿)
```

不在本 change 切传递链:"服务 crate 零改动"是 Non-Goal,把 gpui 从
服务 crate 剔出去(契约与渲染分 crate)是另一场变革,已挂
`Docs/glossary.md`【待定】同批候选。副作用需盯:gpui 在图里 = 编译期变重
且**测试里碰 gpui 类型不会报错**,故类型面那条 grep 是硬门不可省。

### D29  5.x 施工图:域 VM 直接当 `Entity`,pump 拆成 drain/dispatch 两段

5.1–5.5 是同一堵墙(spec "每个域 SHALL 有一个薄 gpui 实体壳承载其状态"
+ "无关域翻转不得唤醒"):**六域状态必须从 `ViewModelRoot` 搬进 6 个
gpui 实体**。体量实测:主 crate 185 处 `service_layer.<域>` 访问点
(workspace 105 / bus_health 37 / asset 11 / sessions 15 / theme_pref 12)、
`src/service_layer.rs` 2360 行含 293 处 `root.` 纯测试引用。

**关键简化(省掉一层壳)**:不需要新写 `XxxShell { vm: XxxVM }` 包装
—— `Entity<T>` 只要求 `T: 'static`,不要求 `Render`。因此
`cx.new(|_| SessionsVM::default())` 直接得到 `Entity<SessionsVM>`,
`Render` 仅视图需要。仓内已有先例:`TerminalApp.tabs:
Entity<view_model_layer::TabsVM>`(3.2 落地)。**照抄该范式即可**。

**pump 重组(这是唯一有设计决策的部分)**——现状 `root.pump_once()`
既内部按台账归属分发、又返回 `InboundBatch`;状态搬走后 root 摸不到
域台账,必须拆两段:

```
① root.drain() -> InboundBatch        // transport 只做三件事:
   - mailbox drain + events_seen 计数
   - STATE_CHANGE 臂: 更新 root.states, 并把"该补发哪个域的握手"
     记进 root.watch(Domain -> bool) —— watch_sent 本就是 transport
     事实(握手时序), 不是域状态, 迁 root 反而更贴 D25 分区
   - 按 KIND 归组: 六域桶照旧; CONTROL/LUA_OP/CPP_OP → sessions 桶
     (台账归属不变); ROUTE_ERROR → transport 桶
② shell.dispatch(batch)                // 在 TerminalApp 里, 有 cx:
   for (entity, bucket) in [...] {
       if bucket.is_empty() { continue }          // ← 无关域零唤醒
       let mut queue = vec![];
       entity.update(cx, |vm, cx| {
           for env in bucket { vm.on_event(&env, &mut queue); }
           cx.notify();                            // ← 本域订阅者才醒
       });
       queue.drain(..).for_each(|n| self.bus_health...);   // notice 回根
   }
   // transport 桶: ROUTE_ERROR 逐域试配对(各域自查自己台账, 非本域
   // corr = no-op), 未命中才落通用 notice; STATE_CHANGE 的补发用
   // root.watch 判据发握手(manager 仍在 root)。
```

**逐域施工顺序**(每域一次提交,`cargo test` 绿再下一个;从
"访问点最少"到"最多",让范式先在小域上定型):

| 序 | 域 | 访问点 | 备注 |
|---|---|---|---|
| 1 | `lua` / `cpp` | 0(仅 root 内) | 纯搬家,先练兵 |
| 2 | `missive` | 0 | 同上 |
| 3 | `solution` | ~10 | `tree_view()` 读口改 `read(cx)` |
| 4 | `asset` | 11 | `asset_view()` 同上 |
| 5 | `sessions` | 15 | 含 `pending_select` / attach 三臂 |
| 6 | `theme_pref` | 12 | 5.2 表单签名对齐 |
| 7 | `workspace` | 105 | 压轴(69 处 `workspace.workspace`) |
| 8 | `bus_health` | 37 | 5.5 压最后: 采样+脏门+threads_pipeline 注入 |

**测试面策略(避免一次性重写 2360 行)**:
- `service_layer.rs` 内的纯测试**保留原样**, 但被测对象从
  `ServiceLayer`(会缩成薄壳)改为**直接构造域 VM** ——
  `let mut vm = SessionsVM::default(); vm.on_event(...)`。这些测试本就
  零 gpui, 搬完反而更纯(对齐 4.1/4.2 已完成的方向)。
- 主 crate 侧测试里 `app.service_layer.<域>.<字段>` → 
  `app.<域>_vm.read(cx).<字段>`; 已有大量测试在 `cx.update(|cx| …)`
  闭包内, cx 唾手可得 —— 实测 185 处里约 8 成在闭包内。
- 保留 `ServiceLayer` 作为**过渡门面**(Deref 转发), 但只转 transport
  成员; 域字段留给新 Entity, 编译器会把遗漏点全部报出来。

**验收门(与 5.x 任务原文一致)**:
```
grep -rn "service_layer\.\(sessions\|solution\|asset\|lua\|cpp\|missive\)"
  src --include=*.rs | grep -v "^\S*test"        → 0
grep -rn "service_layer" src/shell/mod.rs src/solution_overview \
  src/solution_config src/log_viewer src/settings \
  src/property_detail_manager                      → 0(目录已退役)
+ 新增: 连续两拍 bus_health 采样同值 → 观察者只唤醒一次 (5.5 脏门)
+ 既有: embed_* / center-tabs / theme_switch_* 断言零改写全绿
```

**为何单独立此图而不边做边定**:pump 的 drain/dispatch 切线是唯一的
全局决策(watch_sent 归 root、ROUTE_ERROR 广播试配对), 定错了会在
第 7 个域返工; 而定对之后每一步都是机械替换 + 编译器兜底。

## Migration Plan

分四段,每段结束 `cargo test` 全绿(行为合同不变的承诺兑现处):

1. **收敛 + 搭壳搬家**:先把裸 transport 访问收拢成 VM 命令(D24);
   新 crate;五件套 + pump 分支机械迁入(现测试经壳转发,断言不改);
   `src/service_layer.rs` 清空退役。
2. **View 摘总线 + 拓扑重排**:六条宿主缝(D9)重接 VM 句柄;solution_overview /
   solution_config 现读改注入 VM Entity;`components`/`sinks` 迁 ConsoleSurface,
   `workspace` 族迁 WorkspaceVM(D15/D18),`project.rs` 迁 VM /
   `files.rs` 迁宿主能力(D26);LoadState 状态机入 **WorkspaceVM**
   并删除 `begin_open` 轮询循环(D23)。
3. **签与对齐**:签族注册表 + `Slot` 枚举 + `SlotLedger` + `TabSurface`(×3);
   五份开签抄本归一(D8);`Window::observe` 接线 + 拍尾兜底对齐(D19);
   焦点翻转门(D22);property_detail_manager 更名迁出。
4. **收尾**:域测试下移无头化(`PaneTree` 假面 + 真 dock 冒烟,D21);主 crate
   import 面审计(service/kameo 仅剩 bootstrap + 豁免);依赖注释与文档同步。

回滚:纯结构性,服务 crate 与总线 spec 未动,任一段 git revert 即回;
无数据迁移、无 wire 兼容面。

## Risks / Trade-offs

- [app.rs ~5,000 行测试搬迁量大] → 分段迁移 + 双轨过渡(测试暂经壳),
  断言语义逐条保持;先搬有独立观测口的域(missive/lua/cpp)。
- [现场回边自激:`LayoutChanged` 每次编辑都发,我们的 apply 也算一次编辑]
  → 唯一断点是"plan 无记忆 + 差集为空即不动作"(D5)。若 plan 掺入跨轮记忆,
  循环立即成立——实施时先写这条性质测试。
- [窗口根租约:align 回调内摸不到 `TerminalApp`] → 已由 D18 从构造上消除
  (被对齐的状态不在根);保留一条 grep 审计:`src/**` 内 align 函数不得
  出现 `app.update` / `this.update`。
- [`PaneTree` 假面与真 dock 语义不一致] → 假面即库类型,风险低;但
  `InsertTarget::Tabs{ix: None}` 尾插与"单签不画标题栏"两条靠主 crate
  真 dock 冒烟钉住(D21),那几条不可省。
- [对齐放在 render 里会变成每帧 mutation] → 定案放 `Window::observe` +
  拍尾兜底,不放 render(render 必须只读,同 D16 菜单那侧)。
- [焦点抢回导致输入不可用] → D22 边沿触发 + `applied_active`;新增
  "焦点在表单输入框时无关对齐不得抢焦"场景测试。
- [每域一 Entity 的借还样板] → 集中在泵一处,不进 View 代码;薄壳
  newtype 一次写死。
- [VM 层多一跳,极端高频回执的下帧时延] → 回执仍同拍消费;notify 同拍
  去重免费(实证 5);帧流已豁免(D7);无逐键路径变更。
- [gpui-kit 经服务 crate 传递进 VM 依赖图(选项 2 体检发现)] → 直接依赖
  零命中即达标,类型面 + 无头测试两条硬门守;切链需拆服务 crate,超出
  Non-Goal(D28)。
- ["签关状态续存"显式定案可能暴露旧隐式依赖(重开全量重拉)] → 迁移第 2
  段先落 spec 场景测试,行为差异当场可见。
- [Trade-off:VM 纯状态 + Entity 壳 = 双结构样板] → 换来域测试无头化与
  服务 crate 同款"crate 持逻辑,主 crate 只接线"的既有形态一致性。
- [Trade-off:不按"读者不相交"拆实体] → 实体切分只按**业务边界与 IO
  归属**(D21);notify 已由框架同轮去重(实证 5),拆实体在唤醒面上无收益,
  而每多一个实体 = 多一份注入面与一条跳实体不变量。
- [已知 bug:首次挂载的换底会摧毁已开的 viewer 签] → `app.rs:1232` 的
  `set_center(DockLayout::tabs().panel_view(container))` 是**整槽置换**,
  库注释明写 "Whatever was there leaves the dock, so its panels are told
  `on_removed`"。时序:开工作区 → 用户先双击 .rs/.md → 首次 attach 成功
  → 整槽 replaced → viewer 签凭空消失且无提示。对齐模型下回边会让账本
  跟着现实删条目(不再留脏账),但**不修好这个行为**。
  **用户裁示(2026-12-02):本 change 只记录不修** —— 理由是 proposal
  承诺"用户可见行为不变",而修它属于改变可见行为。候选修法登记在案:
  定点替换(摘旧 console 一个签 + 在 index 0 插 container,其余不动),
  或干脆取消"换底"这一步(若 `ConsoleSurface` 从建槽起就已是中槽成员,
  `already_swapped` 分支可能是换代残留 —— 待验)。→ 挂 `Docs/pending-decisions.md`。
- [IO 越界可能藏在"看起来像模型"的模块里] → 实测三处:`project_model::files`、
  `theme_preference::load_at/save_at`、`worktree_delete_blocked` 的
  `canonicalize`(D26)。靠一条 grep 门守住:
  `grep -rn "std::fs::\|rfd::\|process::" crates/view-model-layer/src
  --include=*.rs | grep -v "_tests.rs"` 零命中(测试 fixture 的文件级例外
  与理由见 D27)。

## Open Questions

- **IO 上总线**:`marker_status` / 路径规范化按原则应属 Service(D25),但
  "服务 crate 零改动"是 Non-Goal。后续 change 若开"workspace 服务",
  宿主能力层可整体上提。
- **首次挂载换底的 `already_swapped` 分支是否为换代残留**:`shell/mod.rs`
  注释说"embed group4 起容器直挂中心签",而 `app.rs:1216` 仍保留换底
  分支——两处说法不一致。归入 Risks 那条挂账一并查。
- **`TabKind` 是否需加 `steals_focus` 位**(D22 留的扩展点)。

已裁定并移出:工作区切换语义(→ D13)、总线自省数据归属(→ D14)、
菜单重建与选区位(→ D16)、Launcher(→ D17 / 四分区)、VM 所有权桥(→ D4a)、
**界面侧机制:工单制 → 对齐制(→ D5/D6/D20,本次最大改动)**、
Effect 身份词表(→ 无 token,D18)、装配拓扑(→ D18)、槽位枚举(→ D19)、
测试面(→ D21/D21b)、焦点(→ D22)、打开编排与 LoadState 宿主(→ D23)、
裸 transport 收敛(→ D24)、**VM 职责与四分区(→ D25)**、
`project_model` 切分与 canonicalize 越界(→ D26)、
**SubVM 名单(→ D21:六服务域 + 五 GUI 域 = 11 实体;missive 不拆)**、
**`Console` 归属(→ pinned;`spec: Console is the permanent first center tab`
+ `console_surface.rs:100 closable() = false` 已是定案)**。
