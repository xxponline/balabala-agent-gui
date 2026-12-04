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
  Lua / Cpp / Missive)+ WorkspaceVM / ConfigVM / TabsVM(按 `Slot` 分区的
  `SlotLedger`)/ ThemePrefVM / BusHealthVM 的五件套、镜像、台账整体迁入。
  VM 为纯状态机(零 gpui 类型),可无头测试。
- **BREAKING View 边界纪律**:View 层不再持有任何总线句柄、不再经
  `TerminalApp` 跳板 `submit_*`;View 只持注入的域 VM Entity 句柄,
  读状态 + 调命令方法。`shell/mod.rs` 的 **六条**穿透缝(Asset / Missive /
  MissivesDebug / Lua / Cpp / ClangdConfig)改持 VM 句柄重接 —— 服务 crate
  的宿主 trait **保留**(零改动),只换实现。
- **对齐 (alignment) 机制**:VM 不投递一次性动作、不持任何界面句柄;界面侧
  读模型状态与现场事实(`layout(slot)` 的 `PaneTree`)算差集并应用:签的
  成员、终端组件挂载、sink 起停、换底、主题均为**收敛型**;键盘焦点与
  致命失败弹框为**翻转跟随型**(仅变化那一次)。早期设想的 `exec_effect`
  工单队列已删(理由见 design D5/D6/D20-D22);三处散例 `cx.defer`
  各归其位而非升格为统一相位。
- **中槽开签归一(SlotLedger + 签族注册表)**:4 张 dedup 表 + 2 个
  Option<Entity> 句柄合并为按槽位分区的 SlotLedger 单点;身份从字符串键
  升级为 `TabKind` + `TabKey`(FilePath / DebugSection / ConfigPanel /
  SolutionForm / LogViewer / AssetTree / Missives / Console);槽位、是否
  常驻、认领谓词与构造器在 shell 侧注册表声明。**去重与成员归 VM,
  次序与 active 归布局树,位置与构造策略归注册表**——开/关/选/拖拽
  四条链路由此共用一套机制(design D8/D19/D20)。
- **`src/property_detail_manager/` 更名迁出**:该名属于已删除的
  `workspace_property_source` 时代化石;构造器迁入签族注册表,面板迁入中槽
  模块,开签编排迁入 SlotLedger + TabSurface。
- **VM 职责收窄与第四个区**:VM 只做四件事——沟通 Service、整合数据供
  View 读、管理 View 的状态、提供 View 对外操作接口;**VM 不做 IO、
  不做重计算与领域规则**。磁盘 / 进程 / 对话框 / 路径规范化归新立的
  **宿主能力区**(主 crate 内纯函数,无头可测),且 VM 不主动调用它——
  宿主结果一律作**命令参数**回灌 VM。据此 `src/project_model/` 切两半:
  `project.rs`(Project/Module + 纯映射)进 VM,`files.rs`(marker 读写)
  入宿主能力区;`worktree_delete_blocked` 里的 `canonicalize` 同样上提。
- **装配拓扑**:窗口根 `TerminalApp` 退为 Render + 注入句柄 + 订阅持有;
  `components` / `sinks` 两张豁免表迁 `ConsoleSurface`(对齐回调运行时
  窗口根被租,被对齐的状态不得住在根上,design D18)。
- **GPUIAgentTerminal 数据面豁免(显式合同)**:终端 ANSI 帧继续走
  `ActorRef<TerminalSink>` → 组件直连,不经 VM 状态、不经 envelope 镜像;
  控制面(create / attach / select / close)全部经 VM,挂载与摘除由对齐
  涌现。豁免是**唯一**的面板级例外,不扩展到其他高频面板。
- 主 crate 依赖收窄:不再直接依赖 service-manager 与各服务 crate 的
  总线类型(仅 view-model-layer 认识 envelope);现有服务 crate 零改动
  (它们只认 Route,不认 VM)。
- 用户可见行为不变(除下文 VM 生命周期显式定案):泵节奏(50ms +
  输入 8ms×10 burst)、console 首签、一步焦点、去重语义保持现行为;
  工作区打开失败的超时仍按**墙钟 5s** 判定(不因改成拍检查而提前,
  design D23)。
- 测试分层搬迁:域逻辑断言移入 view-model-layer 无头测试;主 crate
  只留壳层冒烟(签序 / 焦点 / 挂载 / dock 形态)。

## Capabilities

### New Capabilities

- `view-model-layer`: VM 层作为总线与 View 之间的唯一中间层——挂载资格
  (谁可 submit/receive envelope,含裸 `manager.tell` / `listener` 访问)、
  View↔VM 关联合同(注入句柄、单向读、命令入口)、界面侧的**对齐**机制
  (收敛型 vs 翻转跟随型、幂等/无记忆/差集为空即不动作)、**VM 零 IO 与
  四分区**(界面区 / 模型区 / 宿主能力 / Service 区)、数据面豁免边界、
  VM 生命周期(随总线会话,不随 View 开关)。

### Modified Capabilities

- `center-tabs`: 默认开签链路的后端入口从"TerminalApp 手抄五处"改为
  SlotLedger(按槽位分区)+ 签族注册表 + TabSurface 对齐的单点归属;新增
  槽位枚举、位置策略归注册表、次序与 active 归布局树、以及双向回边的
  合同;新增 VM 生命周期要求——viewer 签关闭不销毁域状态,重开接续现有
  镜像(把当前的隐式遗留显式定案)。

## Impact

- **代码**:`src/service_layer.rs`(3,124 行退役,transport 与域状态迁入
  view-model-layer)、`src/app.rs`(TerminalApp 退为 render 根 + 泵 +
  豁免表迁出;`begin_open` 轮询循环删除)、`src/shell/mod.rs`(六条宿主缝
  重接 VM 句柄;`ShellParts` 与装配留守)、`src/property_detail_manager/`
  (static HANDLERS 让位于签族注册表,目录迁出)、`src/console_surface.rs`
  (接 components/sinks 两张表)、新增 `TabSurface`、`src/project_model/`
  (切两半:进 VM / 入宿主能力)、`src/solution_overview/`、
  `src/solution_config/`、`src/log_viewer/`、`src/settings/`、`src/debug/`。
- **Cargo**:workspace 新增 `crates/view-model-layer`;主 crate 移除
  service-manager / kameo / 各服务 crate 的直接依赖(经 VM 转口);
  contracts 快照类型仍可达。**前提**:非 `submit_*` 形态的裸总线访问
  (至少 `app.rs:607` 的 `manager.tell`)必须先收敛成 VM 命令,否则删依赖后
  编译不通过(design D24)。
- **测试**:app.rs ~5,000 行测试经历一次分层搬迁(域断言下移、壳冒烟保留);
  `embed_data_plane_bypasses_envelope` 等既有行为钉保持不变(豁免的镜像)。
  无头层新增两类断言:对齐的**幂等/收敛**性质(假面 = 库自己的 `PaneTree`),
  以及 3~5 条真 dock 冒烟钉库语义一致性;新增硬门
  `grep "std::fs::\|rfd::\|process::" crates/view-model-layer/src
  --include=*.rs | grep -v "_tests.rs"` 零命中(测试 fixture 文件级例外,
  见 design D27)。
- **规格**:`service-routing` / `service-lifecycle` 无需求变化(总线合同
  原样,VM 只是新参与者);`agent-shell` 渲染与数据面行为不变。
