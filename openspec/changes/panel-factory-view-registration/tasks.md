# Tasks

## 1. `core-ui` 面板工厂与 Skeleton 面板注册

- [ ] 1.1 `core-ui`: 定型 `PanelDecl` / `PanelFactory` / `PanelBuildCtx` / `BuiltPanel`（`BuiltPanel` 由 `src/view/center/surface.rs` 迁入，含 `view/remove/focus/notify` 四字段，宿主 surface 改 `use core_ui::panel::BuiltPanel`）；验证 `cargo build -p core-ui` 与 `src/view/center/surface.rs` 编译通过。
- [ ] 1.2 `core::skeleton`: 增 `InitCtx::declare_panel(decl, builder)`、`SealedSkeleton::panels()`（按 kind 查工厂 + `claim(&OpenObject)`）、`validate` 三查（kind 唯一、claims 重叠、key 的 kind 已注册）；单元测试覆盖三查失败点名、wire 后工厂已获注入端口、claim 仅 File 族命中；验证 `cargo test -p core skeleton`。
- [ ] 1.3 `core::contract::{host_ui,tabs}` 落 `HostUiPort` / `TabsPort` 端口 trait（方法签名按 design D4）；验证 `cargo test -p core` 且契约面无三方类型门禁仍绿。

## 2. 9 族工厂注册与 boot 3 族启动期预建

- [ ] 2.1 运行期建面 4 族宿主工厂 + 子系统工厂：`detail-content-subsystem` 注册 `File` / `MissiveChain` 工厂（`claims` 用 `claim_file`），宿主注册 `LogViewer` / `SolutionForm` / `ConfigPanel`（内部查 `settings::panel_by_id`）/ `DebugSection`（`cfg(debug_assertions)`，内部查 `debug::section_by_id`）；`TabSurface::align` 改从 `panels()` 查 factory 构建；验证 `tab_tests`/`dock_smoke_tests`/`settings`/`debug` 测试候选全绿（`File`/`MissiveChain`/`SolutionForm`/`ConfigPanel` 开签与去重语义不变）。
- [ ] 2.2 boot 3 族注册与启动期预建：`asset-subsystem` 注册 `AssetTree` 工厂、`missive-subsystem` 注册 `Missives` 工厂、宿主注册 `Console` 工厂；`shell::build` 改为解析这三个工厂并以固定 key（`Console:"main"` / `AssetTree:"asset"` / `Missives:"inbox"`）立即 `build()` → `add_panel_view` → `TabSurface::seed`；`BootViews` 由 typed 实体收敛为 `BuiltPanel`，asset/missive wake 改 `app.notify_kind(...)`，`show_assets_panel`/`show_missives_panel` 走 `TabsPort::open_tab`；验证启动行为测试（console 恒第一签不可关、右槽 asset 默认激活、`missives_tests`/`asset_overview_tests`）绿。
- [ ] 2.3 退役 `TabRegistry::builtin()` 静态 9 族表与 `KindMeta`/`Builder`/`Claims`（`src/view/center/registry.rs` 收缩为 surface 用的注册表读口或删除）；`claims` 走 `PanelDecl`；验证 `cargo test --workspace` 中 tab/开签/认领测试全绿且 `KindMeta` 引用清零。

## 3. 宿主端口适配器与视图注入端口

- [ ] 3.1 宿主 `HostUiPort`（`is_slot_open`/`focus_active_center`/`close_dock`）与 `TabsPort`（`open_tab`/`open_object`/`close_tab`）适配器实现（持 `WeakEntity<TerminalApp>`，调用期 upgrade；失败语义与现 `App*Host` 一致），在 `declare("host")` 注册；验证 host 侧单测覆盖 upgrade 失败 no-op/`false` 与 `open_object` 认领→账本路径。
- [ ] 3.2 子系统视图改注入端口（按域逐批）：`asset`（`AssetOverview` 持 `AssetVm` + `HostUiPort` + `TabsPort`）、`missive`（`MissivesPanel` 持 `MissiveVm`/`MissivesDebug` + `HostUiPort` + `TabsPort`）、`detail`（`MdView`/`PureTextView`/`MissiveChainView` 持 `DetailVm`）、`workspace`（`WorkspaceOverviewPanel`/`SolutionConfigPanel` 持 `WorkspaceVm`）、`lua`/`cpp`（持各自 VM 端口）、`agent`（`Agent Templates` 面板持 `SessionsVm`）；删除各域 `*Host` trait 与面板构造中的 host 参数；验证各 crate view 测试通过（fake 端口）。
- [ ] 3.3 宿主自建视图改走注入端口/自有注册表：`src/view/shell/mod.rs` 删除 8 个 `App*Host` 实现；`src/view/{solution_config,debug,log_viewer,settings}/mod.rs` 删除 `impl TerminalApp` 扩展块；视图构造参数从 `(app, handles)` 改为注入端口（日志/设置/debug 视图可保留宿主内部访问但经端口读数）；验证宿主测试（`menu_tests`/`solution_config/panel_tests`/`settings`/`debug`/`log_viewer`）按新注入面通过。

## 4. 宿主动词分流与 `QueueOpener` 退役

- [ ] 4.1 按 §6 判决表改 `src/app.rs` 宿主动词：域命令改调注入端口（含 `toggle_project_collapse`/`toggle_solution_collapse` 走 `WorkspaceVm::{collapse_project, collapse_solution}`）、开签类改 `TabsPort::open_object`/`open_tab`、`focus_active_center_panel`/`close_right_dock` 改 `HostUiPort`、`save_pi_agent_path` 走 `SettingsHandle`；保留 `copy_enabled` 窗口选区读、`quit_intent`/`finish_*` 单槽编排与 `on_open_landed`/`on_workspace_effects` 泵；验证 `menu_tests`/quit-intent/close 相关 app 测试与行为断言不变。
- [ ] 4.2 `detail_opener::QueueOpener` 退役：detail VM 开签请求入本域 `Effect`（`detail::Effect::OpenTab(PanelKey)`），宿主 detail 泵取件经 `TabsPort::open_tab`（50ms 节拍与「新签 align / 既有签 select」语义不变）；删除 `domains.detail_opener` 与 `enqueue_detail_opens`/`enqueue_missive_opens` 旧路；验证 detail 开签/链开签/missive 开签测试全绿。

## 5. `DomainHandles` 收敛与 `testkit`

- [ ] 5.1 `src/vm/handles.rs` `DomainHandles` 由 `Option<...>` 两态收敛为端口袋（`Arc<dyn XxxVm>` + `Arc<dyn HostUiPort>` + `Arc<dyn TabsPort>` + `SettingsHandle`），删 `cfg(test)` 分支；`src/app.rs` / 面板构造使用点改端口袋取口；验证 `cargo test --workspace` 无 `cfg(test)` 句柄分支残留。
- [ ] 5.2 建 `testkit`（fake 端口实现：记录调用、可设快照/版本/效果队列；按 design 选 feature 门控或 test 支撑 crate），把受影响的宿主测试（`src/view/**/panel_tests.rs`、`src/view/shell/*_tests.rs`、`src/view/test_kit.rs`、`src/app.rs` 测试模块）迁到 fake/真实端口注入；验证 `cargo test --workspace` 全绿。

## 6. 集成与回归验收

- [ ] 6.1 门禁：`rg "App[A-Z][A-Za-z]*Host|impl .*Host for|impl TerminalApp" src/view` 无 `App*Host` 与 `impl TerminalApp` 扩展块残留；子系统 view 源码无 `TerminalApp`/`WeakEntity<TerminalApp>` 引用；`TabRegistry::builtin`/`KindMeta` 无引用；`QueueOpener` 无引用。
- [ ] 6.2 全量回归：`cargo test --workspace` 绿；行为清单逐项（槽位/pinned 三重含义、开签唯一实现、逐域 wake 16/50ms、overlay、collapse 单写者、quit/close 单槽、`copy_enabled`）测试通过；`src/app.rs` 行数下降记录在 design 风险表；`openspec validate panel-factory-view-registration --strict` 通过。

## Workflow follow-up

- 归档本 change（A/B/C 三阶段完成）；T1 dylib spike 另开。
