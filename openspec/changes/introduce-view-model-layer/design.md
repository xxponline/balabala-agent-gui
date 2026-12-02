# Design

## Context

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

需求见 `proposal.md - Why`;行为合同见 `specs/view-model-layer/spec.md` 与
`specs/center-tabs/spec.md`。

## Goals / Non-Goals

**Goals:**

- 总线收发资格收窄到 `view-model-layer` 一处;主 crate 代码不再出现
  envelope/Route/Listener 类型。
- 六域五件套 + Workspace/Config/Tabs 状态有唯一宿主(VM),View 只剩
  render + 命令转发。
- 副作用统一为 effects 工单制,一次 `exec_effect` 咽喉,散例 defer 升格为
  架构相位。
- 中槽开签单点(TabsVM + TabSpec),`property_detail_manager` 化石名清除。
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
├─ root         (ViewModelRoot:持有全部域 VM + effects 队列 + 50ms/burst 泵入口)
├─ domains/     (sessions / solution / asset / lua / cpp / missive
│                / workspace / config — 各自五件套 + 命令方法 + 镜像字段)
└─ effects.rs   (Effect 枚举 = VM→界面的一次性动作工单)
```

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

实证依据:主 crate 的 `kameo::` 仅 1 处(app.rs:38 的 `ActorRef` 字段
类型),`service_manager::` 非测试代码仅 7 处(app.rs 6 + shell 1),收敛成本低于
预期;`spawn_sink`/`TerminalSink` 本就在 `agent-service::pairing`,包装
层不新增机制。

### D3  单一 listener,KIND 分发(不每 VM 一订阅)

保留 GUI 一个 mailbox:pump drain 后按 `KIND_*` 前缀路由进域 VM 的入站
方法。每 VM 自订阅要动 service-manager 的订阅面,战线无必要地扩大,且
"一条 50ms 泵 + 一个 drain 循环"是既有 D9 拉模式纪律。分发即今天
`pump()` 的 match,搬进 transport 后每臂缩为一行 `vm.on_event(env)`。

### D4  Entity 包装壳:每域一 Entity,root 单泵

主 crate 为每个域 VM 建薄壳 `Entity<DomainModel>`(内含 D1 的纯 VM),
`TerminalApp` 持有句柄集;面板构造期注入各自句柄。

**所有权(D4a,未定分支见 D4b)**:纯 VM 由 **Entity 壳持有**
(`pub struct SessionsModel { vm: view_model_layer::domains::SessionsVM }`,
newtype 字段 pub),即 VM 的宿主是 gpui 实体而非 root。泵一轮的形状:

```
app.update:
  batch = root.pump_once()      // 零 gpui: 返回 {按域归组的入站件, effects}
  for (domain, items) in batch.delivered:
      ent.update(cx, |m, cx| { m.apply(items); cx.notify() })   // 只 notify 有件的域
  shell.exec_all(batch.effects) // 相位 A 入队, defer 落地(D5)
```

VM crate 全程零 gpui 类型,可无头测(直接对 `SessionsVM` 喂 `apply`);
`apply` 返回 `Changed` 位,壳据此决定是否 notify。
替代一(root 持 `Arc<Mutex<Domain>>`,壳只持共享句柄):gpui 的
`read(cx)` 里拿 std Mutex = 优先级反转与毒化面,否决。
替代二(root 拥有 VM,壳是纯"信号实体"、字段镜像一份):双 owner 必然
漂移,否决。
替代三(root 一个 Entity 全包):任一高频翻转惊动全部 View,且"本域
notify"合同无法表达,否决。

### D5  effects 执行:两段式相位,同拍落地

每拍 = 相位 A(app 租约内:纯状态 + 入队)→ 相位 B(`cx.defer` flush:
租约栈已平,执行 effects)。合同:

- **同拍**:defer 在本次外层 update 收尾 flush,effect 不跨拍攒着
  (保 `embed_attach_mounts_component` 等测试的既有节奏假设);
- **保序**:FIFO,VM 决定顺序(如 OpenTab 先于 FocusPanel);
- **竞态容忍**:目标已不存在 → 静默跳过(`with_window` 守卫),真实布局
  经回调反同步回 TabsVM;
- **不重放**:执行失败不回灌重试——需自愈的事实是 VM 状态,不是 effect;
- **不嵌套**:exec 期间不得再入队延迟执行;连续动作在单个 effect 体内
  同步完成。

### D6  Effect 通道分类(函数骨架 = `match` 五臂)

| 通道 | Effect | 靶子 |
|---|---|---|
| 结构 | OpenTab/CloseTab/SwitchConsoleTab/换底 | DockArea / ConsoleSurface |
| 实体构造(豁免) | MountTerminal/UnmountStale | components/sinks 表(`SinkRef` 不透明句柄,D2)+ 组件 |
| 焦点 | FocusPanel | window API |
| 命令(不进渲染循环) | ConfirmThenExit/ShowPicker/RunWorkspaceOpen/SyncTheme | rfd/进程/spawn/主题 |
| 反同步(视图→模型) | tab_removed 回调 | TabsVM 直写(相位 B 无租约冲突) |

原则:**Effect 只装动作,不装状态**。`save_error`、`notice` 文案、
repo 徽标等一律是 VM 可读状态(View 走 notify 通道读),不入工单——否则
等于 VM 反向写 View 字段,双向耦合复活。唯一例外见 D16:`copy_enabled`
的真值在豁免区,既不是 effect 也不是 VM 状态,留 shell 本地。

### D7  attach 链劈半:判决在 VM,执行在 shell

```
create 成功 ─▶ SessionsVM 记账 ─▶ Effect::AttachRequested(sid)
      shell(豁免区): 起 TerminalSink actor + attach ask ─▶ 回执回灌 VM
SessionsVM: pending_attach 配对 ─▶ Effect::MountTerminal(sid, AttachOk)
      shell: get_state 探活 → from_parts 建组件 → 换底 → 一步焦点
```

corr 台账、"何时该挂/该摘"归 SessionsVM;dock 变更、Entity 构造、焦点、
`components`/`sinks` 两张表归 shell。数据面(帧流)按 spec 豁免直连。

### D8  TabsVM 与 TabSpec:五份抄本归一

```rust
enum TabSpec {
    File { path: PathBuf, kind: AssetKind },  // 走 handler 注册表认领
    DebugSection { id: String },
    ConfigPanel { id: String },
    SolutionForm,                              // 固定 id
    LogViewer,                                 // 固定 id
}
```

TabsVM 拥有 ledger(`TabSpec → PanelId`)+ 去重判决;开签的唯一实现 =
"查 ledger→命中则 SelectTab,否则经 handler/工厂建面板→尾插→交焦"。
`OpenHandler::create_panel` 签名去掉 `Context<TerminalApp>`(不再需要
弱引用回跳),面板的 on_removed 改投 TabsVM。dedup 域分离由枚举天然保
证(替代今天"同字符串互不干扰"的注释纪律)。

### D9  服务 crate 宿主缝由 VM 适配器承接(适配器允许碰 VM)

lua/cpp/clangd 的 `LuaHost`/`CppHost`/`ClangdConfigHost` trait 保留,
实现从"经 TerminalApp 跳板 service_layer"改为"持 `Entity<DomainModel>`
句柄直读直发"。适配器不是 View(不 render、无 widget),归入 VM 消费侧,
边界纪律按"View 禁总线"执行,适配器天然合规。服务 crate 零改动。

### D10  命令入口纪律

域 VM 只暴露命令方法(`fn command(&mut self, …) -> CommandAck` 形态),
`ViewModelRoot` 不对主 crate 暴露 transport 的 `&mut` 逃逸口;View 侧
grep 审计面 = 两条:`exec_effect`(VM→界面)与命令方法(界面→VM)。
乐观态(如表单 inflight)翻转由命令入口内建 notify。

### D11  命名与目录清理

`src/property_detail_manager/` 拆分退役:handler 注册表 + OpenObject →
并入中槽模块(建议 `src/center/`,editor_panel/md_panel 同迁);开签编排
→ TabsVM。能力名 `center-tabs` 已存在,目录随名。

### D12  测试分层迁移

- 域断言(五件套行为、corr 配对、watch 握手、陈旧回执丢弃)→
  view-model-layer 无头测试:`root.pump_once()` + 手写 stub 服务,
  不开窗;
- 壳断言(签序/一步焦点/挂载/dock 形态/主题热切)→ 主 crate 保留,
  `open_app` 样板一份共享(现 debug/panel_tests 的"本地副本"收敛);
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
VM 状态、在途回执不丢);TabSpec 的族设计保留"作用域"扩展位,后续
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

### D15  workspace 状态族整体归 WorkspaceVM,壳不留字段

`TerminalApp.workspace`(72 个使用点)与 `load_epoch` / `open_failure` /
`save_error` 同属"工作区打开生命周期",四者整体迁入 **WorkspaceVM**:
epoch 竞态守卫、打开失败记录、持久化红条状态、历史 push 全部成为 VM 状态
与命令。shell 侧**不保留 `workspace` 字段,也不保留只读转发方法**——
消费方(solution_overview / project_model / shell 宿主缝 / debug)改读注入
的 WorkspaceVM 句柄。

理由:留字段(D15-c)等于承认"壳可以拥有域事实",刚立的边界当场破;
留转发方法(D15-b)三个月后必然被当字段用。`workspace-management` 能力的
五条需求行为不变,故**不出 spec delta**;测试侧以既有
`inject_test_workspace`(app.rs:1459)为唯一注入缝改写,避免 72 处各写
一套构造。实施代价是一次机械替换,排在迁移第 3 段(与 effects 同期,
因 `RunWorkspaceOpen` effect 正是该族的出栈动作)。

### D16  菜单是派生 View,`copy_enabled` 留 shell 本地

- `theme_preference`(偏好实体 + 文件镜像 + 系统外观订阅)→ **ThemePrefVM**;
  `set_theme_mode` / `on_system_appearance_changed` 的判决入 VM,
  `SyncTheme` 仍是出栈动作(apply 主题属视图世界)。
- `copy_enabled` **留在 shell 本地一位**:它的真值是 `GPUIAgentTerminal`
  的窗口选区,属 D7 豁免区,VM 既看不到也不该看(为它补一条选区上报回边
  = 给帧数据面开反向通道,且 Copy 灰显要跨 50ms 泵慢一拍)。
- **菜单重建不是 effect**:`menu::build(copy_enabled, theme, registry)`
  本就是纯函数,沿用今天 `render` 内"比对翻转才 `set_menus` +
  `AppMenuBar::reload`"(app.rs:1370、design D3 of app-menu-bar)的派生
  路径,归入"View 读状态"一侧。

替代一(保留 `RebuildMenus` effect):选区翻转 VM 无从得知,只能由 shell
自己造工单给自己——工单制出现第二种作者,概念污染。
替代二(选区进 VM):一致性最高,代价是逐事件回边,属净损失。
`app-menu-bar` 需求文本(Copy 灰显只看选区、View>Theme 三选一)不变,
故不出 delta。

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

## Migration Plan

分四段,每段结束 `cargo test` 全绿(行为合同不变的承诺兑现处):

1. **搭壳搬家**:新 crate;五件套+pump 分支机械迁入(现测试经壳转发,
   断言不改);`src/service_layer.rs` 清空退役。
2. **View 摘总线**:AppLuaHost/AppCppHost/AppClangdHost 重接 VM 句柄;
   solution_overview / solution_config 的现读改注入 VM Entity;命令入口
   纪律生效。
3. **TabsVM + effects**:五份开签抄本归一;`poll_sessions` 的九类事拆
   为 VM 状态 + Effect 清单;三处散例 defer 收编进 exec 相位;
   property_detail_manager 更名迁出。
4. **收尾**:域测试下移无头化;主 crate import 面审计(service/kameo
   仅剩 bootstrap+豁免);依赖注释与文档同步。

回滚:纯结构性,服务 crate 与总线 spec 未动,任一段 git revert 即回;
无数据迁移、无 wire 兼容面。

## Risks / Trade-offs

- [app.rs ~5,000 行测试搬迁量大] → 分段迁移 + 双轨过渡(测试暂经壳),
  断言语义逐条保持;先搬有独立观测口的域(missive/lua/cpp)。
- [相位 B 执行时窗口可能已毁 / 重入路径残存] → `with_window` 守卫 +
  静默跳过合同;保留 `close_solution_config_tab` 等既有测试当哨兵。
- [每域一 Entity 的借还样板] → 集中在泵一处,不进 View 代码;薄壳
  newtype 一次写死。
- [VM 层多一跳,极端高频回执的下帧时延] → 回执本身仍同拍消费(D5);
  帧流已豁免(D7);无逐键路径变更。
- ["签关状态续存"显式定案可能暴露旧隐式依赖(重开全量重拉)] → 迁移第 2
  段先落 spec 场景测试,行为差异当场可见。
- [Trade-off:VM 纯状态 + Entity 壳 = 双结构样板] → 换来域测试无头化与
  服务 crate 同款"crate 持逻辑,主 crate 只接线"的既有形态一致性。

## Open Questions

- D4a 的泵批次形状(`Delivered` 按域归组 vs 每 envelope 一次 entity.update)
  属实施细节,不影响所有权结论。

已裁定并移出:工作区切换语义(→ D13)、总线自省数据归属(→ D14)、
菜单重建与选区位(→ D16)、Launcher(→ D17)、VM 所有权桥(→ D4a)。
