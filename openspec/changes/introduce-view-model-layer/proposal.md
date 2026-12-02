# Proposal

## Why

View 层目前越界直连服务总线:`shell/mod.rs` 的宿主缝经
`WeakEntity<TerminalApp>` 跳板调 `service_layer.submit_*`,
`solution_overview`/`solution_config` 渲染时现读 `service_layer` 全局镜像;
六域五件套(实例 id / watch 握手 / 镜像 / corr 台账 / 回执队列)全部平铺在
上帝结构 `ServiceLayer`(3,124 行)与 `TerminalApp`(6,436 行)里,中槽开签
链路存在 5 份手抄(`open_object`、debug、settings、solution 表单、
log_viewer 各持一张 dedup 表 + 一遍"查表→add/select→显式交焦"抄本)。
每新增一个服务域或一种签,成本在四处插队线性上升,不变量(去重、尾插保位、
显式交焦、关签摘表)靠人肉同步。需要引入 VM 层作为总线与 View 之间的唯一
中间层,把"谁能挂总线、谁能改界面"收窄成两条可审计的咽喉。

## What Changes

- **新增 `crates/view-model-layer`**:VM 容器 crate,持有
  `ViewModelRoot`——GUI 侧唯一的总线参与形态。transport(ServiceManager +
  Listener + pump 按 KIND 分发)与六域 VM(Sessions / Solution / Asset /
  Lua / Cpp / Missive)+ WorkspaceVM / ConfigVM / TabsVM 的五件套、镜像、
  台账整体迁入。VM 为纯状态机(零 gpui 类型),可无头测试。
- **BREAKING View 边界纪律**:View 层不再持有任何总线句柄、不再经
  `TerminalApp` 跳板 `submit_*`;View 只持注入的域 VM Entity 句柄,
  读状态 + 调命令方法。`shell/mod.rs` 的 AppLuaHost / AppCppHost /
  AppClangdHost 穿透缝删除,服务 crate 的宿主 trait 改由对应 VM 直接实现
  或以 VM 句柄重接。
- **Effects 工单制**:VM 影响界面的唯一通道是一次性动作队列
  (`exec_effect`),在 gpui 最外层 update 收尾(租约栈放平)时由 shell
  执行:dock 结构变更、attach 挂载链触发、焦点、对话框、主题 apply。
  现有三处散例 `cx.defer`(表单自关 / mount_attached / 菜单)升格为
  统一执行相位。
- **中槽开签归一(TabsVM)**:4 张 dedup 表 + 1 个 Option<Entity> 句柄
  合并为 TabsVM 单点,身份从字符串键升级为 `TabSpec` 枚举(FilePath /
  DebugSection / ConfigPanel / SolutionForm / LogViewer);开签链路
  (去重→尾插→交焦→关签摘表)唯一实现。
- **`src/property_detail_manager/` 更名迁出**:该名属于已删除的
  `workspace_property_source` 时代化石;handler 注册表与面板迁入中槽模块,
  开签编排迁入 TabsVM。
- **GPUIAgentTerminal 数据面豁免(显式合同)**:终端 ANSI 帧继续走
  `ActorRef<TerminalSink>` → 组件直连,不经 VM 状态、不经 envelope 镜像;
  控制面(create / attach / select / close)全部经 VM。`components` /
  `sinks` 两张表留在 shell(豁免区)。
- 主 crate 依赖收窄:不再直接依赖 service-manager 与各服务 crate 的
  总线类型(仅 view-model-layer 认识 envelope);现有服务 crate 零改动
  (它们只认 Route,不认 VM)。
- 用户可见行为不变(除下文 VM 生命周期显式定案):泵节奏(50ms +
  输入 8ms×10 burst)、console 首签、一步焦点、去重语义保持现行为。
- 测试分层搬迁:域逻辑断言移入 view-model-layer 无头测试;主 crate
  只留壳层冒烟(签序 / 焦点 / 挂载 / dock 形态)。

## Capabilities

### New Capabilities

- `view-model-layer`: VM 层作为总线与 View 之间的唯一中间层——挂载资格
  (谁可 submit/receive envelope)、View↔VM 关联合同(注入句柄、单向读、
  命令入口)、effects 执行相位与通道、数据面豁免边界、VM 生命周期
  (随总线会话,不随 View 开关)。

### Modified Capabilities

- `center-tabs`: 默认开签链路的后端入口从"TerminalApp 手抄五处"改为
  TabsVM 单点归属;新增 VM 生命周期要求——viewer 签关闭不销毁域状态,
  重开接续现有镜像(把当前的隐式遗留显式定案)。

## Impact

- **代码**:`src/service_layer.rs`(3,124 行退役,transport 与域状态迁入
  view-model-layer)、`src/app.rs`(TerminalApp 瘦身为 shell:泵 +
  exec_effect + 豁免两表)、`src/shell/mod.rs`(三个宿主缝删除)、
  `src/property_detail_manager/`(更名迁出)、`src/solution_overview/`、
  `src/solution_config/`、`src/log_viewer/`、`src/settings/`、
  `src/debug/`(开签改走 TabsVM)。
- **Cargo**:workspace 新增 `crates/view-model-layer`;主 crate 移除
  service-manager / kameo / 各服务 crate 的直接依赖(经 VM 转口);
  contracts 快照类型仍可达。
- **测试**:app.rs ~5,000 行测试经历一次分层搬迁(域断言下移、壳冒烟保留);
  `embed_data_plane_bypasses_envelope` 等既有行为钉保持不变(豁免的镜像)。
- **规格**:`service-routing` / `service-lifecycle` 无需求变化(总线合同
  原样,VM 只是新参与者);`agent-shell` 渲染与数据面行为不变。
