# Proposal

## Why

关闭会话今天是**序列化硬杀**：`core_close` 第 3 环直接 `handle.io.shutdown()`
→ `Transport::shutdown()` → `child.kill()`（SIGKILL），`dispose` / `flushRawStdout`
/ `killTrackedDetachedChildren` / 退出码 0 全部落空。pi 正在跑长任务或写文件时
被强杀，工具子进程会变孤儿，`session_shutdown` 扩展钩子也不会执行。

上游 `pi-shell-rs` 已把这条路铺好（`b18042d` `quit(force, timeout)` 四态回执 +
`11fecff` `quit(false)` 内含 abort 与 clear_queue，pin 已在 change
`bump-pi-shell-rs-pin` 升到 `0381823b`），本仓只差把关闭链接上去。同时 spec
`agent-shell` 现文写死 "Closing **SHALL immediately** shut down (terminating
its `pi` process)"，不改就与实现分叉。

## What Changes

- **关闭链换底**：`AgentService::core_close` 第 3 环由 `io.shutdown()` 改为
  `io.quit(false, QUIT_TIMEOUT)` —— 内含 abort（等 idle 回执）→ clear_queue →
  关 stdin → 等退出，超时兜底强杀
- **顺序调整**：`publish()` 提到 quit **之前**，条目立即从投影消失（选项 A：
  无"关闭中"可见状态），quit 在其后有界执行
- **新增 idle 查询链**：`SessionIo::idle()` → `core_idle` → VM `VmIdle` →
  `agent.ask(IsIdle(id))`，供关闭前判定是否需要征求中断同意
- **新增中断确认**：`close_agent` 先查 idle；非 idle 时弹原生 Yes/No 框征求
  同意，确认才发 close，取消则会话原样不动。弹框外壳与决策执行体分离
  （沿用 `launcher::confirm_create` / `on_create_decision` 的无头可测惯例）
- **超时配平**：`Close` 的 ask 超时由共用 `OP_TIMEOUT`(5s) 改为专用
  `CLOSE_TIMEOUT`(8s)，避免 quit 顶满 5s 时 VM 先判 `route: request timed out`
  发出**假失败红条**（close 其实已生效）
- **挂账销号**：`Docs/pending-decisions.md` §「Agent 关闭的优雅退出」标记已落地

**BREAKING (spec)**：`agent-shell` 的 `Manual session close` 措辞由
"SHALL immediately shut down (terminating its `pi` process)" 改为**有界优雅退出
+ 超时兜底强杀**；并新增一条 `Interrupt confirmation before closing a busy
session` 需求（非 idle 关闭需确认）。

**不含**：优雅退出的实现本身（已在上游 `pi-shell-rs` 落地并随 pin 进入）；
`Observed subprocess exit` 与 `Session control failure feedback` 两条需求不动。

## Capabilities

### New Capabilities

（无 —— 新需求并入既有 `agent-shell`，不另开能力）

### Modified Capabilities

- `agent-shell`:
  - **MODIFIED** `Manual session close` —— 关闭动作由"立即杀进程"改为"请求
    优雅退出（中断在跑的轮次、丢弃排队消息、关 stdin），有界等待，超时兜底
    立即终止"；条目移除与 active 退位语义保持不变
  - **ADDED** `Interrupt confirmation before closing a busy session` —— 会话
    非 idle 时关闭 SHALL 先征求用户同意；同意 → 中断并关闭，取消 → 会话与
    active 选择均不变

## Impact

**代码**
- `crates/agent-service/src/session.rs` — `SessionIo` 加 `quit`（默认退化为
  `shutdown`，桩零改动）与 `idle`（默认 `None` = 未知）
- `crates/agent-service/src/service.rs` — `core_close` 换底 + 顺序调整；
  新增 `core_idle`；`close_chain_cleans_pairing_table_and_shuts_io` 断言面更新
- `crates/agent-service/src/rpc_io.rs` — `RpcSessionIo` 实现 `quit`（转调
  `RpcSession::quit`）与 `idle`（`get_state` → `!isStreaming && !isCompacting`）
- `crates/agent-service/src/vm/mod.rs` — 新增 `VmIdle`/`IsIdle` 与
  `CLOSE_TIMEOUT`；`Close` 的 ask 换用专用超时
- `src/app.rs` — `close_agent` 改为"查 idle → （非 idle）弹框 → 决策执行体发
  close"的两段异步链
- `src/vm/test_sessions.rs`、`crates/agent-service/src/testkit.rs` — 桩按需
  覆写新方法

**测试**
- 服务侧 close 链测试、GUI 侧关闭路径测试需补：idle 判定、弹框确认/取消、
  超时兜底三类场景；弹框本体无头不可测，只测决策执行体（house 惯例）

**规格**
- `openspec/specs/agent-shell/spec.md` 一条 MODIFIED + 一条 ADDED（本 change
  产出 delta，archive 时同步主 spec）

**文档**
- `Docs/pending-decisions.md` §「Agent 关闭的优雅退出」销号（该节"协议能力待
  上游确认"已被上游 `Docs/graceful-quit.md` 答复：不需要协议能力，stdin EOF
  就是钩子）

**风险**
- `CLOSE_TIMEOUT` 放宽会连带放宽"关闭失败红条"的判定时刻（失败反馈更慢才出现）
- idle 查询到弹框确认之间会话状态可能变化 —— 用户已同意"中断"，接受该竞态
