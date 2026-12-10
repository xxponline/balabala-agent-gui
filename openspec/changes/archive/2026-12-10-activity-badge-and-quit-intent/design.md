# Design

## Context

动机见 proposal.md 的 Why。与方案形状相关的既有事实：

- **关闭链现状**（`src/app.rs`）：`close_agent` → `ask_idle`（单槽回执
  `idle_for_close`）→ `on_close_idle` 用纯判决 `needs_interrupt_confirm`
  （Exited/idle → 直接关；忙/不可答 → rfd 弹框）→ `finish_close` →
  服务 `core_close`：**先摘行、再** `io.quit(false, QUIT_TIMEOUT)`。
  即 `Close` = 退进程 + 删行，天生不满足"/quit 留红点"。
- **服务侧状态**（`crates/agent-service/src/service.rs`）：`tick()` 每 25ms
  读 `liveness().derive()`，仅在三态变化时 `publish()`；`SessionIo` 是本仓
  trait（`session.rs`），已有 `liveness/idle/quit` 三个带默认实现的读写口，
  `RpcSessionIo` 覆写生产行为——加 `busy` 是同款第三读口。
- **上游消费面**（`76022e5`，已归档验证）：`RpcSession::activity().busy()`
  纯原子读；`Event::QuitIntent` 边沿判定至多一次，宿主经
  `cx.subscribe(&entity, …)` 观察，宿主形态组件不动宿主窗口。
- **唤醒链**：投影 publish → SessionsVM 版本号 → `poll_sessions` 版本门 →
  `notify_panels` —— 徽章今天就走这条路，忙闲翻转可整段复用。
- **rev 现状**：`Cargo.toml` 钉 `0381823`，`git log 0381823..76022e5` 恰为
  上游本需求的两提交（feat + 归档），零夹带。

## Goals / Non-Goals

**Goals:**

- 徽章三色（绿等输入 / 黄执行 / 红退出）端到端落地，毫秒级新鲜度。
- 退出意图三条触发径统一收口到"退进程、留行、不退应用"，busy 时过确认。
- 全程加法：生命周期枚举与其全部消费方零改动。

**Non-Goals:**

- 状态栏 `[Running]` 换词（「Console status bar content」不动）。
- 徽章动画 / 渐隐 / 活动时间戳（上游只给位，本仓只消费位）。
- 上游仓库改动（已另行归档）与钉版策略重议（归 milestone）。

## Decisions

**D1 两轴数据模型：`SessionStatus` 不动，`SessionInfo` 加 `busy: bool`。**
生命周期（starting/running/exited）承载关闭判决、启动占位、worktree 删除门、
状态栏等一票消费方；忙闲是与之正交的第二轴。备选"把 `SessionStatus` 换成
idle/busy/exited 三值"否决——波及 `needs_interrupt_confirm`、
`console_surface` 占位、`workspace-service` 删除门及全部构造点测试，收益为零。

**D2 `SessionIo::busy()` 默认 false，`tick()` 双源变化即推。**
生产 `RpcSessionIo` 覆写为 `session.activity().busy()`；测试桩走默认值零改动
可编译（与 `idle()` 同惯例）。`tick()` 的 `changed` 判据从"三态变"扩为
"三态或 busy 变"，`SessionHandle` 增 `busy` 快照字段。备选"另开活动轮询拍"
否决：25ms tick 读一个原子位是免费的，另开节奏只添相位差。

**D3 着色先存活、再忙闲。**
`Exited → 红`，其余 `busy → 黄 / 绿`。依据是上游文档的 MUST："会话关闭时
忙位不复位，宿主推徽章 MUST 先判存活三态"——`Activity` 在进程死后保留关闭前
状态，反过来判会把死会话刷成黄。`starting` 视觉态随之消亡（探活种子 = 闲 =
绿），与规格新文本一致。

**D4 `QuitIntent` 订阅与组件实体同生共死。**
在 `mount_attached`（`from_parts` 建实体处）`cx.subscribe`，`Subscription`
存进 `console_surface` 与 `components` 表相邻的位置，随 `live_ids` retain
同表脱落——重挂（换底/重连）自然重建订阅。备选：窗口级实体事件转接
（多一跳且要跨面板转发）与轮询 `should_quit`（多一个轮询面、且上游已按边沿
判定，轮询电平会重复触发）均否决。

**D5 `Quit` 是与 `Close` 并列的新控制动词，语义分野钉死。**
`core_quit(id)`：会话在表 → `io.quit(false, QUIT_TIMEOUT)` → **不动
registry、不动 active、不动配对表**，退出由 liveness 链在下一 tick 变
`exited` 推投影（行留、红点、组件收 `Closed` 走既有断开通知）。`CtrlOp`
增 `Quit` 变体：成功回执只用于 `kick_input_drain`，不满足
`contains(&CtrlOp::Select)` 故不触发切台。`core_close` 逐字不动。
备选"给 `Close` 加 keep_row 参数"否决——两个动词的回归面完全不同，
参数分叉会让既有关闭测试的语义变糊。

**D6 三态判决复用，执行体按壳侧配对标记分叉。**
`quit_intent` 与 `close_agent` 同走 `ask_idle` → `on_close_idle`；
壳侧（TerminalApp）持单槽 `pending_idle_op: (SessionId, Close|Quit)`，
与 `idle_for_close` 回执单槽**同序同覆盖语义**（后问覆盖先问，回执只留
最后一条，两侧始终配对）。`needs_interrupt_confirm` 纯判决零改动；
rfd 弹框文案按 op 参数化（"…close?" / "…quit?"）。确认执行体：
Close → `finish_close`，Quit → `finish_quit`（新）。取消分支两家共用
（逐字不动）。

**D7 依赖形态：rev 一行挪 `76022e5`。**
增量 = 上游本需求两提交，零夹带（`git log 0381823..76022e5` 可核）。
`Cargo.toml` 现行注释"显式 rev 是必需的"保留；"钉版策略 milestone 再议"
记入 proposal，本 change 不做策略变更。

## Risks / Trade-offs

- [忙闲翻转漏推 → 点恒绿复现] → D2 把 busy 纳入 `tick()` 判据 + 守卫测试
  "busy 翻转即推投影且面板换色"。
- [退出后 busy 残留 → 红被黄盖] → D3 先存活 + 测试"Exited 且 busy 仍红"。
- [× 与 /quit 连点的双 ask 竞态错配执行体] → D6 单槽对称覆盖（后问赢，
  回执与标记同序），测试连点序列。
- [Quit 后 active/切台副作用] → D5 不动 active；Quit 回执不含 Select，
  不触发 `switch_console_tab`，组件断开态走既有路径。
- [订阅泄漏或重挂漏订] → D4 同表 retain；测试"重挂后 QuitIntent 仍被消费"。
- [rev 移动夹带无关变化] → 已核零夹带；任务里再核一次 `0381823..76022e5`。

## Migration Plan

纯加法 + 一行依赖：无数据迁移。回滚 = revert `Cargo.toml` 一行与本仓提交
（上游两提交独立存在、不被依赖）。落地顺序：契约与服务先行（可编译可测），
视图与接线随后，最后全量回归。

## Open Questions

（无——QuitIntent 确认语义、rev 形态、状态栏保持三项默认已记录在
proposal.md「已记录的默认」，评审可否决。）
