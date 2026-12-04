# Tasks

> 2026-12-02 修订:界面侧机制由"effects 工单制"改为"对齐 (alignment)"
> (design D5/D6/D8/D20-D22),故第 3 段整体重写;新增 0.x 前置收敛(D24)
> 与 2.8 打开编排(D23);原 `3.7` 归位到 `2.6`(workspace 族);
> 第二轮修订(D25/D26):新增 2.10 —— `project_model` 切分、宿主能力区、
> VM 零 IO 门;实体名单定案为 11 个(六服务域 + 五 GUI 域,见 D21)。

## 1. 收敛与搭壳搬家:host 侧参与者(非 Catalog 装载)与 transport

- [x] 1.0 裸 transport 访问收敛成方法(D24):把 `src/app.rs:607` 的
      `service_layer.manager.tell(KIND_CLOSE …)` 包成
      `close_all_sessions()`;盘点 `grep -n "service_layer\.\(manager\|listener\)" src`
      全部命中点并列成清单。验证:`cargo test` 全绿(行为不变);
      清单交 2.x 逐条销。
- [x] 1.1 新建 `crates/view-model-layer`(workspace 成员,零 gpui 依赖):
      `ViewModelRoot::bootstrap` 骨架迁入原 `ServiceLayer::bootstrap` 的扫描/
      注册契约/装载 core.fake+六服务/建 listener/订阅;验证:`cargo build` 通过,
      原 service_layer 测试以转发方式在新 crate 编译运行。
- [x] 1.2 六域五件套机械迁入 `domains/`(sessions/solution/asset/lua/cpp/
      missive):镜像字段、corr 台账、watch 握手守卫、队列原样搬家;WorkspaceVM /
      ConfigVM / BusHealthVM 补建;主 crate `ServiceLayer` 改为薄壳转发
      (暂保留旧 API 面,含 1.0 新增的命令);验证:现有 `src/service_layer.rs`
      内测试全绿(经转发)。
- [x] 1.3 `pump()` 巨型 match 改造为 transport 分发:每 `KIND_*` 臂缩为
      `vm.on_event(env)` 一行;`pump_once()` 返回**按域归组的入站件**
      (不再有 effects 字段);**例外(design D3 实施修正,选项 B)**:分发按
      台账归属——控制台账族进 `sessions.on_event`,`STATE_CHANGE` /
      `ROUTE_ERROR` / 配置回执三臂留 root transport 层;验证:pump 相关测试
      (陈旧回执丢弃、route error 点名、握手补发)全绿。
- [x] 1.4 主 crate 泵接线改走 root:50ms 主循环 + 8ms×10 burst 的调用点
      从 `service_layer.pump` 切到 `root.pump_once`,节奏与"取到帧即停"
      判据不变;验证:`service_state_flip_reaches_gui_via_update_loop` 等
      泵节奏测试全绿。
- [x] 1.5 每域 Entity 薄壳(newtype 包纯 VM)+ 翻转才 notify
      (`apply` 返回 Changed 位);**裁示 B(2026-12-02)**:壳类型与 apply
      机制就位(`src/domain_shells.rs`),**状态暂留 root** —— 状态迁壳与
      ServiceLayer 方法穿 cx 并入 4.x 测试搬迁期(service_layer 纯测试
      连 App 都没有, 状态进 Entity 即断);验证:新增无头测试断言 cpp
      镜像翻转不触发 sessions 壳的订阅链(spec 场景 "An unrelated domain
      flip does not wake a domain")——`domain_shells::tests` 绿。

## 2. View 摘总线 + 装配拓扑

> 裁示 B′:原 2.1–2.5(注入句柄类)移至文末「5. 推迟批次」,与状态迁壳同批落。
>
> **体检记录(选项 2, 2026-12-02)**:`cargo test --workspace` 554 passed /
> 0 failed(基线 552 + LoadState 两条无头测试);`openspec validate
> --changes` 零告警。三项账:① 5.x 编号已正(原 2.1–2.5),
> `design.md` / `domain_shells.rs` / `view-model-layer/src/lib.rs` 旧引用
> 同步改写;② 零 IO 门发现 `lib.rs` 内联测试的 `temp_scan` 建目录 IO ——
> 已提为 `crates/view-model-layer/src/bootstrap_tests.rs`,门命令加
> `grep -v "_tests.rs"` 文件级例外(D27),声明面/类型面/无头三条门全绿;
> ③ gpui-kit 经服务 crate **传递**流入 VM 依赖图(旧病,非本 change 违反) ——
> 口径定案见 D28。

- [x] 2.6 workspace 状态族迁移(D15 修正):`workspace` / `load_epoch` /
      `open_failure` / `save_error` 四字段入 WorkspaceVM,壳零字段零转发;
      **epoch 计数住在 VM**(`fn begin_attempt(&mut self) -> LoadEpoch`);
      72 个使用点改读注入句柄,测试注入统一到 `inject_test_workspace`;
      验证:`workspace-management` 相关测试(startup restore / 两次 begin_open
      竞态 / 红条)全绿,`grep "app\.workspace\b" src` 非 VM 代码零命中。
- [x] 2.7 装配拓扑(D18) —— **注**:两表已迁 `ConsoleSurface`(D18 红线
      "被对齐读写的状态不得住窗口根"当场兑现);`ShellParts` 持 dock +
      console_surface 既有,`三 surface + 订阅` 部分随 3.4 落。:`components` / `sinks` 两张表从 `TerminalApp` 迁
      `ConsoleSurface`;`ShellParts` 扩为持有 dock + 三 surface + 订阅;
      `TerminalApp` 退为 Render + 注入句柄;验证:`cargo test` 全绿 +
      `embed_attach_mounts_component` 不改动断言即绿;
      新增审计:`grep -n "app\.update\|this\.update" src/**/align*` 零命中
      (对齐回调内不得回摸窗口根)。
- [x] 2.8 打开编排(D23):`WorkspaceVM.LoadState` 状态机(**不是
      SolutionVM** —— 业务归属见 D23;`Idle | Pending{corr, deadline: Instant,
      submit_tries_left} | Ready | Failed`)迁入;**删除** `begin_open` 的
      `SUBMIT_TRIES×50ms` 与 `REPLY_TRIES×5ms` 轮询循环,超时改由每拍比较
      `deadline`(墙钟语义不变);`begin_open` 缩为"VM 起 epoch +
      起只跑 `probe_open` 的后台 task + 回灌";验证:
      `two_begin_opens_settle_on_latest_workspace` 等竞态测试全绿,
      `grep -n "thread::sleep" src/app.rs` 零命中,新增无头测试以过期
      `deadline` 走超时臂。 —— **注**:已落 `WorkspaceVM.load`(Probing/
      Pending/Failed, 快照不驻留见 D23 补记);`begin_open` 只剩 probe task
      回灌;`advance_open` 挂 `poll_sessions` 每拍一格;超时弹框经
      `open_fatal` lease 外执行(D8);VM 无头测试 5 条 + 竞态测试断言
      零改写全绿,非测试区 `thread::sleep` 归零(gate 的零命中判据
      按非测试区口径执行)。
- [x] 2.10 `project_model` 切分与宿主能力成形(D25/D26):`project.rs`
      (`Project`/`Module`/`from_desc`/`to_registration`)迁
      `crates/view-model-layer`,`WorkspaceVM` 改持 `Option<Project>`;
      `files.rs`(`marker_status`/`create_workspace_files`/两个文件名常量)
      定为主 crate 内的**宿主能力**模块;`worktree_delete_blocked`
      (app.rs:694)的 `std::fs::canonicalize` 上移到调用方,VM 侧退成
      纯路径比较;theme 与 history 的 load/save 改回灌(D15/D16 修正);
      验证:`project-model` 能力既有测试全绿,新增门
      `grep -rn "std::fs::\|rfd::\|process::" crates/view-model-layer/src
      --include=*.rs | grep -v "_tests.rs"` **零命中**(测试 fixture 的文件级
      例外见 D27:冒烟测试建 `scan_dir` 属调用方 IO),
      且 `pump_once` 内无任何磁盘调用。 —— **注**:
      `project.rs` → `view_model_layer::project`(`Module`/`Project`
      re-export,主 crate 使用点零改);`files.rs` 原地定名宿主能力
      (物理归拢等 glossary【待定】`hosts/` 定名);新 `src/host`
      模块落 `canonicalize_or_self`,`worktree_delete_blocked` 的
      canon 上移事件边界、判决本体退化为 `view_model_layer::
      worktree_gate` 纯路径比较(无头测试三面);ThemePrefVM 建域
      (mode + 已应用位 + 判决,D16 修正:读盘/存盘/外观全作参数回灌,
      外观事件不设脏门——"拧偏拉回"自证场景钉住);history 列表入
      WorkspaceVM(`note_history_loaded`/`push_history` 返回整表交
      宿主 `History::save_recent_at`,置顶/去重/封顶判决无头可断)。
      **D26"WorkspaceVM 改持 Option<Project>"证伪不采**(两槽位
      不同物,design 已划改注)。门:VM 零 IO(grep 排除 `_tests.rs`)
      零命中、project-model 既有测试全绿。
- [x] 2.9 Launcher 抽纯函数(D17):`History::load_at`、
      `seed_history`/legacy marker、`on_create_decision` 的工作区标识写入
      迁入 `launcher::model`;`LauncherView` 只剩 rfd 胶水 + 渲染;
      验证:launcher 既有测试(交棒时序 / legacy 只读 / 错误显在 Launcher 内)
      全绿,且新增无头测试直接调 `launcher::model` 断磁盘结果。 —— **注**:
      `src/launcher/model.rs` 落 `history_entries/precheck/create/
      normalize_pick/seed` 五函数 + 3 条无头测试(磁盘结果直断);
      `LauncherView` 体内生产 IO 归零(只剩 rfd 胶水 + 渲染 + 交棒),
      残余 `std::fs` 命中全在测试模块。

## 3. 签族注册表、SlotLedger 与对齐

- [x] 3.1 签族注册表(shell 侧,取代 `static HANDLERS`):`TabKind` 枚举 +
      `KindMeta { kind, slot, pinned, claims, build }`;启动期注册八族
      (File / DebugSection / ConfigPanel / LogViewer / SolutionForm /
      AssetTree / Missives / **Console = pinned**);`pinned` 的三重含义
      必须写进注释(建槽时安装 + `closable()=false` + 排首);注册表为
      **实体字段**非 static(测试可注入,避免互串);验证:`cargo build` 通过,
      handler 认领顺序与今天一致,`cargo grep property_detail_manager` 零命中。
      —— **注(3.1)**:`src/center/registry.rs` 落 `KindMeta{kind,slot,
      pinned,claims,build}` + `TabRegistry::builtin()`(Console 唯一 pinned,
      三重含义写死注释;Builder 双通道形参 `&mut TerminalApp + &mut Context`
      —— `Context` 的 Deref 指向 App,句柄回挂须实体通道);`open_object`
      改查实体表,static `HANDLERS`/`OpenHandler`/三 handler 结构体已删
      (认领并入 `claims_file`,建面并入 `build_file`,判定逐字同今)。
      pdm 目录字面零命中门随 3.9 整目录退役兑现;本任务摘掉静态注册表本体。
- [x] 3.2 `Slot` 枚举 + 分区账本(D19/D8):VM 侧
      `enum Slot { Center, Left, Bottom, Right }` **四值镜像库的
      `DockPlacement`**(`From` 一对一;当前无签族指向 `Bottom`)与 per-slot
      `SlotLedger { members: IndexSet<TabKey> }`;**TabsVM 仍是一个实体**,
      三个 surface 共订阅它;`TabKey { kind, key }` 不含槽位、不含句柄;
      验证:新增无头测试断"族间同串不撞、族内去重、跨槽同键不重复"、
      以及"无关槽位差集为空 → 零 dock 调用"(center-tabs 场景)。
      —— **注(3.2/3.3)**:`domains/tabs.rs` 落 `Slot/TabKind/TabKey/SlotLedger/
      TabsVM`(indexmap 入 VM 依赖;`reconcile` 幂等破"remove→on_removed→
      回写"递归);无头 3 条:族间同串不撞·族内去重·跨槽同键拒·回边只摘
      不在场者·关签两次无害的数据面。零 dock 调用面在 3.3/3.4 接线后补。3.3 另落 `plan`/`apply_to_site`
      纯函数(VM crate)与三条性质测试(一致→空编辑、对齐不动点、
      Remove 先 Add 后按账本序);壳侧 dumb apply 的"四操作"实为三
      (`move_panel` 明确不经对齐)+ typed 摘除闭包,见 D22 实施补记。
- [x] 3.3 纯 `plan(members, &PaneTree) -> Vec<TabEdit>` 与 dumb `apply`
      (D21):`plan` 零 window 零 gpui;`apply` 只调库的四个公开操作
      (`add_panel_view`/`remove_panel`/`move_panel`/`select_panel`);
      验证:两条性质测试 —— `align(align(x)) == align(x)`、
      现场已一致时 `plan == []`。
- [x] 3.4 `TabSurface` × 3 + `Window::observe` 接线(D19):每 surface
      observe 自己那格账本并 align;**泵拍尾兜一次全量对齐**;
      订阅 `DockEvent::LayoutChanged` 回边:重读 `layout(slot)` 的 tree,
      与 members 对差回写 VM(幂等);`on_removed` 改投 TabsVM;
      验证:center-tabs 全部既有签序测试 + 新 spec 场景(用户关签 / 业务关签 /
      拖拽换位不被改回 / 关签两次无害)全绿;
      断言"一次中槽变更不唤醒左右 surface"。
      —— **注(3.4)**:`src/center/surface.rs` 落 `TabSurface`(构造点采
      D22 基线; `observe_in(tabs)` 驱动对齐 + `subscribe_in(dock)`
      LayoutChanged 唯一回边; 野签经 site 映射不可见, 左槽固定面板
      零波及; 中槽折叠门判据修正见 D22 补记)。拍尾兜对齐挂
      `poll_sessions` 尾(`align_surfaces`, 经 `cx.with_window` 拿窗口)。
      "不唤醒左右"以数据面(差集空 → 零编辑)+ surface 零动作断言钉;
      唤醒合并属 gpui 框架语义(实证 5)。
- [x] 3.5 五份开签抄本删除:4 张 dedup 表 + `sol_config_panel` /
      `log_viewer_panel` 句柄字段全部由 SlotLedger 取代;摘表从
      `retain(|_, id| *id != panel_id)` 改为按 spec 的 O(1) 删除;
      验证:`open_object`/`open_debug_section`/settings/log_viewer/
      solution_config 五条链路行为不变,签序测试全绿。
      —— **注(3.5)**:五表 + `sol_config_panel`/`log_viewer_panel`
      句柄字段全拆,开/关统一为 `open_tab/close_tab` 双入口(账本记/摘
      + align),测试侧改 `tab_open/tab_panel_id/tab_count` 读口,
      断言语义零改写;面板 `on_removed` 摘表臂清空(D20 回边唯一);
      `ServiceLayer::pump` 随 begin_open 轮询退役转 cfg(test)。
      换底(set_center)经 `rebind` 重绑 site,防对齐把旧底插回
      (`already_swapped` 挂账不变)。
- [x] 3.6 挂载对齐(D7):`ConsoleSurface` 对 SessionsVM 的 attach 判决与
      `components`/`sinks` 做差集 —— 建组件/换底/摘组件/销 sink;
      `AttachOk` 留在 SessionsVM 作为回执状态(不进任何载荷类型);
      验证:`embed_attach_mounts_component` / `embed_restore_*` 不改动
      断言即全绿;`embed_data_plane_bypasses_envelope` 原样绿(豁免镜像)。
      —— **注(3.6)**:SessionsVM `created/attach_results` 两队列升级为
      `pending_attach_submit`(IndexSet) + `attached`(IndexMap<sid,
      AttachOk>) 状态;三臂 = wants_submit 提交 / wants_mount 非破坏读 +
      ConsoleSurface.mounting 在途位防重 kick / finish_mount+note_live
      销账与收缩。AttachOk 留 VM 状态面, 零载荷类型改动;
      两条无头测试(单趟提交、投影收缩清场)。
- [x] 3.7 焦点边沿触发(D22):`TabSurface { applied_active: Option<TabKey> }`;
      仅当 tree 的 active 翻转时交焦一次(组件在场交 `input_focus`,否则交
      面板 handle);验证:one-step focus 与 Keystrokes-follow-active 既有
      测试全绿;**新增**场景测试:焦点在表单输入框时,无关对齐不得抢焦。
      —— **注(3.7)**:`unrelated_align_keeps_form_input_focus` 落地并
      当场抓到"回边交焦跨槽抢焦"真 bug (修正记入 D22 实施补记);
      `applied_active` 基线在构造点采, 首见不交焦。
- [x] 3.8 状态归位(D6 收敛型):`notice` / `save_error` / repo 徽标等
      TerminalApp 字段迁对应 VM(状态不走队列);`theme_preference` 建
      ThemePrefVM,主题应用做"比对已应用值"翻转门;`copy_enabled` 按 D16
      留 shell 本地且菜单走 render 内派生重建;验证:红条、门控、Copy 灰显
      与主题热切既有测试全绿(`theme_switch_hot_redraws_console_without_restart`
      不得改断言)。
      —— **注(3.8)**:`BusHealthVM { queue, notice }` 承接根级 notices
      队列(根字段退役, pump/域 on_event 全指向 `bus_health.queue`)与
      红条显示位(`TerminalApp.notice` 字段拆除);
      `pending_select` 归 SessionsVM(D22 注兑现: 判决侧, 焦点执行仍在
      surface);`save_error` 早在 2.6、ThemePrefVM 翻转门在 2.10、
      repo 徽标本就是投影派生读、`copy_enabled` 按 D16 留 shell。
      测试侧仅替换读路径, 断言零改写全绿。
- [x] 3.9 `src/property_detail_manager/` 拆分退役(D11):handler 注册表 +
      editor_panel / md_panel 迁 `src/center/`;开签编排入 SlotLedger;
      验证:`cargo grep property_detail_manager` 零命中,viewer 测试全绿。
      —— **注(3.9)**:目录整体消失 —— editor_panel/md_panel 随文件迁移,
      `OpenObject`/`active_center_panel_id` 并入 `center/mod.rs`,
      旧 tests 大块解套迁 `center/tab_tests.rs` (gpui 签序测试群断言
      零改写);`src/**` 字面 grep **0 命中**(含注释)。开签编排已由
      3.5 账本承接,本批仅补"目录退役"这半边。

## 4. 测试分层、收尾与生命周期定案

- [x] 4.1 首批域(missive/lua/cpp)断言下移 view-model-layer 无头测试:
      `root.pump_once()` + stub 服务驱动 corr 配对/握手补发/陈旧丢弃;
      验证:主 crate 对应 debug 测试瘦身至壳层冒烟,新旧两套同断言语义全绿。
      —— **注(4.1)**:VM 落 8 条无头域测试 (lua 3: corr 配对/陈旧静默/
      快照整包替换; cpp 2: 配对+丢陈旧、lua/cpp **台账按域隔离**——D21
      "不拆"的反证面; missive 2: 在途配对序号单调、changed 不推 debug
      结果) + `pump_once_resends_watches_after_available` (bootstrap 真
      服务 + 轮泵等六域 watch 守卫置位, 握手补发的 crate 级钉)。主 crate
      debug 测试群**保留**——其本体是宿主缝+渲染 (壳层位), 台账语义以
      VM 批为权威源, 无整段可删。
- [x] 4.2 其余域(sessions/solution/asset/workspace/config)断言下移;
      签族断言以 `PaneTree` 为假面下移(D21);主 crate `open_app` 样板
      收敛为一份共享 helper(消 debug 本地副本);验证:app.rs 测试模块
      行数显著收缩且全套绿;共享样板唯一。
      —— **注(4.2)**:solution 台账四臂 (load 队列不算成功/失败按
      action_id 路由/成功入自关队/类型错配点名) + git 徽标 badge_key
      归一 + label 同源; asset 镜像整包替换; config route_error 配对
      (`on_route_error` 转 pub(crate) 供根级测试直驱)。workspace 族
      早在 2.6/2.8 齐备。`src/test_kit.rs` 落地: open_app 空态钉/
      sized 变体/boot_history hermetic 钉/center_tabs/console_id/render
      —— 九份 open_app 副本改一行委托 (menu_tests 曾被贪婪正则咬坏已
      回滚重做), app.rs 本体不动 (原始样板即其 tests)。测试行数净减
      ~180, 断言零改写; 593/0 零 unused 警告。
- [x] 4.3 真 dock 冒烟 3~5 条钉库语义:`InsertTarget::Tabs{ix: None}` 尾插、
      单签 + `title_bar()==false` 不画标题栏、关签回边落账;
      验证:这几条在无头层无法覆盖,须在 headed/`TestAppContext` 下绿。
      —— **注(4.3)**:`src/center/dock_smoke_tests.rs` 落地 4 条最小
      面板冒烟 (TestAppContext + 真 DockArea):①尾插保序且新签默认
      activate ②单签 `title_bar()==false` 标题不进渲染树 / 第二签起
      tab 条 ③remove 发 LayoutChanged 且摘中留序 + 二次 remove 不改
      树 ④move 换序后尾插不改已搬位次 (拖拽不被打的库侧前提)。
      Smoke 面板内容体与 tab 标题分离观测 (test_text 口径), 首轮就靠
      这个区分出"标题来自条还是内容"的归因坑。
- [x] 4.4 VM 生命周期 spec 场景测试:签关闭→在途回执仍配对、重开接续镜像
      不重拉(切换语义按 D13 不在本 change 验收);验证:`view-model-layer` 的
      "An in-flight operation outlives its originating view" 与
      center-tabs "A user close drops the ledger entry" 各有对应测试。
      —— **注(4.4)**:新 `crates/view-model-layer/tests/lifecycle.rs`
      集成位 5 条 (D27 预留的 tests/ 目录兑现):solution/lua/missive
      在途回执配对比面板存亡更晚到达仍落账零丢失、关签两次无害
      (reconcile 重放)、拖拽换位 plan 恒空 (次序归树公开面再钉)。
- [x] 4.5 依赖清零与审计(D2/D24):VM crate 出 `types` re-export(AssetKind
      等契约类型)+ `root.spawn_sink() -> SinkRef` 不透明句柄;主 crate
      Cargo.toml 删 `kameo` / `service-manager` / 六个服务 crate 依赖,
      全部 import 改走 `view_model_layer::types`;`src/service_layer.rs`
      及转发薄壳删除;验证:`cargo build` 通过即证明总线类型编译期不可达,
      `cargo test` + `cargo clippy`(workspace lint 门)全绿。
      —— **注(4.5)**:主包 Cargo.toml 删 `kameo`/`service-manager`/
      六服务直连, 生产面只剩 `view-model-layer`+`gpui-kit`+
      `pi-shell-rs`+基础设施 (contracts/service-config/logging 非六
      服务之列, 保留);`src/**` 前缀替换 19 文件, 直连 use 残留 0;
      SinkRef+submit_control 下沉、embed sink 探针迁门面 (详见 D2
      实施注记)。`cargo build` (dev+release) 通过即总线类型编译期
      不可达的证明。
- [x] 4.6 全链路手动验收(headed):开工作区→建 solution→起 agent→attach
      挂载→开 .rs/.lua/.md 签→拖拽换位→关签重开→主题热切→Settings/log
      viewer→missive 收发;确认无 double-lease panic、无半帧闪烁、
      无签序被改回、表单输入焦点不被抢;验证:人工过检 +
      `log_viewer`/debug 控制台无新增 error 级日志。
      —— **脚手架已备 (2026-12-03, 待人工过检)**:`Docs/acceptance-4.6.md`
      为逐条清单 (A 启动关卡 / B 打开编排 / C 签行为含**拖拽不被搬回**
      与**关签重开** / D agent+attach 含决策 14 的【旧账】标注 /
      E 主题含钉住态对齐不回跳 / F 右槽 / G 焦点专项三坑复现 /
      H 自动体检);`scripts/acceptance-check.sh` 扫日志硬失败面
      (panic / double-lease → 退出码 1;window not found / ERROR /
      attach 失败 → 人工确认)。脚本以合成日志双路自测过。
      本任务**由人执行**, 勾选权在验收者。
      —— **过检记录(2026-12-03, 用户实跑 `cargo run` 判定"看起来没什么
      问题")**: 启动/打开/建会话/attach/签操作/主题全程无 panic、无
      double-lease。H 段自动体检在**修正脚本路径后**实跑通过(硬失败面
      零):panic 0、double-lease 0、attach 失败 0、WARN 0。唯一 ⚠ 是
      `window not found` ERROR 1 条 —— 经查 15 个历史日志中 **28 处**、
      最早 2026-11-29(本程之前),判定**既有债**(`launcher::handoff`
      已用 32ms 延后兜底, 上游 log_err 非致命),记入验收文档"已知旧账"表。
      脚本初版两处路径猜错(目录名误为 `com.balabala/<app>`、扩展名误为
      `.jsonl`)导致 H 段一度实际未跑 —— 已按 ProjectDirs 实况修正并复跑,
      教训:体检脚本必须用真实产物自测, 不能只靠合成样本。
      另记既有债: kameo 数据面 INFO 淹没日志面(~1200 行/启动), 挂
      `Docs/pending-decisions.md`, 本 change 不修(属可见行为变更)。

## 5. 推迟批次(裁示 B′, 2026-12-02)

> **与状态迁壳同批(4.x 期落)**:下列任务的"注入句柄 / 删现读"依赖域状态
> 进 `Entity` —— 与 task 1.5 同一堵墙(零 gpui 纯测试连 App 都没有)。
> 状态迁壳(ServiceLayer 方法穿 cx + 纯测试改写)与本批一次性落,
> 归档前兑现 spec "视图只经注入的 view-model 取数"。
>
> **施工图已定(2026-12-03, design D29)** —— 体量实测:185 处
> `service_layer.<域>` 访问点 + `service_layer.rs` 2360 行含 293 处
> 纯测试引用。三条关键裁定:①**不写 `XxxShell` 包装** ——
> `Entity<T>` 只要求 `T: 'static`,域 VM 直接当实体
> (`cx.new(|_| SessionsVM::default())`,先例 = 3.2 的 `tabs`);
> ②pump 拆 `root.drain()`(transport 三件事 + `watch: Domain->bool`
> 归 root)与 `shell.dispatch(batch)`(空桶零唤醒 + 本域 notify);
> ③`service_layer.rs` 纯测试保留但改直构域 VM(更纯, 非重写)。
> 逐域顺序 lua/cpp → missive → solution → asset → sessions →
> theme_pref → workspace → bus_health, 每域一提交。
> **进度(2026-12-03 第二轮): 六服务域已全部迁入实体壳(施工图核心步)**
> —— `ViewModelRoot` 不再持 `sessions/solution/asset/lua/cpp/missive`,
> 六域状态住在 `ServiceLayer` 的 `Entity<XxxVM>`(生产) / 同名纯值字段
> (测试)。落地与唤醒在 `ServiceLayer::dispatch(cx, batch)` 单点:
> 空桶 `continue` ⇒ 无关域零唤醒成为结构事实; `with_*_mut` 内显式
> `cx.notify()` 兑现 R4。**两态同签名**是本轮的关键裁定 ——
> `foo(Some(cx))`(生产)/ `foo(None)`(测试), 因为本 crate 的生产代码在
> `cargo test` 里同样要编译, `cfg` 分裂签名会当场炸。
> watch 握手守卫收拢到 `root.watch`(D25: 握手是 transport 事实);
> route_error 改各域 `note_route_error` 自查(corr 全局唯一 ⇒ 台账互不
> 相交, 试配顺序不影响结果)。回归 602/0, `cargo build` 零告警。
>
> **剩余**: workspace/theme_pref/bus_health 三域仍是 root 字段(5.5 的
> BusHealthVM 实体化 + 脏门未动); 5.1–5.4 的视图注入(删 `service_layer`
> 现读)未动。
> 编号已改 5.x(原 2.x)以消除校验告警;源码注释中的旧引用同步改写。

- [x] 5.1 `solution_overview` 改注入(原 2.1) SessionsVM/SolutionVM 句柄:删除渲染时
      `app.service_layer.sessions_view()`/`repo_badge()` 现读;验证:
      solution-overview 既有行为测试(行点击折叠、徽标跟随 git 结果)全绿。
      —— **过检(2026-12-03)**:新增 `OverviewHandles { sessions, solution }`
      构造期注入, `snapshot()` 与徽标回填改走 `handles.sessions_view` /
      `handles.repo_badge`;两口**两态同签名** —— 生产读注入实体, 测试构建
      读 shell 组合(纯值字段), cfg 收口在 `TerminalApp::new` 一处装配点
      (与 ServiceLayer 的两态字段同款裁定)。`ServiceLayer::repo_badge`
      随之降为 `#[cfg(test)]`(生产渲染不再经门面现读)。行为测试全绿。
- [x] 5.2 `solution_config` 表单签改注入(原 2.2) SolutionVM:删除 `tree_view()` 直读;
      inflight/error 乐观态迁为 VM 状态;验证:panel_tests 表单流测试全绿。
      —— **过检(2026-12-03, 两步)**:①乐观态 `sol_config_inflight` /
      `sol_config_error` 自 `TerminalApp` 迁 `SolutionVM`(提交臂、poll
      消费臂、"打开即清陈错"全改 `solution_of`/`with_solution_mut`);
      ②`prechecks` 的 `tree_view()` 现读删除, 改读注入句柄。②需要一条
      新管道 —— 面板由 `center::registry` 的**静态 `build`** 构造, 而 build
      跑在 `TerminalApp` 的 update 租约**内**(此刻读 app 即 panic), 故
      句柄必须在装配期克隆下发: 新增 `DomainHandles`(九域全备),
      `shell::build` / `TabSurface::new` / 面板构造器逐级传递。
      panel_tests 表单流测试全绿(603/0)。
- [x] 5.3 **六条**宿主缝重接(原 2.3) VM 句柄(D9):Asset / Missive / MissivesDebug /
      Lua / Cpp / ClangdConfig 的 `App*Host` 改持 `Entity<DomainModel>`;
      trait 签名与 lua/cpp/missive/asset 各 crate 零改动;验证:debug 的
      lua/cpp index 测试(set_roots/search/bind 链路)全绿,
      `grep "service_layer" src/shell/mod.rs` 非测试代码零命中。
      —— **过检(2026-12-03)**:六条 `App*Host` 各持 `DomainHandles`,
      读口全部改走句柄(asset_view / missive_view / missive_debug_result /
      lua_view / lua_hits / cpp_view / cpp_hits / workspace_path);ask 侧
      收进 `TerminalApp` 的七个 `submit_*` 薄包装 —— 宿主仍只认 app 的
      公开方法(窄缝原则不变), 但 shell 里不再出现服务门面字面。
      附带:`SectionFactory` / `settings::PanelFactory` 各加第四参
      `&DomainHandles`(工厂跑在 TabSurface 上下文、读根即 panic, 句柄只能
      由调用方下发), 11 处工厂签名跟进。`grep service_layer src/shell/mod.rs`
      = **0**;lua/cpp index 的 set_roots/search/bind 链路测试全绿。
- [x] 5.4 `missives`/`asset` 右槽面板改注入(原 2.4)各自 VM;`shell/mod.rs` 删除
      service_layer 穿透 import;验证:`grep -l "service_layer" src/shell \
      src/solution_overview src/solution_config src/log_viewer src/settings \
      src/property_detail_manager` 非测试代码零命中。
      —— **过检(2026-12-03)**:asset/missives 右槽面板的宿主经
      `shell::build` 拿到句柄(5.3 同批); solution-overview 的
      workspace / tree / save_error / notice 四处现读改走句柄
      (`workspace` / `tree_view` / `workspace_save_error` /
      `bus_health_notice` 读口); solution_config 的行内错误读写改走
      `solution_form_error` / `clear_solution_form_error`(TerminalApp 持
      `domain_handles` 字段供其自身方法用)。六处清单 grep 非测试命中
      **全 0**。
- [x] 5.5 BusHealthVM(D14)(原 2.5):每拍泵采样 `{pending, listener_backlog, states}`
      成 VM 状态,**并加脏门**(值未变不 notify);
      `src/debug/threads_pipeline.rs:77-78` 的 `manager.pending_count()`/
      `listener.len()` 直读改读注入句柄,`#[cfg(test)] OVERRIDE` 注入缝退役
      为无头喂 root;验证:debug-console 的 pipeline/threads 测试全绿,
      新增断言:连续两拍采样值相同 → 观察者只被唤醒一次。
      —— **过检(2026-12-03)**:①`sample_bus({pending, listener_backlog,
      states})` 每拍在 `poll_sessions` 落位, 脏门在 VM 内 (逐项同值返回
      false ⇒ 调用方不 notify) —— notify 的同轮去重只吃同拍重复, 不吃
      跨拍同值, 脏门补的正是后者;②`threads_pipeline` 的
      `manager.pending_count()`/`listener.len()` 直读**已删**, 五项真源
      改 `BusHealthVM` 快照 (面板不持 transport/listener 句柄, 兑现
      spec *Debug introspection also goes through a view-model*);
      ③`cfg(test) OVERRIDE` 静态注入缝**退役**, 测试改 `feed()` 无头喂
      VM (喂完立刻渲染, 中间不泵 —— 泵会用真值覆盖 pending/backlog);
      ④新增 `identical_consecutive_samples_do_not_wake` 无头断言 (首拍
      翻转 / 同值二三拍不唤醒 / 任一项变化即唤醒)。环境拍
      (threads/dropped/sessions) 仍由 section **可见时**回灌 —— OS 查询
      按 spec *sampled only while the section is visible* 不得进泵;
      pipeline/threads 三阶段测试全绿。

## Workflow follow-up

- archive 前:确认 `view-model-layer` / `center-tabs` delta 与实现一致,
  运行 `openspec validate`;归档时同步主 specs。
- **挂账(本 change 不修)**:首次挂载的换底 `set_center` 是整槽置换,
  会连带摧毁已开的 viewer 签(design.md Risks 末段)。候选修法:定点替换,
  或取消换底这一步(`already_swapped` 分支可掎为换代残留)。→ 同步记
  `Docs/pending-decisions.md`。
- 实施中需回来收口(✅ 2026-12-03 已收):
  - `already_swapped` **不是残留** —— 首次换底的在途守卫(dispatch 时点
    快照, 拦 `set_center` 与 `console_panel` 回写两处), 候选修法 2 落地后
    才可删;
  - `TabKind::steals_focus` 位 (D22 预留) **决定不加** —— 焦点移交是挂载点
    的显式一步焦点 (D10, 动作), 不是签的固有属性; 加成数据反要维护
    "字段 ↔ 实际动作"一致性。
  - `set_center` 整槽置换挂账 → `Docs/pending-decisions.md` 新节(含两条
    候选修法与验收口径)。
