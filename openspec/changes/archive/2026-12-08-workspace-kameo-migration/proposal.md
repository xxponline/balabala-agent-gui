# Proposal

## Why

workspace 域（merge-workspace-domain 合并后的 solution+workspace 单域）是
actor 迁移表上继 asset/lua/cpp/missive 之后下一站、也是打开编排最重的
Envelope/Router 旧通路数据域（agent/sessions 为最后一站，阶段 3 另立）：打开编排是
probe 后台 task + submit 轮询 + 50ms 泵回执拉取的三段式（`LoadState` 状态机 +
epoch + corr 台账 + submit 重试闸），树变更/操作回执/git 完成事件全部经
Listener→泵→`InboundBatch.solution` 桶→dispatch 才到 VM。asset 试点与
clean-batch 已把模板（service/vm 整对 actor、三态出口、wake 协议、嵌入式回执、
分块自投、fail-fast 信箱）在四个域上验证完毕；本票照抄模板收尾 workspace 域，
把打开编排收敛成 `open(path)` 单 ask，删掉整套自定义消息簿记。这是
merge-workspace-domain design T4 乙定案的第二票。

## What Changes

- **workspace 域整对迁 kameo**（照抄 asset/clean-batch 目录与执行模板）：
  - `SolutionService` → `WorkspaceService` actor：状态核原样搬壳，typed
    Message 同居 `contract.rs`；git offload 改自投回环；watch 握手改 PushPort
    （记订阅者 `ActorRef`）；旧 Envelope 入口（`KIND_LOAD/ACTION/WATCH/…`）退役。
  - `WorkspaceVM` → workspace-service crate 内 actor（`vm/`）：arc-swap 版本化
    快照 / 命令信箱（try-send fail-fast）/ 效果队列三态出口；前台 16ms wake
    watcher 取代泵相位；`worktree_gate` 判决与测试随迁。
- **打开编排合一**：probe+load 收敛为服务 `open(path)` 单 ask（probe 的 fs
  与 load 同在服务 handler 内 offload）；VM 侧调用方持 5s 截止，**代际守卫
  取代 epoch**（latest-wins 语义原样）；`LoadState`/submit 重试闸/
  `advance_open` 轮询/`abandon_load` 销账全链蒸发。
- **自定义簿记蒸发**：操作 corr 台账改 `OpCall` 嵌入式 oneshot 回执（missive
  同款）；git 完成事件改 typed notice（action_id 归因，无 corr）；
  `InboundBatch.solution` 桶、drain 归组臂、`solution_watch_sent` 握手账、
  `submit_solution_load`/`take_load_result` 门面退役。
- **共存期桥接**（agent/sessions 未迁，阶段 3 另立）：sessions 投影由
  transport 层（dispatch）扇出——SessionsVM 实体照旧消费，WorkspaceVM actor
  另收 typed tell（双订阅语义不变，非 VM↔VM 转手）；`clear_all_sessions`
  对 agent-service 的 envelope 边保留 `Arc<Router>` 直到阶段 3。
- **共享词汇归位**：`SessionView/SessionId/SessionStatus/SessionsChanged/
  CloseReq/KIND_CLOSE` 迁 `contracts` crate（ActionDesc 先例——共享类型不住
  单一服务），agent-service 原路径 re-export，全部既有 use 路径零改写。
- **挂账裁定**（merge-workspace-domain Open Questions 遗留）：asset 注册/
  书信绑定命令**保留 shell 同步点**，触发从泵拍改为 workspace 快照版本变化
  （wake 驱动）；不改为 VM↔VM 推送（避免 WorkspaceVM 成数据搬运工，且
  asset 侧自订阅属 asset 域改动、超出本票）。
- **观测面**：BusHealthVM 按域计数补 workspace 一对（send_fails/ask_timeouts）。
- **目录模板偏离（明记）**：`service/` + `vm/` + `contract.rs` 留根照抄；
  **view 本票不搬**——`workspace_overview`/`solution_config` 持
  `WeakEntity<TerminalApp>` 与主 crate ui widgets，搬 crate 需先做宿主缝
  解耦（asset view 先例），属与 actor 迁移正交的结构票，另立处理。
- 行为零变化：打开死线/latest-wins/失败弹框/清场/注册替换/git 门控等
  外部可观察行为逐字保留；测试期望值零改写，驱动缝按新观测面适配
  （asset 试点"泵滞后断言换代"先例，例外逐条记 tasks.md）。

## Capabilities

### New Capabilities

（无）

### Modified Capabilities

- `workspace-service`: 两条 git 需求的机制措辞改道——"Git operations
  complete out of band and report by action id" 现文绑 "request timeout /
  driver's sequential dispatch path / original request correlation"，
  "Git work does not delay other services" 现文绑 "the layer's handler
  thread"；迁移后分别为 ask 即答 / actor 信箱串行 / typed notice 与
  actor handler + offload（行为合同不变：即答、后台完成、action_id 归因、
  不阻塞他人）。另 ADD 一条 "Workspace open is one bounded operation"：
  把今天散在打开编排里的可观察合同（单操作、5s 死线点名、latest-wins、
  probe 失败不开窗、reload 失败保旧态）钉成明文需求。
- 不另立 delta 的判定依据（clean-batch 同款）：`service-routing` "Actor
  participation path" 与 `view-model` 各纪律经试点 sync 已是双通路泛化
  措辞；`workspace-overview`/`agent-shell`/`launcher` 无机制绑定措辞，
  行为逐字保留。

## Impact

- **crates/workspace-service**：`service.rs` 拆 `service/`（actor + 状态核 +
  offload + 测试）；新增 `vm/`（域 actor + WorkspaceDomain handle + 快照/
  效果/计数 + 测试）；`contract.rs` 增 typed 消息、旧 KIND 常量退役；
  Cargo 增 kameo/arc-swap（编译单元既有版本，features 对齐）。
- **crates/contracts**：shared 增 session 投影/关闭动词六件。
- **crates/agent-service**：contract 对应六件改 re-export（路径不变）。
- **crates/view-model-layer**：`domains/workspace.rs`/`domains/solution.rs`
  退役为再导出；`InboundBatch.solution` 桶与 drain 臂、`WatchLedger.
  solution_watch_sent` 删除；`types::solution` 门面路径不变。
- **src/app.rs**：`begin_open` 改命令出口；`advance_open`/`commit_open`
  编排退役（效果队列承接）；`probe_open` 迁服务侧；workspace wake watcher
  接线；`sync_asset_registration`/`sync_missive_workspace` 改版本触发。
- **src/service_layer.rs**：workspace 读口改快照；`submit_solution_load`/
  `take_load_result`/`abandon_load` 退役；dispatch 增 sessions 扇出臂。
- **测试**：VM 纯核 14 + lifecycle 5 + 服务 22 随迁直驱 actor；app.rs
  打开链集成测试改 wake/advance_clock 驱动；新增 mailbox-full/竞态/
  latest-wins/超时点名用例（模板件照抄）。
- **不动**：agent/sessions 域（阶段 3）、Router/Listener/driver（阶段 4）、
  TabsVM/焦点、launcher 区、supervisor/StateChange 生命周期接缝、
  `AgentTerminal` 高速信道豁免、持久化格式。