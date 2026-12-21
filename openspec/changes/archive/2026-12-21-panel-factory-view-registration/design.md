# Design

## Context

见 `proposal.md` - Why。阶段 A/B 完成后：

- 契约与端口住 `core::contract::<域>`；装配走 `core::skeleton`（`PortKey` /
  `declare` / `validate` / `wire` / `seal`）；子系统只依赖 `core`
  （带 view 加 `core-ui`）；
- 界面侧现状（本 change 要动）：`TabRegistry::builtin()` 静态 9 族表
  （`src/view/center/registry.rs`）、`TabSurface::align` 查 `registry.meta(kind)`
  建面、`BootViews`（`src/view/center/surface.rs:57`）与 `seed` 预登记
  三族；9 个 `*Host` trait + 8 个 `App*Host`（`src/view/shell/mod.rs`）持
  `WeakEntity<TerminalApp>` + `DomainHandles`；4 处 `impl TerminalApp` 扩展
  （`src/view/{solution_config,debug,log_viewer,settings}/mod.rs`）；
  `detail_opener::QueueOpener`（`src/app.rs:494` 泵）；
  `DomainHandles` 两态（`src/vm/handles.rs`）；`src/app.rs` 9216 行；
- 行为纪律（不得动）：槽位/pinned 三重含义、开签唯一实现（账本→align→
  build）、逐域 16/50ms wake 与版本门、overlay 常驻、collapse 单写者、
  quit/close 宿主单槽编排、`copy_enabled` 选区读；
- 对齐记录：Q5（9 族全注册）、Q5b（boot 3 族启动期预建 B2）、Q8（collapse
  回 VM 命令）、Q6（命名 trait 端口）、Q4（每域 Effect）。

## Goals / Non-Goals

**Goals:**

- 9 族面板统一 `PanelFactory` 注册（`core-ui` 接装配），静态表退役。
- boot 3 族启动期预建（shell 经已注册工厂 `build()` + 入树 + `seed`）。
- 视图只持注入端口：域 VM 端口 + `HostUiPort` + `TabsPort`；`*Host` /
  `App*Host` / `impl TerminalApp` 扩展块退役。
- §6 宿主动词按判决表分流；`QueueOpener` 退役为 `detail::Effect::OpenTab`。
- `DomainHandles` 两态收敛为端口袋 + `testkit` fakes。

**Non-Goals：**

- 不改任何域 VM 行为、快照格式、wake 常量、Effect 执行语义。
- 不改 `TabsVM` 账本实现（留宿主：`src/vm/tabs.rs` 只换 `Slot`/`TabKey` →
  `core::vocab::{Slot, PanelKind, PanelKey}` 类型来源）。
- 不改 `core`/Skeleton 的接口（仅新增面板工厂注册面）。
- 不做 T1 dylib spike。

## Decisions

### D1 `core-ui` 面板工厂接口

```rust
pub struct PanelDecl {
    pub kind: PanelKind,
    pub slot: Slot,
    pub pinned: bool,
    pub claims: fn(&OpenObject) -> bool,   // 纯函数；默认 |_| false
}
pub trait PanelFactory: Send + Sync + 'static {
    fn decl(&self) -> PanelDecl;
    fn build(&self, ctx: &PanelBuildCtx) -> Option<BuiltPanel>;
}
pub struct PanelBuildCtx<'a> {
    pub key: &'a PanelKey,
    pub window: &'a mut Window,
    pub cx: &'a mut App,               // cx.new(...) 建实体；不借 Context<TabSurface>
    pub ui: &'a Arc<dyn HostUiPort>,   // 槽位可见性读（渲染闸门）
}
pub struct BuiltPanel {
    pub view: Arc<dyn PanelView>,                 // 现存 surface.rs 结构原样
    pub remove: Rc<dyn Fn(&mut DockArea, &mut Window, &mut Context<DockArea>)>,
    pub focus: Option<Rc<dyn Fn(&mut Window, &mut App)>>,
    pub notify: Rc<dyn Fn(&mut App)>,
}
```

- `BuiltPanel` 由 `src/view/center/surface.rs` 迁 `core-ui`（持 `gpui_kit`
  类型，故不进 `core`）。
- 工厂实例 = `Arc<dyn PanelFactory>`，在 Skeleton wire 期由绑定闭包注入端口
  后构造（工厂字段存 `Arc<dyn XxxVm>` / `Arc<dyn HostUiPort>` /
  `Arc<dyn TabsPort>`）；`build` 每次只额外拿 `PanelBuildCtx`。
- 备选：`build(&self, key, window, cx)` 无注入面（Q5 前的 v1 矛盾：工厂不
  `sk.get()` 又无处拿端口）；`Context<TabSurface>` 保留（否：`cx.new` 与
  `&mut App` 同源，且宿主 surface 类型不应进 `core-ui`）。

### D2 面板注册进 Skeleton（扩展声明面）

- `core::skeleton` 增 `InitCtx::declare_panel(decl: PanelDecl, builder: impl
  FnOnce(&Ports) -> Result<Arc<dyn PanelFactory>, InitError> + Send + 'static)`；
  `validate` 增三查：`PanelKind` 唯一、`claims` 重叠报错、`PanelKey` 的 kind
  已注册；`SealedSkeleton::panels()` 返回只读面板注册表（按 kind 查工厂、
  `claim(&OpenObject) -> Option<PanelKind>`——表序/注册序首个 true 胜出，
  当前仅 File 族有真谓词，无重叠）。
- 9 族归属：
  | kind | 声明方 | 建面时机 |
  |---|---|---|
  | Console | 宿主 | 启动期预建（固定 key `main`） |
  | AssetTree | `asset-subsystem` | 启动期预建（固定 key `asset`） |
  | Missives | `missive-subsystem` | 启动期预建（固定 key `inbox`） |
  | File | `detail-content-subsystem` | 运行期 align |
  | MissiveChain | `detail-content-subsystem` | 运行期 align |
  | LogViewer / SolutionForm / ConfigPanel | 宿主 | 运行期 align |
  | DebugSection | 宿主（`cfg(debug_assertions)`） | 运行期 align |
- `ConfigPanel` 内部仍查 `settings::panel_by_id`，`DebugSection` 内部仍查
  `debug::section_by_id`（宿主内部二级注册表保留，`service-config` spec 的
  「配置面板装配期注册」语义不变）。

### D3 boot 3 族启动期预建（B2）与宿主字段

- `shell::build` 不再 `cx.new(AssetOverview::new(..))` 等硬编码子系统 view
  类型：改为
  1. 从封表面板注册表解析 `Console`/`AssetTree`/`Missives` 三 factory，以
     固定 key 调 `build(PanelBuildCtx { key, window, cx, ui })`；
  2. 照旧 `add_panel_view` 入 DockArea（left workspace-overview、right
     asset+missives 且默认激活 asset、center console）；
  3. `TabSurface::seed(key, BuiltPanel)` 登记 site 双表 + 补写账本成员
     （`seed`/`rebind` 保留）。
- `BootViews` 由 typed 实体收敛为 `BuiltPanel`（`notify` 闭包可重绘、
  `view.panel_id(cx)` 可取 PanelId）；`TerminalApp` 中依赖 typed 实体的位置
  改用面板注册表/site notify：
  - asset/missive wake 任务改用 `app.notify_kind(PanelKind::AssetTree)` /
    `…::Missives`（`TabSurface::notify_kind`，现 `notify_key` 同款）；
  - `show_assets_panel`/`show_missives_panel` 用 `PanelKey` 走 `TabsPort`
    而非 `entity_id()`；
  - 宿主自有 `ConsoleSurface` 因中槽挂载/终端组件逻辑需 typed 实体（
    `src/app.rs` 72 处引用），保留宿主 `console_surface: Entity<ConsoleSurface>`
    字段：宿主 `ConsolePanelFactory` 持一个预建实体槽（shell 先建实体再调
    factory 返回 `BuiltPanel::of(clone)`——宿主自建族，无跨 crate 类型）。
- 备选：B1 懒建面（Q5b 已否：启动一帧空窗 + wake 句柄懒绑定 + console 换底
  重做）；把 left workspace-overview 也做成族（否：固定家具，不在九族账本）。

### D4 视图注入端口与宿主适配器

- `core::contract::host_ui::HostUiPort`：`is_slot_open(Slot) -> bool`、
  `focus_active_center()`、`close_dock(Slot)`；`core::contract::tabs::TabsPort`：
  `open_tab(PanelKind, String) -> bool`、`open_object(OpenObject) -> bool`
  （claims → 账本）、`close_tab(&PanelKey) -> bool`。
- 宿主适配器实现：持 `WeakEntity<TerminalApp>`（装配期 `cx.weak_entity()`
  可取），调用时 `upgrade()` 读 `app.dock_area` / `app.tabs`；`upgrade()`
  失败时 `false`/no-op——与现 `AppAssetHost`/`AppMissiveHost` 的「宿主实体
  已死」语义逐字一致。装配期在 `declare("host")` 注册两端口（无子系统端口
  注入需求，构造期不触碰尚不存在的实体）。
- 视图替换对照：
  | 现 Host 方法 | 新去向 |
  |---|---|
  | `right_dock_open()` | `ui.is_slot_open(slot)` |
  | `asset_view`/`missive_view`/`snapshot`/`sidebar_snapshot`/`tree_view`/`form_error`/`hits`/`result` | 直接读注入的域 VM 端口 `snapshot()`（结构转换留在视图） |
  | `dispatch`/`refresh_assets`/`set_roots`/`set_clangd_path`/`save`/`delete`/`bind`/`begin_forward`/`complete`/`request_forward`/`request_complete`/`open_missive`/`create_solution`/`configure_solution`/`invoke_solution_action`/`dispatch(ParsedRequest)` 等 | 域 VM 端口的 tell 方法（§6） |
  | `open_object` | `TabsPort::open_object` |
  | `focus_active_center_panel` / `close_right_dock` | `HostUiPort::focus_active_center` / `close_dock(Right)` |
  | `right_dock_open` 之外的窗口态 | 同上（`HostUiPort`） |

### D5 宿主动词分流（§6 落点）

- 域端口命令：`submit_missive_op`/`begin_forward`/`complete_missive` →
  `MissiveVm`；`open_missive_detail` → `DetailVm::open_missive`；
  `submit_lua_*` → `LuaVm`；`submit_cpp_*` → `CppVm`；
  `submit_agent_template_*`/`create_agent`/`close_agent`/quit 受理面 →
  `SessionsVm`；`begin_open`/`request_create_solution_at` → `WorkspaceVm`；
  `refresh_assets` → `AssetVm`；`toggle_project_collapse`/
  `toggle_solution_collapse` → `WorkspaceVm::{collapse_project,
  collapse_solution}`（Q8）；`save_pi_agent_path` → `SettingsHandle`。
- 账本命令：`open_object` → `TabsPort::open_object`；`show_assets_panel`/
  `show_missives_panel`/`show_right_slot_panel`/`open_config_panel`/
  `open_debug_section`/`open_log_viewer_tab`/`open_solution_config_tab` →
  `TabsPort::open_tab`。
- 窗口动作：`focus_active_center_panel`/`close_right_dock` → `HostUiPort`
  （同步主线程，不是 VM Effect）。
- 留宿主：`copy_enabled` 渲染读窗口选区；`quit_intent`/`finish_close`/
  `finish_quit` 编排与 `pending_idle_op`/`dialog_op` 单槽；wake 泵与版本门。

### D6 `QueueOpener` 退役

- `detail_opener::QueueOpener` 从 `core::contract::detail` 移除（阶段 A 已
  定义 `detail::Effect::OpenTab(PanelKey)`）；detail VM 把开签请求写进本域
  `Effect` 队列；宿主 detail 泵取件后经 `TabsPort::open_tab` 执行（保留
  50ms 节奏与「新签 align / 既有签 select」语义）。

### D7 `DomainHandles` 两态收敛与 `testkit`

- `DomainHandles` 字段由 `Option<Entity<XxxDomain>>` / `Option<XxxDomain>`
  两态收敛为端口袋（`Arc<dyn XxxVm>` + `Arc<dyn HostUiPort>` + `Arc<dyn
  TabsPort>` + `SettingsHandle`）；`cfg(test)` 分支删除。
- `testkit`（feature 门控或 `core` 的 test 支撑 crate）提供各端口 fake
  实现（记录调用、可注入快照），供 `cargo test -p <子系统>` 与宿主测试复用；
  宿主 `TerminalApp::new_inner` 的测试装配改注入 fake/真实域端口。

## Risks / Trade-offs

- **boot 面板 typed 实体退役带来的测试改造面** → asset/missive 的 wake 与
  `show_*_panel` 改 `notify_kind`/`TabsPort`；测试改读快照或经 surface；
  console 宿主实体保留（改动集中）。
- **`cx.new` 从 `Context<TabSurface>` 换 `&mut App`**：gpui 两 trait 的 `new`
  同源；先写无头测试钉住建实体/渲染/事件，再批量替换 `Builder` 签名。
- **`&mut App` 注入放大能力** → `PanelBuildCtx` 只开放建实体与注入端口；
  子系统 `PanelFactory` 单测断言不触 `TerminalApp`（grep 门禁：子系统
  view 无 `TerminalApp`/`WeakEntity<TerminalApp>` 引用）。
- **HostUiPort/TabsPort 适配器的 weak 解析时序**（装配期实体未完成）→
  仅构造期持有 weak、调用期解析；`upgrade()` 失败语义与现 `App*Host`
  逐字一致，由现有「宿主已死」测试覆盖。
- **claims 顺序语义变化**（静态表序 → 注册序）→ 当前仅 File 族有真谓词，
  `validate` 断言 claims 无重叠，风险为零；若未来多族认领，显式排序字段。
- **`app.rs` 瘦身量化**：删除 8 个 `App*Host`、4 处 `impl TerminalApp` 扩展、
  动词皮与 `QueueOpener` 接线；行数下降作为验收观测值（目标实施期定），
  不设硬阈值以防为凑数搬家。**实测**：`src/app.rs` 9222 → 9149 行
  （-73 行；另 95 行开签类动词迁 `src/app_tabs.rs`，端口/工厂装配行数守恒）。

## Migration Plan

1. `core-ui` 接装配：`PanelDecl`/`PanelFactory`/`PanelBuildCtx`/`BuiltPanel`
   + Skeleton `declare_panel`/`panels()` + validate 三查（含单测）；
2. 9 族工厂与注册（宿主 5 族 + detail 2 族 + asset/missive 各 1 族）；boot 3
   族启动期预建改造与 `BootViews` 收敛；
3. `HostUiPort`/`TabsPort` 宿主适配器 + 视图改注入端口（按域逐批：asset/
   missive/detail/workspace/lua/cpp/debug/settings/agent-templates）；
4. 退役 `*Host`/`App*Host`/`impl TerminalApp` 扩展块；§6 动词分流；
   `QueueOpener` → `Effect::OpenTab`；
5. `DomainHandles` 收敛 + `testkit` fakes + 测试迁移；
6. 门禁：`App*Host` 清零、子系统视图无 `TerminalApp` 引用、全量测试绿、
   `openspec validate panel-factory-view-registration --strict`。

回滚：纯结构改动、无持久化变化；每批可独立 revert。
