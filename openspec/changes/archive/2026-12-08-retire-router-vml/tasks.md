# Tasks

## 1. 词汇归位（两叶先行）

- [x] 1.1 `Payload` 迁 `contracts`（workspace `action_args` 与消费方
  零改，仅 import 换源）；`bootstrap_warn` 迁 `logging` 自持（全仓唯一
  stderr 豁免点语义不变）；
  **验证**：`cargo check --workspace` 通过，`rg "service_core" crates/
  workspace-service/src/contract.rs crates/logging/src/` 只剩归位注记。

## 2. 六服务直起面（新旧并存，D2 模板）

- [x] 2.1 asset 先行：`spawn_service(&Handle, on_crash) -> Result<ActorRef,
  String>`（有界信箱 + PreparedActor + 裸 spawn + Panicked→`on_crash`
  监视，纪律逐字）+ 直起新钉（成功 → 句柄可用、模拟 panic → 回调必达）；
  **验证**：`cargo check -p asset-service`、`cargo test -p asset-service`
  全绿。
- [x] 2.2 其余五服务（agent/workspace/lua/cpp/missive）同形换代；
  agent 的测试可检视工厂缝随签名等价保留（登记按 root 隔离语义）；
  **验证**：五 crate `cargo check -p` 与既有测试全绿（域期望值零改写）。

## 3. 主 crate 装配换代

- [x] 3.1 `src/actor_runtime.rs`（LayerRuntime 语义原样：1 worker /
  shutdown_background Drop）+ `src/service_registry.rs`（两态
  `Available/Error`、`mark_*`/`snapshot`、无 gpui 可无头测）+ 新钉
  （直起成功 → available、模拟崩溃 → error 且无自动重起、删除仅从
  error、关窗钉随迁）；
  **验证**：新模块单测绿，`cargo check --workspace` 通过。
- [x] 3.2 `ServiceLayer::bootstrap` 重写：actor_runtime 创建 + 六服务
  `spawn_service` 直起（注册 registry）+ 域 spawn 句柄直注 + agent
  PushPort 双直订 + `WatchLedger`/`SessionsClosePort`/`CtrlOp` 归位
  （re-export 改直取）；无 listener/无订阅时序补给/无 drain；
  **验证**：`cargo test --bin balabala-agent-gui bootstrap`（重写后的
  直起钉）绿；`rg "\.drain\(\)|new_mailbox|subscribe_state" src/` 空。
- [x] 3.3 门面 import 全仓改道：`view_model_layer::types::…` → 服务
  crate/本地模块纯前缀替换（≈30 文件）；
  **验证**：`rg "view_model_layer" src/ crates/` 空（除将删 crate 自身），
  `cargo check --workspace` 通过。
- [x] 3.4 域 VM 与小件归位（design D5 表逐件）：TabsVM → `src/tabs_vm.rs`、
  ThemePrefVM → `src/theme_preference.rs`、BusHealthVM →
  `src/service_layer/bus_health.rs`、project 胶 → `src/project_model/`、
  SinkRef → `agent_service::pairing`、`push_notice/Notice` → shell helper；
  **验证**：`cargo check --workspace` 通过，归位件消费方仅前缀改道。

## 4. 唤醒面收缩与 BusHealth 换血（D6）

- [x] 4.1 `poll_sessions` 收缩：envelope 入站/notice 回灌臂删除，保留
  50ms 拍 + 各域 VM 效果直取 + sessions 版本门 notify；`ask_core`/
  `CorePing/CorePong`/core.fake 面删除；
  **验证**：`rg "CorePing|ask_core|KIND_STATE_CHANGE|KIND_ROUTE_ERROR"
  src/` 空；sessions/效果相关既有测试绿。
- [x] 4.2 BusHealth 换血：`sample_bus(pending, backlog, states)` →
  `sample_states(&registry)`（pending/backlog 字段删），采样归 threads
  section 可见时路径（与 `sample_env` 同门同脏门）；threads 六行文 →
  四行文（`pending=`/`listener积压=` 行删）；threads_pipeline_tests 随
  行文适配（spec 授权驱动缝）；
  **验证**：`cargo test --bin balabala-agent-gui threads` 绿；新钉 =
  采样源 registry、行文无 pending/积压。

## 5. 删除面与审计

- [x] 5.1 删五 crate（service-manager / service-plugin / example-plugin /
  service-core / view-model-layer）+ `contracts::demo` + 六服务旧面
  （`impl Service` ×6、旧 factory、asset `SPAWNED`、testkit/service
  tests 的 service_core 面）+ 主 crate 死码；
  **验证**：Cargo.toml/lock 清面；`rg "service_core|service_manager|
  view_model_layer" src/ crates/` 空（logging 归位注记除外）；`cargo
  build` 零警告。
- [x] 5.2 **期望值零改写审计**：机制测试删除逐条入清单（service-manager
  flow_tests/supervisor/catalog/router/loader/example_plugin、core echo、
  vml bootstrap_tests、service_layer catalog/states 翻转/ROUTE_ERROR/
  ask_core 组）；域测试仅 import/构造缝适配；**例外逐条记本节清单**；
  **验证**：`git diff HEAD -U0 ±assert` 对照 —— 域面幸存断言 560/0 全绿
  + 迁移钉逐字抽查在位；删除侧全部落入下方 A/B 两类。

  **例外清单（apply 期累积）**

  **A. 机制测试随机制删除（文件/组级）**
  1. `service-manager` 整册（flow_tests/supervisor/catalog/instance/
     router/listener/manager/scanner/loader/tests/example_plugin 集成）
     —— 目录/装载/路由/死信/超时/参与者面 spec REMOVED 对应。
  2. `service-core` echo/route/state/payload/envelope/contract_id 测试
     （crate 删除）。
  3. `service-plugin` actor/build/log_forward + `example-plugin` 集成
     测试（插件面退役，Q2 裁定）。
  4. vml `bootstrap_tests` + `types`/`project`/`sink` 附带测试（crate
     面清零）；**移植保真**：`tests/lifecycle.rs` ×7 → `src/
     vm_lifecycle_tests.rs`（断言逐字，7/7 绿）、`tests/sink_send.rs`
     探针 → `agent-service::pairing`（断言逐字）。
  5. service_layer：`bootstrap_loads_core_fake_and_subscribes`（→ 新钉
     `bootstrap_direct_starts_all_services`）；`asset/lua/missive/
     agent_service_loads_and_reports_state` ×4（→ 新钉 available 断言
     覆盖）；`disable_event_visible_to_gui_pump`（停用面退役）；
     `set_roots_unavailable_surfaces_named_notice`（disable 注入面退役；
     “注入失败点名”覆盖迁 `lua-language-service::vm::tests` + lifecycle
     服务缺位臂）；`contract_markers_are_distinct`（契约身份 spec
     REMOVED）；git_op ① envelope 注入块；workspace_failures 支3
     route_error 注入（spec REMOVED）。
  6. asset `actor_tests`：`factory_report_task_panics_on_actor_death`
     （→ `spawn_service_reports_crash_via_callback` 等价钉）、
     `factory_requires_and_uses_host_runtime`（工厂面退役）+ Capture/
     RtToken 桩。
  7. app.rs：`service_state_flip_reaches_gui_via_update_loop`（总线状态
     事件机制）；pi 协议测试 router-trace 块、theme 测试 trace 块
     （trace 面随 Router 死，断言前提消失）。
  8. funnel `src_scope_leaks_not_between_records`（with_src 插件 src
     作用域随宿主 sink 退役；`src` 字段恒 host 保留）。
  9. log_guards：log_forward 直写检查（插件面退役）；桥锚点插件图半边
     （→ host-only，测试改名 `tracing_log_bridge_enabled_in_host_graph`）。

  **B. spec 授权的期望值改写**
  1. threads_pipeline_tests：`pending=`/`listener积压=` 行断言删
     （spec debug-console MODIFIED：退役行不渲染）+ 新增“退役行不渲染”
     钉；known_snapshot actor 计数改六域键（可见拍全键落形，asset
     非零探测值不变）。
  2. bus_health dirty-gate：`sample_bus(3,7,…)` pending/backlog 断言删
     （字段随 Router/Listener 退役）→ `sample_states` 等价换血（首拍/
     同值/翻转语义保留）。
  3. log_guards：出口扫描面 service-core → logging（两处已知豁免钉）；
     service-plugin 扫描 → 全 crates 面；错误文案改指
     `logging::bootstrap_warn`。
  4. workspace tests 驱动桩：`Ev.corr: Option<service_core::Corr>` →
     `Option<()>`（`corr is None` 断言期望值零改写）。
  5. 采样/状态门驱动缝：missives states-wait、asset_overview
     poll 采样、app workspace-counts poll 采样 → 直起即 available /
     直喂采样口（断言值不变）；test_sessions 超时诊断删
     dead/pending/state_sent/events_seen 项（总线观测面退役），
     notice/watch 项保留。

  **C. 驱动缝适配（断言零改写）**：`bootstrap(&dir, None)` →
  `bootstrap(None)` ×21（scan_dir 面退役）；`manager.unload(asset_id)`
  故障注入 → `kill_asset_for_test()` 测试缝；states-wait 门 ×7 删
  （直起同步 available）；agent 会话工厂 cfg 两态改名
  `agent_session_factory`；log_guard 扫描路径调整。

  **D. 新钉清单（本 change 净增）**：`bootstrap_direct_starts_all_services`、
  `spawn_service_yields_usable_handle`/`spawn_service_reports_crash_via_
  callback`、`drop_returns_while_blocking_task_pending`（随迁）、
  service_registry ×4、`bus_health_states_sample_from_registry`、
  threads “退役行不渲染”、contracts payload ×2、vm_lifecycle ×7（移植）、
  sink 探针（移植）。基线：656 → **560**（−96 = A 类机制净减）。

## 6. 全量门禁

- [x] 6.1 `cargo test --workspace` ×2 全绿（机制删除后新基线记档：基线
  656 − 机制测试 + 新钉）；`cargo clippy --workspace --all-targets
  --locked` exit 0 且 warning 不超基线（160）；`cargo build` 零警告；
  `openspec validate --all` 通过（四 delta + retire_capabilities）；
  HEAD worktree 域面场景对照（六服务 VM/域集成 + debug threads + 面板）
  双侧一致；
  **验证**：以上输出留档，全部达标。

## Workflow follow-up

- 归档前 inline sync 四 delta：`service-routing`（退役，
  `retire_capabilities: true`）、`service-lifecycle`、`view-model`、
  `debug-console` —— 逐项复验后 mv 归档。
- 提交并推送（沿 `76a711e` 中文 commit 风格）。
