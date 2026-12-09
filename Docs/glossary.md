# 术语表 (Glossary)

> 状态:**部分对齐** —— 【已定】条目可直接使用;【待定】条目在文中出现时
> 必须带状态标注,不得当作共识。
> 关联:`openspec/changes/introduce-view-model-layer/design.md`(D5-D8、D17-D26)、
> `openspec/specs/{view-model-layer 尚未同步, center-tabs, dock-layout}`、
> `Docs/module-split-design.md`(早期"Shell/Dock"用词来源)
> 性质:**跨 change 的耐久档**。术语统一是本仓长期工程,后续 change 一律引用
> 本表而非各自定义;新增强制条目时同步更新「变更记录」。
>
> **变更记录**
> - 2026-12-02:初版。源于 `introduce-view-model-layer` 的两轮探索——
>   "shell 到底指什么"这个问题反复卡住讨论,根因是**区没划清**而非词不准。
>   收录四分区、对齐两型、账本-现场-回边、签身份三件套、租约与窗钥等条目。

---

## 一、四个区(第一性划分)

区分轴是**能否持有 gpui 句柄**,**不是线程**——模型区与界面区同在主线程、
同一个 50ms 节拍上跑。

| 术语 | 指什么 | 包含 | 不得包含 |
|---|---|---|---|
| **界面区 / shell 区** | 主工作台窗口的界面世界 | 窗口根 `TerminalApp`、`TabSurface` × N、`ConsoleSurface`、各面板视图、菜单、终端组件、豁免两表 | 总线 transport、域判决 |
| **模型区 / VM** | 纯状态机 | `ViewModelRoot` + 11 个域实体 | gpui 类型、IO、领域重计算 |
| **宿主能力** | 界面区侧的 IO 出口 | 磁盘读写、`rfd`、进程、路径规范化 | gpui 句柄(保持无头可测) |
| **Service 区** | 总线另一侧 | 各 `*-service` crate | 认识消费方身份 |

另有 **产房门** = `Launcher`:先于界面区与总线存在、交棒即亡,**不属任何上述区**,
也不建 VM。

**禁用说法**
- ❌ "shell" 指 `src/shell/` 目录 —— 该目录名让位给 `src/assembly*` +
  `src/hosts*`(D11/D17 建议),或至少不得与新用法混写。
- ❌ "shell" 指 `TerminalApp` 结构体本身 —— 用**工作台**。
- ⚠️ 上游 crate `pi-shell-rs` 名字里带 shell(终端组件来源)。行文一律写
  "界面区 / shell 区"以资区别。

## 二、模型区

| 术语 | 定义 | 备注 |
|---|---|---|
| **ViewModelRoot** | GUI 侧唯一挂总线者:transport + 域 VM + 泵入口 | host 侧参与者,**不由 Catalog 装载**,`service-lifecycle` 需求一条都不落在它身上 |
| **域 / Domain VM** | 一组共同演化的不变量 | 实体切分第一判据是**业务边界**,其次 IO 归属;读者集合不相交只是 tie-breaker |
| **11 实体** | 六服务域(Sessions/Solution/Asset/Missive/Lua/Cpp)+ 五 GUI 域(Workspace/Config/Tabs/ThemePref/BusHealth) | crate ↔ 能力一对一是本仓既有形状 |
| **五件套** | 实例 id / watch 握手守卫 / 镜像 / corr 台账 / 回执队列 | 每域一套,原本平铺在 `ServiceLayer` |
| **薄壳 / Entity 壳** | `Entity<DomainModel>` newtype 包纯 VM,负责 notify | VM 本体零 gpui,壳在主 crate |
| **入站回执队列** | `take_created` / `take_attach_results` / `take_load_result` / `take_notices` 等 | 属**五件套**,是 VM 状态。**不是**被废除的"界面对工单" |

## 三、对齐(取代"effects 工单制")

| 术语 | 定义 |
|---|---|
| **对齐 / alignment** | 界面侧把模型状态落成现实的唯一机制:读模型状态 → 读现场事实 → 算差集 → 应用差集。**无队列、无 epoch 作废位** |
| **收敛型** | 现场应当持续等于模型:签的成员、终端组件挂载、sink 起停、换底、主题。差集非空即纠 |
| **翻转跟随型(边沿触发)** | 仅在模型值翻转那一刻做一次动作:active → 交键盘焦点、`open_failure` None→Some → 弹框并退出。**不能按差集做**,否则抢走用户在表单/树里的焦点 |
| **已应用位** | 把差集退化成边沿检测的 shell 本地状态:`applied_active`、`fresh`、`console_panel`。**SHALL NOT 进 VM** |
| **plan / apply** | 对齐劈两截:`plan(members, &tree) -> Vec<TabEdit>` 纯函数零 window;`apply` 是 dumb 执行循环,只调库的四个公开操作 |
| **现场 / 真值** | 布局树(`PaneTree`)与两张豁免表(实到数据),对齐的另一侧输入 |
| **回边** | 界面 → 模型的事实报告:订阅一次 `DockEvent::LayoutChanged`,重读 tree 对差回写。覆盖用户关签 / 点签 / 拖拽换位 / zoom 四类事件;必须**幂等** |
| **自激** | 对齐引发的 `LayoutChanged` 再次触发对齐。唯一断点是"plan 无记忆 + 差集为空即不动作" |
| **拍尾兜底** | 每拍泵结束后固定跑一次全量对齐,使"偏差活不过一拍"成为系统性质 |
| **一拍 (tick)** | 一次 50ms 主循环或一次输入 burst 切片(8ms×10,"取到帧即停") |

**禁用说法**
- ❌ `exec_effect` / "工单" / "一次性动作队列" 指本设计 —— 已删(D5)。
- ❌ "相位 A/B" —— 改说"一次更新:纯状态" 与 "对齐"。

## 四、签

| 术语 | 定义 |
|---|---|
| **账本 / ledger** | "哪些签该在场"的唯一记录。今天散成四张 dedup 表 + 2 个 `Option<Entity>` 句柄,`HashMap<String, PanelId>` 形态;目标形态 = `SlotLedger { members: IndexSet<TabKey> }` |
| **Slot** | 槽位枚举,**四值镜像库的 `DockPlacement`**:`Center / Left / Bottom / Right`(现用三格)。槽位是 `TabKind` 的属性,不是独立轴 |
| **TabKind** | 签族 = 身份命名空间 = 权威源标签。八族:File / DebugSection / ConfigPanel / LogViewer / SolutionForm / AssetTree / Missives / Console |
| **TabKey** | `{ kind, key }`:族 + 族内键(路径 / section id / 面板 id)。**不含槽位、不含句柄、不含索引** |
| **pinned** | 三重含义,写注册表注释时必须齐列:① 建 surface 时安装(不在 members 里增删)② `Panel::closable() = false`(库据此不画 X)③ 排该 group 首位(取代"console 保 index 0"的注释纪律) |
| **签族注册表** | shell 侧 `KindMeta { kind, slot, pinned, claims, build }`,取代 `static HANDLERS`;必须是**实体字段**以便测试注入 |
| **次序 / active 的归属** | 真相在 `PaneTree`,模型只镜像成员集。推论:用户拖拽换位不会被下一次对齐改回 |
| **中槽 / 左槽 / 右槽** | 界面上的三格(`dock-layout` 能力管辖);左 = solution-overview,右 = 资产树 + 书信(已是两签,只因 pinned 才没建表) |
| **交树** | solution 服务把 `ProjectDesc`/树快照交给 GUI 与 asset 注册的既有叫法(勿与"交付"混) |

## 五、租约与窗钥

| 术语 | 定义 |
|---|---|
| **租约 / lease** | gpui 实体单租约纪律:同一实体重入 `update` = panic。本仓三处 `cx.defer` 注释都是 panic 换来的教训 |
| **窗口根** | 主窗口的根视图实体 = `TerminalApp`。`Window::observe` / `Window::defer` 的回调运行时会**租走窗口根**,故被对齐读写的状态不得住在根上(D18) |
| **窗钥** | `cx.entity().entity_id()`(TerminalApp 自己的)即可解回 window;`Window::observe` 自带 `&mut Window`,所以本设计**不再传窗钥** |
| **`PanelId` / `EntityId`** | **都是 `u64` 值类型,不是句柄**:`PanelId(u64)` 带 `Copy+Eq+Hash+Ord` 与 `from_u64/as_u64`,上游注释明写"so the layout algebra can be exercised without an `App`" |
| **不透明句柄** | `SinkRef`(包 kameo `ActorRef<TerminalSink>`)一类:主 crate 能持、能 drop,**摸不到内部类型** |

## 六、豁免区

| 术语 | 定义 |
|---|---|
| **帧数据面豁免** | 终端 ANSI 帧由服务侧 `ActorRef<TerminalSink>` 直通组件,不经 VM 状态、不逐帧对齐。**唯一**的面板级例外,不扩展 |
| **豁免两表** | `components`(`SessionId → Entity<GPUIAgentTerminal>`)与 `sinks`(`SessionId → ActorRef<TerminalSink>`);目标归属 `ConsoleSurface`(不是窗口根) |
| **控制面** | 会话的 create / attach / select / close 判决,全部经 VM |

## 七、命名纪律

- `*-service` = 实现 `Service` trait、由 `service-manager` Catalog 装载、受
  `service-lifecycle` 管辖的总线服务。
- `-layer`(如 `view-model-layer`)= **host 侧参与者**,自建 listener、自 pump、
  不由 manager 装载。**不要**给 VM crate 加 `-service` 后缀。
  **(本条已随 change vm-view-restructure 出清**:定义要素 listener/pump/
  manager 装载已随总线全数退役; 主 crate 装配 struct 原名 `ServiceLayer`
  已改名 `Domains` 落 `src/vm/`; **新代码不得再 `-layer` 后缀**。
  「不加 `-service`」半句仍有效, 历史行留档不回改。)
- **书信 = missive**(旧名 ticket 已于 2026-12-02 全层改名;归档目录里仍存
  `ticket-service` / `ticket-view` 旧名,属历史证据,不回改)。列出以防新代码
  把"工单/票券"写回来。

## 八、【待定】条目

| 条目 | 现状 | 出处 |
|---|---|---|
| **换底 / `set_center` 摧毁其他签** | 已知 bug,**本 change 只记录不修**;候选修法:定点替换,或取消换底(`already_swapped` 分支疑为换代残留) | design Risks 末段、tasks follow-up |
| **`Host` / `hosts` 目录名** | 六条宿主适配器的落点,建议 `src/hosts/`,尚未定名 | design D9/D11 |
| **`TabKind` 加 `steals_focus` 位?** | 预留扩展点,未裁 | design D22 |
| **IO 上总线** | 按原则 `marker_status` / `canonicalize` 应属 Service,但"服务 crate 零改动"是 Non-Goal → 后续 change | design D25 替代二、Open Questions |
| **`Workspace` vs `Project`** | WorkspaceVM 目标改持 `Option<Project>`,两个类型的存废尚未合并 | design D26 |
| **`Workbench` 实体** | "窗口根只剩 Render"的进一步拆分,列为后续独立 change | design D18 替代二 |
