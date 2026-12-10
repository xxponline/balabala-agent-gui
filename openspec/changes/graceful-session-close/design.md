# Design

## Context

关闭链的现状（`crates/agent-service/src/service.rs::core_close`，五环）：

```
1 sessions.remove(idx)      把 SessionHandle 移出注册表
2 attachments.remove(id)    摘配对表条目
3 handle.io.shutdown()      ← Transport::shutdown() = child.kill()  硬杀
4 active 退位
5 publish()                 投影推送 → GUI components.retain 丢组件
```

`SessionIo::shutdown` 是这条链上唯一的退出手段（`rpc_io.rs:70` →
`RpcSession::shutdown` → `PumpMessage::Shutdown` → SIGKILL），dispose / flush /
`killTrackedDetachedChildren` / 退出码 0 全部落空。动机见 proposal.md。

上游 `pi-shell-rs` 的 `quit(force, timeout)` 已随 pin `0381823b` 进入本仓：
`quit(false, t)` = abort（回执即 idle）→ clear_queue → 关 stdin → 等退出 →
超时兜底强杀，返回四态回执。**本 change 只做接线，不实现退出机制。**

三条约束决定了下面所有决策：

- **`OP_TIMEOUT = 5s` 正包着 `agent.ask(Close(id))`**（`vm/mod.rs:38,365`）——
  与上游默认的 5s 优雅等待**同值**，quit 顶满时 VM 会先判
  `route: request timed out` 并发出**假失败红条**，而 close 其实已生效。
- **组件没有 `Drop` impl**（上游 `gpui_agent/terminal.rs` 无 `impl Drop for
  GPUIAgentTerminal`）—— GUI 丢组件实体不回收 pi，退出时机完全由服务侧掌握。
- **`publish()` 之后 GUI 才 `components.retain` 丢组件**（`src/app.rs:1643`）——
  所以"条目何时消失"由 publish 的位置决定，与 quit 先后无关。

## Goals / Non-Goals

**Goals:**
- 关闭走优雅链，超时兜底强杀，回执确定（不出现"以为失败其实成功"）
- 非 idle 关闭先征求同意；idle 关闭零打扰
- 条目立即消失（选项 A：无"关闭中"可见状态）

**Non-Goals:**
- 不实现退出机制本身（上游已交付）
- 不动 `Observed subprocess exit` 与 `Session control failure feedback` 两条需求
- 不做"关闭进度"可见状态（选项 B 已被否）
- 不在本 change 撤 `allow_parking`、不动其他挂账

## Decisions

### D1 · idle 判定落在服务侧，走既有"入站命令 → VM ask → 效果消息"通路

`isIdle` 的真值只在 `RpcSession`（`get_state` 的 `!isStreaming &&
!isCompacting`），而 `SessionIo` 是服务持有的唯一 IO 面。链路：

```
GUI: domains.sessions.ask_idle(id)      tell VmIdle{id}        （不阻塞主线程）
VM : agent.ask(IsIdle(id))  ≤ IDLE_TIMEOUT
     → me.tell(VmIdleForClose { id, idle: Option<bool> })
主循环 watcher → TerminalApp::on_close_idle(id, idle)
```

- **备选 A：GUI 直接拿 commander 查** —— 否。commander 在 `GPUIAgentTerminal`
  组件内（私有），且关闭流程里组件可能本就不在场。
- **备选 B：两段式 `Close` → `Busy` → `CloseConfirmed`** —— 否。无竞态更好，
  但要改 `ControlResult<CloseOk>` 回执面，波及失败反馈语义与既有 close 测试；
  且它把"读"和"写"混进同一个动词。
- **独立效果消息而非并入 `CtrlOutcome`** —— `CtrlOutcome` 的语义是"操作成败 →
  红条"，而 idle 查询失败**不得**产生红条（见 D5），混在一起会误触发
  `Session control failure feedback`。

### D2 · 弹框外壳与决策执行体分离（沿用 house 惯例）

`launcher::confirm_create`（rfd 外壳，`cx.spawn` + `_dialog_task`）与
`on_create_decision`（rfd 之外的全部副作用，无头可测）是本仓既定切法。本 change
照搬：`confirm_close(id, cx)` 只管 `rfd::AsyncMessageDialog`，`on_close_decision(
confirmed, id, cx)` 才发 close。`TerminalApp` 已有 `_dialog_task` 字段可复用。

### D3 · 超时配平：`QUIT_TIMEOUT = 5s`、`CLOSE_TIMEOUT = 8s`

```
QUIT_TIMEOUT  5s   上游默认 —— 覆盖秒级 session_shutdown 扩展钩子与 Windows ~5s 上限
CLOSE_TIMEOUT 8s   > QUIT_TIMEOUT + actor 调度/其余消息余量
```

`Close` 的 ask 由共用 `OP_TIMEOUT`(5s) 换成 `CLOSE_TIMEOUT`，其余 ask 不动。

- **备选 A：把 `QUIT_TIMEOUT` 降到 3s 以保住 `OP_TIMEOUT`** —— 否。Windows 上
  慢钩子会被提前强杀，等于把"优雅"打折换常量不变。
- **备选 B：quit 挪到后台任务，ask 立即返回** —— 见 D4，作逃生舱保留。

代价已知：`Session control failure feedback` 的"失败/超时"判定上界由 5s 变 8s，
红条更慢才出现（仍会出现）。

### D4 · 顺序：`publish()` 提到 quit 之前，quit 同步在其后有界执行

```
1 sessions.remove   2 attachments.remove   3 active 退位
4 publish()          ← 条目此刻消失（选项 A 的"立即"）
5 handle.io.quit(false, QUIT_TIMEOUT)   ← 有界阻塞，超时自兜底强杀
```

组件无 Drop（Context 第 2 条），所以 publish 先行不会被 GUI 抢先杀 pi。

- **接受的代价**：服务 actor 在病理情形下有界停摆（典型 ~100ms，最坏
  `QUIT_TIMEOUT`），期间同 actor 上的 select/create/tick 排队。
- **备选（逃生舱）**：`quit` 挪后台任务 —— 无停摆，但 close 链测试从"断言即得"
  变轮询，且引入运行期上下文问题。**若回归显示停摆可见，再启用。**

### D5 · 弹框判据：三态，失败保守

```
status == Exited        → 不弹（无可中断）
否则查 idle:
  Some(true)  (idle)    → 不弹，直接关
  Some(false) (busy)    → 弹框
  None        (未知)    → 弹框   ← 保守：宁可多问一次，不静默中断
```

`SessionIo::idle() -> Option<bool>`，默认实现返回 `None`（桩零改动）；
`RpcSessionIo` 用短超时（`IDLE_TIMEOUT = 2s`）发 `get_state` 推导。

- **备选：查询失败视为 idle 直接关** —— 否。那会在探测失败时**无同意地中断**
  在跑的轮次，正好违反本 change 要立的那条需求。
- **已知噪声**：`starting` 会话若 `get_state` 不可答会被多问一次；实测该阶段
  `isStreaming=false` 通常可答，若确成噪声再收紧（见 Risks）。

### D6 · 接受"查询 → 确认"之间的竞态

弹框期间状态可能变化（用户又排了消息、或本就转 idle）。**确认后不再复查**：
用户同意的是"中断并关闭"，无论届时状态如何，`quit(false)` 都会正确收尾
（idle 上 abort 是 no-op）。把 D1 做成两段式（备选 B）可消除竞态，代价见 D1。

### D7 · `SessionIo` 新方法带默认实现，三个桩零改动

```rust
fn quit(&mut self, force: bool, timeout: Duration) -> QuitOutcome { … 默认退化为 shutdown … }
fn idle(&self) -> Option<bool> { None }
```

实现者：`rpc_io.rs`（真）、`src/vm/test_sessions.rs`（桩）、`testkit.rs`（桩）。
默认实现保证后两者不改也能编译；需要断言行为的桩再显式覆写。

### D8 · 挂账销号的落点与写法

`Docs/pending-decisions.md` §「Agent 关闭的优雅退出」（393 行起）状态改为
**已落地**，并点名三件：本 change 的 spec delta、上游 `Docs/graceful-quit.md`
（该节"协议能力待上游确认"的答复——**不需要协议能力，stdin EOF 就是钩子**）、
pin `0381823b`。原"要做的事"保留为历史，不删。

## Risks / Trade-offs

- **[`CLOSE_TIMEOUT` 放宽 → 失败红条更慢才出现]** → 接受。上界 5s→8s，红条仍
  出现；真失败（无此会话）仍走 handler Err，即时返回。
- **[病理停摆 ≤5s，其他会话操作排队]** → 接受并记录；逃生舱见 D4。验收时
  专门观察一次"关 busy 会话期间切会话"的体感。
- **[`starting` 会话可能被多问一次弹框]** → 实测 `get_state` 在该阶段通常可答
  且 idle；若回归/冒烟出现噪声，收紧判据并同步 spec 场景，不在本 change 预先放宽。
- **[弹框本体无头不可测]** → 只测 `on_close_decision`（house 惯例）；弹框出现
  与否由 `on_close_idle` 的三态分支覆盖。
- **[确认后不再复查]** → D6 已接受；`quit(false)` 对任意状态都能正确收尾。

## Migration Plan

1. `SessionIo` 加 `quit` / `idle`（带默认实现）→ 三处实现者编译通过
2. `RpcSessionIo` 实现两者（`RpcSession::quit` 转调；`get_state` 推导 idle）
3. `core_close`：`publish()` 提到第 4 环，第 5 环换 `io.quit(false, QUIT_TIMEOUT)`
4. 新增 `core_idle` + `IDLE_TIMEOUT`
5. VM：`VmIdle` 入站命令、`VmIdleForClose` 效果消息、`Close` 改用 `CLOSE_TIMEOUT`
6. GUI：`close_agent` 拆成 `ask_idle` → `on_close_idle` →（弹框）→ `on_close_decision`
7. 测试：服务 close 链、idle 三态、决策执行体、超时兜底
8. `Docs/pending-decisions.md` 销号（D8）

**回滚**：spec delta 尚未 archive 前直接弃 change 即可；archive 后需反向 delta
恢复 "SHALL immediately shut down" 措辞。

## Open Questions

无。`QUIT_TIMEOUT` 是否按平台分设留待 Windows 真正成为产品目标时再议，不影响
本 change 的方法与任务拆分。
