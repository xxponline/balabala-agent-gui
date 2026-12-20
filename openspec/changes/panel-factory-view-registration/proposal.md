# Proposal

## Why

阶段 A/B 把契约与装配收进了 `core`/Skeleton，但**界面侧没动**：宿主的
`TabRegistry::builtin()` 是用 9 行 `KindMeta` 写死的静态表（`src/view/center/registry.rs`），
且其中 5 族是宿主自建面板、3 族走 shell 启动期建好的 boot 实体；面板与
宿主的通信靠 9 个 `*Host` trait + `src/view/shell/mod.rs` 里 8 个
`App*Host` 实现（持 `WeakEntity<TerminalApp>` + `DomainHandles` 跳板），
视图还散着 4 处 `impl TerminalApp` 扩展块（`solution_config`/`debug`/
`log_viewer`/`settings`）；`detail_opener::QueueOpener` 是特设开签队列；
`DomainHandles` 有 `cfg(test)` 两态分叉；`src/app.rs` 已 9216 行。

阶段 C（本 change）把界面侧换成「面板工厂注册 + 注入端口」：9 族统一
`PanelFactory` 注册（boot 3 族仍启动期预建，行为与测试保真），视图只持注入
端口（域 VM 端口 + `HostUiPort` + `TabsPort`），`*Host`/`App*Host` 与
`QueueOpener` 退役，宿主动词按判决表分流。**行为保持**（槽位/pinned 三重
含义、开签唯一实现、逐域 wake 节拍、overlay 常驻、collapse 单写者、
quit/close 宿主单槽编排、`copy_enabled` 选区读全部不动）。

设计依据：`Docs/core-skeleton-design.md` v2（§4/§5/§6/§9/§10 阶段 C，对齐
记录 Q5/Q5b/Q8）。

## What Changes

- `core-ui`（阶段 A 已落类型定义）接上装配：
  - `PanelFactory`（`decl()` 返回 `PanelDecl { kind, slot, pinned, claims }`
    + `build(&PanelBuildCtx) -> Option<BuiltPanel>`）；
  - `PanelBuildCtx { key, window, cx: &mut App, ui: Arc<dyn HostUiPort> }`；
  - 装配期由声明方注册「`PanelDecl` + 工厂构造闭包（注入端口后返回
    `Arc<dyn PanelFactory>`）」；`validate` 校验 `PanelKind` 唯一、claims
    无重叠、key 的 kind 已注册。
- **9 族统一注册**（Q5）：
  - `detail-content-subsystem` 注册 `File`、`MissiveChain`（运行期 align
    建面）；
  - `asset-subsystem` 注册 `AssetTree`、`missive-subsystem` 注册
    `Missives`、宿主注册 `Console`、`LogViewer`、`SolutionForm`、
    `ConfigPanel`（内部仍查 `settings::panel_by_id`）、`DebugSection`
    （`cfg(debug_assertions)`，内部仍查 `debug::section_by_id`）；
  - `TabRegistry::builtin()` 静态表退役；认领谓词入 `PanelDecl.claims`
    （当前仅 File 族有真谓词）。
- **boot 3 族启动期预建**（Q5b B2）：`Console` / `AssetTree` / `Missives`
  仍注册 factory，但 `shell::build` 启动期解析这三个 factory 并立即
  `build()`（固定 key：`Console:"main"` / `AssetTree:"asset"` /
  `Missives:"inbox"`），照旧入 DockArea + `TabSurface::seed`；运行期
  `align` 只建另外 6 族。`BootViews`/`seed`/`rebind` 保留（行为保真，
  壳不再硬编码子系统 view 类型）。
- **注入端口**（Q6 定案命名 trait 端口）：
  - `HostUiPort`（`is_slot_open` / `focus_active_center` / `close_dock`）与
    `TabsPort`（`open_tab` / `open_object` / `close_tab`）由宿主实现并注册
    进 Skeleton；
  - 面板工厂在 wire 期注入域 VM 端口（`Arc<dyn WorkspaceVm>` …）与
    `HostUiPort`/`TabsPort`，存工厂字段；`build` 不再有注入面缺口。
- **宿主动词分流**（§6 判决表落地）：
  - 域端口命令（含 `toggle_project_collapse`/`toggle_solution_collapse`
    改回 `WorkspaceVm` 命令，Q8）；
  - `focus_active_center_panel`/`close_right_dock` → `HostUiPort`（同步
    窗口动作，不是 VM Effect）；
  - 开签类（`open_object` / `show_*_panel` / `open_config_panel` /
    `open_debug_section` / `open_log_viewer_tab` / `open_solution_config_tab`
    …）→ `TabsPort::open_object` / `open_tab`；
  - `save_pi_agent_path` → `SettingsHandle`；`copy_enabled` 仍宿主渲染读
    窗口选区；`quit_intent`/`finish_*` 宿主编排单槽保留。
- **退役**：
  - 9 个 `*Host` trait（`AssetHost`/`MissiveHost`/`WorkspaceOverviewHost`/
    `SolutionConfigHost`/`MissivesDebugHost`/`LuaHost`/`CppHost`/
    `ClangdConfigHost`/`AgentTemplatesHost`）与 8 个 `App*Host`
    （`src/view/shell/mod.rs`）；
  - `src/view/{solution_config,debug,log_viewer,settings}` 的
    `impl TerminalApp` 扩展块；
  - `detail_opener::QueueOpener` → detail 域 `Effect::OpenTab(PanelKey)`
    （宿主泵经 `TabsPort` 执行）；
  - `DomainHandles` 的 `cfg(test)` 两态 → 端口袋（`Arc<dyn _>`）+ `testkit`
    的 fake 端口实现。
- 行为保持：逐域 wake 常量与版本门、overlay 常驻、开签唯一实现
  （账本记一笔 → align → factory.build）、槽位/pinned 三重含义不变。

## Capabilities

### New Capabilities

（无。）

### Modified Capabilities

- `center-tabs`: 面板构造与落位策略从「shell 侧签族注册表（静态表）」改为
  「装配期注册的 `PanelFactory` 声明（kind/slot/pinned/claims）+ 工厂」；
  boot 族（Console/AssetTree/Missives）由 shell 在启动期经已注册工厂预建并
  seed，其余族在 align 建面时按需构建；账本唯一性、开签唯一实现、槽位
  pinned 语义不变。
- `view-model`: 面板侧宿主窄缝（`*Host` trait）退役——视图改为构造期获注
  非服务宿主端口 `HostUiPort`（槽位可见性/窗口动作）与 `TabsPort`（账本
  命令），并 SHALL NOT 持有 `WeakEntity<TerminalApp>`（子系统视图）或任何
  服务 actor 句柄；域数据与命令仍只经注入的 view-model 端口。

## Impact

- `crates/core-ui`（接 `PanelFactory`/`PanelBuildCtx`/`BuiltPanel` 到装配）；
  `core::contract::{host_ui,tabs}` 端口 trait 落地。
- `src/view/center/{registry.rs,surface.rs}`：静态表退役、`BuiltPanel` 来源
  改 `core-ui`、`TabSurface` 通过注册表解析工厂；
- `src/view/shell/mod.rs`：`App*Host` 8 结构体退役、`shell::build` 改经
  已注册工厂预建 boot 3 族；
- `src/view/{solution_config,debug,log_viewer,settings}/mod.rs`：`impl
  TerminalApp` 扩展块删除，动词按 §6 分流；
- `src/app.rs`：宿主泵/动词改走端口与 `TabsPort`，`QueueOpener` 接线删除；
- `src/vm/handles.rs`：`DomainHandles` 收敛为端口袋；
- 子系统 view crates：`detail-content`（File/MissiveChain factories）、
  `asset`（AssetTree factory）、`missive`（Missives factory）注册工厂；
  视图构造参数从 `Arc<dyn XxxHost>` 改注入端口；
- 测试：`tab_tests`/`dock_smoke_tests`/`asset_overview_tests`/
  `missives_tests`/`menu_tests`/`solution_config/panel_tests`/
  `settings`/`debug` 等测试适配端口注入与 fake 端口；行为断言不改语义。
- 验收门禁：`App*Host` 实现清零；子系统视图无 `TerminalApp` 引用；
  `app.rs` 行数明显下降；`cargo test --workspace` 绿；`openspec validate
  panel-factory-view-registration --strict` 通过。
