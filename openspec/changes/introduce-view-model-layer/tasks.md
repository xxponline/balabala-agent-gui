# Tasks

## 1. 搭壳搬家:view-model-layer crate(host 侧参与者,非 Catalog 装载)与 transport

- [ ] 1.1 新建 `crates/view-model-layer`(workspace 成员,零 gpui 依赖):
      `ViewModelRoot::bootstrap` 骨架迁入原 `ServiceLayer::bootstrap` 的扫描/
      注册契约/装载 core.fake+六服务/建 listener/订阅;验证:`cargo build` 通过,
      原 service_layer 测试以转发方式在新 crate 编译运行。
- [ ] 1.2 六域五件套机械迁入 `domains/`(sessions/solution/asset/lua/cpp/
      missive):镜像字段、corr 台账、watch 握手守卫、队列原样搬家;主 crate
      `ServiceLayer` 改为薄壳转发(暂保留旧 API 面);验证:现有
      `src/service_layer.rs` 内测试全绿(经转发)。
- [ ] 1.3 `pump()` 巨型 match 改造为 transport 分发:每 `KIND_*` 臂缩为
      `vm.on_event(env)` 一行;WorkspaceVM/ConfigVM 补建;验证:pump 相关
      测试(陈旧回执丢弃、route error 点名、握手补发)全绿。
- [ ] 1.4 主 crate 泵接线改走 root:50ms 主循环 + 8ms×10 burst 的调用点
      从 `service_layer.pump` 切到 `root.pump_once`,节奏与"取到帧即停"
      判据不变;验证:`service_state_flip_reaches_gui_via_update_loop` 等
      泵节奏测试全绿。

## 2. View 摘总线:VM Entity 壳与注入

- [ ] 2.1 主 crate 建每域 Entity 薄壳(`Entity<DomainModel>` newtype 包纯
      VM)+ root 泵内"翻转域才 notify"机制;验证:新增无头测试断言
      cpp 镜像翻转不触发 sessions 壳的 render 订阅链(spec 场景
      "An unrelated domain flip does not wake a domain")。
- [ ] 2.2 `solution_overview` 改注入 SessionsVM/SolutionVM 句柄:删除渲染时
      `app.service_layer.sessions_view()`/`repo_badge()` 现读;验证:
      solution-overview 既有行为测试(行点击折叠、徽标跟随 git 结果)全绿。
- [ ] 2.3 `solution_config` 表单签改注入 SolutionVM:删除 `tree_view()` 直读;
      inflight/error 乐观态迁为 VM 状态;验证:panel_tests 表单流测试全绿。
- [ ] 2.4 AppLuaHost/AppCppHost/AppClangdHost 重接 VM 句柄(D9):删除经
      `WeakEntity<TerminalApp> → service_layer.submit_*` 的三条穿透缝;
      lua/cpp/missive-service crate 零改动;验证:debug 的 lua/cpp index
      测试(set_roots/search/bind 链路)全绿。
- [ ] 2.5 `missives`/`asset` 右槽面板改注入各自 VM;`shell/mod.rs` 删除
      service_layer 穿透 import;验证:`grep "service_layer" src/shell
      src/solution_overview src/solution_config src/log_viewer src/settings
      src/property_detail_manager` 非测试代码零命中。

- [ ] 2.6 BusHealthVM(D14):每拍泵采样 `{pending, listener_backlog,
      states}` 成 VM 状态;`src/debug/threads_pipeline.rs` 的
      `manager.pending_count()`/`listener.len()` 直读改读注入句柄,
      `#[cfg(test)] OVERRIDE` 注入缝退役为无头喂 root;验证:
      debug-console 的 pipeline/threads 测试全绿,
      `grep "service_layer\.manager\|service_layer\.listener" src` 零命中。

- [ ] 2.7 Launcher 抽纯函数(D17):`History::load_at`、
      `seed_history`/legacy marker、`on_create_decision` 的工作区标识写入
      迁入 `launcher::model`;`LauncherView` 只剩 rfd 胶水 + 渲染;
      验证:launcher 既有测试(交棒时序 / legacy 只读 / 错误显在 Launcher 内)
      全绿,且新增无头测试直接调 `launcher::model` 断磁盘结果。

## 3. Effects 合同与 TabsVM:开签归一

- [ ] 3.1 `effects.rs`:Effect 枚举按 D6 五通道定义(AttachRequested/
      MountTerminal/UnmountStale/OpenTab/CloseTab/SwitchConsoleTab/
      FocusPanel/RunWorkspaceOpen/ConfirmThenExit/ShowPicker/SyncTheme);
      验证:穷尽 match 编译通过,每臂注释标注通道归属。
- [ ] 3.2 两段式相位落地:`poll_sessions` 重写为相位 A(纯状态+入队)/
      相位 B(`cx.defer` flush 执行 `exec_effect`);同拍、保序、
      `with_window` 守卫、静默跳过合同生效;验证:attach 挂载链测试
      (`embed_attach_mounts_component`/`embed_restore_*`)不改动断言即全绿。
- [ ] 3.3 VM 状态归位:`save_error`/`notice`/repo 徽标等 TerminalApp 字段
      迁入对应 VM(状态不走 effect);`theme_preference` 建 ThemePrefVM,
      `copy_enabled` 按 D16 留 shell 本地且菜单走 render 内派生重建;
      验证:红条、切换门控、Copy 灰显与主题热切既有测试全绿
      (`theme_switch_hot_redraws_console_without_restart` 不得改断言)。
- [ ] 3.7 workspace 状态族迁移(D15):`workspace` / `load_epoch` /
      `open_failure` / `save_error` 四字段入 WorkspaceVM,壳零字段零转发;
      72 个使用点改读注入句柄,测试注入统一到
      `inject_test_workspace`;验证:`workspace-management` 相关测试
      (startup restore / 两次 begin_open 竞态 / 红条)全绿,
      `grep "app\.workspace\b" src` 非 VM 代码零命中。
- [ ] 3.4 TabsVM + `TabSpec` 枚举(D8):ledger 单点;`open_object`/
      `open_debug_section`/settings/log_viewer/solution_config 五条链路改
      走统一"查 ledger→select 或 建面板→尾插→交焦";4 张 dedup 表 +
      `sol_config_panel`/`log_viewer_panel` 句柄字段删除;验证:center-tabs
      全部既有签序测试 + 新 spec 场景(族间同串不撞、族内去重、关签摘表)
      全绿。
- [ ] 3.5 `OpenHandler::create_panel` 去 `Context<TerminalApp>` 签名,面板
      on_removed 改投 TabsVM;`src/property_detail_manager/` 拆分退役,
      handler 注册表 + editor_panel/md_panel 迁 `src/center/`(D11);
      验证:`cargo grep property_detail_manager` 零命中,viewer 测试全绿。
- [ ] 3.6 attach 链劈半落定(D7):pending_attach 配对留 SessionsVM,
      sink actor 起停/components/sinks 表留 shell 豁免区;验证:
      `embed_data_plane_bypasses_envelope` 原样全绿(豁免镜像)。

## 4. 测试分层、收尾与生命周期定案

- [ ] 4.1 首批域(missive/lua/cpp)断言下移 view-model-layer 无头测试:
      `root.pump_once()` + stub 服务驱动 corr 配对/握手补发/陈旧丢弃;
      验证:主 crate 对应 debug 测试瘦身至壳层冒烟,新旧两套同断言语义全绿。
- [ ] 4.2 其余域(sessions/solution/asset/workspace/config)断言下移;
      主 crate `open_app` 样板收敛为一份共享 helper(消 debug 本地副本);
      验证:app.rs 测试模块行数显著收缩且全套绿;共享样板唯一。
- [ ] 4.3 VM 生命周期 spec 场景测试:签关闭→在途回执仍配对、重开接续镜像
      不重拉、关签与排队 effect 竞态下 ledger 自正(切换语义按 D13 不在
      本 change 验收);验证:`view-model-layer` 的
      "An in-flight operation outlives its originating view" 与
      center-tabs "Ledger self-corrects when a queued effect misses"
      两个场景各有对应测试。
- [ ] 4.4 依赖清零与审计(D2):VM crate 出 `types` re-export(AssetKind
      等契约类型)+ `root.spawn_sink() -> SinkRef` 不透明句柄;主 crate
      Cargo.toml 删 `kameo` / `service-manager` / 六个服务 crate 依赖,
      全部 import 改走 `view_model_layer::types`;`src/service_layer.rs`
      及转发薄壳删除;验证:`cargo build` 通过即证明总线类型编译期不可达
      (删依赖后任何残留 import 直接编译失败),
      `cargo test` + `cargo clippy`(workspace lint 门)全绿。
- [ ] 4.5 全链路手动验收(headed):开工作区→建 solution→起 agent→attach
      挂载→开 .rs/.lua/.md 签→关签重开→主题热切→Settings/log viewer→
      missive 收发;确认无 double-lease panic、无半帧闪烁;验证:人工
      过检 + `log_viewer`/debug 控制台无新增 error 级日志。

## Workflow follow-up

- archive 前:确认 `view-model-layer`/`center-tabs` delta 与实现一致,
  运行 `openspec validate`;归档时同步主 specs。
