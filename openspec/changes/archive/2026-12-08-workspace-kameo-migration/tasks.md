# Tasks

> **验收总纲：行为零变化 = 测试期望值零改写。** 驱动缝/subject 绑定按新
> 观测面适配（asset 试点"泵滞后断言换代"先例）；每处适配在本文件对应任务
> 下记一行例外口径（旧断言 → 新断言 → 语义等价理由）。apply 期逐条 diff
> 审计，改写期望值即回退该处方案。

## 1. 共享词汇与编译基座（D7）

- [x] 1.1 `SessionId/SessionStatus/SessionInfo/SessionView/SessionsChanged/CloseReq/KIND_CLOSE` 七件迁 `contracts::shared`（依赖闭包已核，std-only 自包含），agent-service `contract.rs` 原路径 `pub use` re-export。验证：`cargo build --workspace` 零错误，全仓既有 `agent_service::contract::…` use 路径零改写，`cargo test --workspace` 全绿（纯编译面移动，断言零触碰）。
- [x] 1.2 workspace-service `Cargo.toml` 增 kameo 0.22.2 / arc-swap（版本与 features 对齐 asset-service 同款注释纪律），contracts 依赖已有。验证：`cargo build -p workspace-service` 通过；`cargo tree -p workspace-service` 无 agent-service 边（D7 备选被否的结构性兑现）。

## 2. 服务 actor（D2/D3/D4/D9/D11）

- [x] 2.1 `service.rs` 拆 `service/`（mod.rs actor 壳 + 状态核 + offload + tests），`SolutionService` → `WorkspaceService`；typed Message 同居 `contract.rs`（`Open`/`OpCall`/`Watch`/`TreeChanged`/`GitOpFinished`），旧 KIND 常量与 Envelope `handle()` 入口退役；工厂改 actor 适配壳（`workspace_service_factory` 签名不变，`attach_actor`/`actor_handle` 每实例槽）。验证：服务侧 22 测试直驱 actor 状态核全绿（期望值零改写，subject 绑定适配记例外）；`rg "KIND_LOAD|KIND_ACTION|KIND_SOLUTION|solution\.(load|action|watch|reply|tree_changed|git_op_finished)" crates/ src/` 生产零活残留。
- [x] 2.2 `Open(path)` 合一 handler：probe（marker 校验 offload）+ load 串成一段，`Result<TreeSnapshot, OpenError>` 经嵌入式 oneshot 直答；probe/load 失败文案逐字保留（"does not exist"/"has no workspace marker"/corrupt/解析失败）。验证：服务侧新增 open 单 ask 用例（成功落树 / marker 缺失 / corrupt / solutions 解析失败四臂），失败臂断言无部分树、文案与旧 `probe_open`/load 失败逐字一致。
- [x] 2.3 git offload 改自投回环（阻塞池纪律不变，`spawn_task` → actor 自投，满即 try-send 失败留痕重投）；watch 握手改 PushPort（记订阅者 `ActorRef`）；`GitOpFinished{action_id, statuses, reason}` typed notice。验证：既有 git 门控/完成事件用例全绿（完成通知不依赖已结清回执——spec MODIFIED 场景逐条）；新增"offload 不在 actor 执行流"用例（asset offload_tests 同款）与自投满即失败留痕用例。
- [x] 2.4 操作 `OpCall{op, reply}` 嵌入式回执：accepted 即答（git 类秒回 accepted），调用方持截止；操作失败臂（worktree 门拒绝/节点不存在等）文案逐字。验证：服务侧操作回执用例全绿；新增 oneshot 超时点名用例（门闩 actor 确定性驱动）与服务停 → 在途 ask 回空用例。

## 3. VM actor 与打开编排（D2/D5/D6/D8）

- [x] 3.1 `WorkspaceVM` 自 vml `domains/workspace.rs` 迁 `workspace-service/src/vm/`（actor + 快照/命令/效果/计数），`worktree_gate` 判决与测试随迁（vml `domains/solution.rs` 退役）；arc-swap 版本化快照携带今天在屏观测面（ws_view/行徽标/表单乐观态/open_failure/in-flight 标志）；`tree_view_override` 单源缝随迁 `cfg(test)`（跨 crate 缝按 asset 先例 feature 化如需）。验证：VM 14 + lifecycle 5 + gate 测试随迁直驱全绿（期望值零改写）；vml 对 workspace 纯再导出，`view_model_layer::WorkspaceVM`/`types::solution` 读口路径不变。
- [x] 3.2 打开编排合一：VM `Open` 命令 `gen++` + spawn 任务 ask `Open(path)` 持 5s 截止 → `OpenOutcome{gen}` 自投 → 代际守卫（陈旧即弃不弹框不落树）；服务句柄未就位自持 50ms tell-after 重试、死线内重试过线点名；`LoadState/LoadEpoch/open_now/note_probe_*/note_submitted/next_try/note_expired` 全链删除。验证：latest-wins 用例（两次 open 陈旧不弹框——spec ADDED 场景）、死线点名用例（门闩 actor）、重试期不弹框用例；旧 `advance_open` 泵拍时序断言换代逐条记例外口径。
- [x] 3.3 操作台账蒸发：VM 侧 corr→action_id 台账、`load_results` corr 集合、`note_route_error` 配对臂删除，操作改 OpCall ask（spawn 任务持截止）；`OpenLanded{path}`/`Fatal{msg}`/`Notify` 效果队列（清场在 VM open 落地 handler 内判决+发信，B2 零状态写入语义不变）。验证：操作/notice/徽标用例全绿；效果队列用例（OpenLanded 恰一次、Fatal 不落在 update lease 内——shell 侧断言）。
- [x] 3.4 共存期桥接：dispatch sessions 归组点增 typed `SessionsProjection{view, gate_keys}` 扇出臂（canon 键仍在 shell ingestion 边界算，raw 字段不动）；`clear_all_sessions` 保留 `Arc<Router>` + `CloseReq` envelope 边（D6）。验证：双订阅用例（树 × 会话 join 终态一致）+ `switching_workspace_clears_old_sessions` 端到端全绿；worktree 门用例（canon 比较键、行 id 锚点）零改写；扇出臂不经过 SessionsVM（P1 结构自查：VM↔VM 数据转手 grep = 0）。

## 4. GUI 接线与退役面收口（D8/D9/D10）

- [x] 4.1 `WorkspaceDomain` handle（snapshot/version/commands/effects/counters）+ 装配期 `actor_handle` 直注 + STATE_CHANGE→Available 换绑；workspace wake watcher（16ms 版本号两道门）；`begin_open` 改命令出口，`commit_open` 编排退役（shell 效果边界执行 MRU push/cpp watch IO）；`surface_fatal` 仍在 lease 外。验证：app.rs 打开链集成测试（startup/switch/reload 失败、confirmed_creation、two_begin_opens）改 wake/advance_clock 驱动全绿；wake 竞态用例（版本落在 wake 与 paint 之间不丢）。
- [x] 4.2 退役面收口：`InboundBatch.solution` 桶 + drain 归组臂 + `WatchLedger.solution_watch_sent`、`service_layer.submit_solution_load/take_load_result/abandon_load`、`with_workspace_mut` 写口、`notify_panels` workspace 分支、app.rs `probe_open`/`advance_open` 删除；workspace 读口改快照。验证：`rg "InboundBatch.*solution|submit_solution_load|take_load_result|abandon_load|advance_open|solution_watch_sent" crates/ src/` 零活残留；`cargo test --workspace` 全绿。
- [x] 4.3 挂账裁定落地：`sync_asset_registration`/`sync_missive_workspace` 保留 shell 同步点，触发改 workspace 快照版本变化（O(1) 投影比对纪律原样，投递失败不记 last_handoff 自愈原样）。验证：`workspace_open_registers_projects_into_manager`/`switching_workspace_replaces_registration` 全绿（期望值零改写）；注册/绑定命令不经 WorkspaceVM 转手（D8 裁定自查）。
- [x] 4.4 观测面：BusHealthVM `actor_counts` 补 workspace 一对，debug 第六行按域展开；投递失败/ask 超时落 logging。验证：BusHealth 采样用例含 workspace 计数；mailbox-full fail-fast 用例（VM 信箱满即败不等待——spec service-routing 既有场景的本域兑现）。

## 5. 全量验证与审计

- [x] 5.1 断言 diff 全量审计：对照 HEAD 逐条核对测试期望值零改写，驱动缝/subject 适配例外逐条记入本文件（任务号 + 旧 → 新 + 等价理由）；新增用例清点（模板件 + spec ADDED 四场景）。验证：例外清单完整、无未记录的期望值改动；改写期望值处回退方案。

  **例外清单（apply 期实录; 期望值零改写, 驱动缝/载体适配逐条如下）：**
  1. 服务测试 `temp_ws` 补 `create_workspace_files`（marker）—— probe+load
     合一（D2）后测试根须是合法工作区；断言值不变。
  2. envelope 驱动 → typed 命令（`drive/ask_env/last_reply` → rig 的
     `open/op/get_tree` + `MsgLog` 事件镜像）—— 服务 22 测试断言体零改写；
     `KIND_*` 保留为测试本地常量（形状保真）。
  3. 测试注入命令同步化（`ask_sync` 缝）：`set_workspace/tree/sessions_for_test`
     阻塞等落态 —— "注入后立即读"旧形态保真（生产命令仍异步）。
  4. wait 助手补一拍 poll（pred 真后）—— 效果先于 publish 的序一致性兑现，
     壳半边（历史/注册）与断言同拍落定。
  5. `tab_auto_close`：`inflight` 改异步后为瞬态 → 等待改钉终态（签自关），
     断言语义（路由按 action_id 自关）不变。
  6. `sol_action_sends` 计数 → `workspace.counters().op_sends`（domain 命令口
     同步计数, asset 同款）；门判据（0 拦/1 放）不变。
  7. 退役机制断言随机制删除（非改写）：`load_epoch`/stale-epoch-commit/
     `solution_watch_sent`/kind+corr 信封形态/`type_mismatch`（typed 结构性
     成立）/`load_results` 队列（打开收口改 `open_failure`）—— 等价新钉：
     latest-wins、死线点名、退役 kind 不死信、open_failure 静默收口。
  8. 载体换（同语义）：`.workspace.X` → `workspace_of(None).X`（快照克隆）、
     门键断言 → `gate_projects_of` 纯函数直测（含 raw 不动不变量）、
     git/route_error layer 测试 → 等价可观察行为（效果点名/退役面）。
  9. `one_projection_lands_in_both_vms`/`control_reply` 随迁 vml lifecycle
     （跨域双订阅钉）；workspace 侧驱动缝换 `set_sessions_for_test`。
  10. 文案口径保留："不可达"/"未响应"/"拉取失败"/label 点名逐字（新死线
      点名用例 120ms 缝真开火）。
- [x] 5.2 门禁与对照：`cargo test --workspace` 全绿（基线 650 + 新增钉）；`cargo clippy --workspace --all-targets --locked` exit 0、warning 不超基线 174；print 守门不退；`openspec validate workspace-kameo-migration --type change` 通过；HEAD worktree 四组场景对照（打开失败链/注册替换/清场/git 门控）双侧一致。验证：命令输出留痕，任一红即修。

## Workflow follow-up

- 归档（`/opsx-archive`）：sync workspace-service delta（MODIFIED 2 + ADDED 1）进主 spec，复验后归档。
- 后续另立：阶段 3 `agent/sessions` 迁移（pi-N 归位、attach/焦点、D5 桥升级直订、D6 router 边改 typed）；workspace view 搬 crate 结构票（宿主缝解耦）；阶段 4 删 Router 大杂烩、vml crate 消亡。