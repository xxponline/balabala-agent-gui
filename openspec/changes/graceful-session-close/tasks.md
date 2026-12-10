# Tasks

## 1. 服务侧退出面

- [x] 1.1 `SessionIo` 加 `quit(force, timeout) -> QuitOutcome` 与
      `idle() -> Option<bool>`，**均带默认实现**（`quit` 退化为 `shutdown`、
      `idle` 返 `None`）—— 验证：`cargo build --workspace` exit 0，且
      `src/vm/test_sessions.rs` / `crates/agent-service/src/testkit.rs` 两个桩
      **零改动**即可编译
- [x] 1.2 `RpcSessionIo` 实现两者：`quit` 转调 `RpcSession::quit`，`idle` 用短
      超时发 `get_state` 后按 `!isStreaming && !isCompacting` 推导 —— 验证：
      新增单测覆盖 `isStreaming`/`isCompacting` 四种组合的推导结果，以及
      `get_state` 失败/超时 → `None`（不得 panic、不得阻塞主线程）
- [x] 1.3 `core_close` 换底并调整顺序：`publish()` 提到第 4 环、第 5 环改
      `io.quit(false, QUIT_TIMEOUT)`（design D4/D3）—— 验证：更新
      `close_chain_cleans_pairing_table_and_shuts_io`，桩记录的是 **quit 调用**
      （含 `force=false` 与超时参数）而非 `shutdown`，且断言"投影推送发生在
      quit 之前"；该测试仍绿
- [x] 1.4 新增 `core_idle(id) -> Option<bool>`（`IDLE_TIMEOUT` 随 1.2 落在
      `session.rs`，此处只消费）—— 验证：3 条单测绿，覆盖「会话不存在 →
      `None`」「桩 idle 值原样透传」「查询超时/断链 → `None`」（超时与断链
      同途，由 `rpc_io::idle_from_reply` 的失败折叠一并钉住）

## 2. VM 通路与超时配平

- [x] 2.1 新增入站命令 `VmIdle{id}` 与独立效果消息 `VmIdleForClose{id, idle:
      Option<bool>}`，VM 内 `agent.ask(IsIdle(id))` 带 `IDLE_TIMEOUT`
      （design D1：独立消息，不并入 `CtrlOutcome`）—— 验证：VM 测试断言
      ① 发 `ask_idle` 后收到 `VmIdleForClose` 且 idle 值正确；② 超时/未知 →
      `idle = None`；③ **全程不产生 `CtrlOutcome`**（即不触发红条，守
      `Session control failure feedback` 不被误触）
- [x] 2.2 `Close` 的 ask 由共用 `OP_TIMEOUT` 改用新常量 `CLOSE_TIMEOUT = 8s`
      （design D3）—— 验证：单测断言 `CLOSE_TIMEOUT > QUIT_TIMEOUT`（防回归
      撞回假超时红条），且既有 close 路径测试全绿
- [x] 2.3 服务侧 idle → close 贯通测试 —— 验证：新增集成测试走
      `ask_idle` → 收效果消息 → 发 `close` → `core_close` 全链，断言回执与
      投影变化

## 3. GUI 关闭链与中断确认

- [x] 3.1 `TerminalApp::close_agent` 拆为两段：发 `ask_idle`，由
      `on_close_idle(id, idle)` 按 design D5 三态分派（`Exited` → 直接关；
      `Some(true)` → 直接关；`Some(false)` / `None` → 弹框）—— 验证：GUI 测试
      断言三种输入各自的分派去向，且 `None` 走弹框分支（保守）
- [x] 3.2 弹框外壳 `confirm_close`（rfd + `cx.spawn` + 复用 `_dialog_task`）与
      决策执行体 `on_close_decision(confirmed, id, cx)` 分离（design D2，沿用
      `confirm_create` 惯例）—— 验证：无头测试断言 `true` → 发出 close、
      `false` → 不发且会话/active 投影逐字不变；rfd 外壳本身不测（无头不可测）
- [x] 3.3 三场景端到端测试 —— 验证：三条测试绿，分别对应 spec 场景
      「Confirming interrupts and closes」「Cancelling keeps the session」
      「Idle session closes without a prompt」

## 4. 挂账销号

- [x] 4.1 `Docs/pending-decisions.md` §「Agent 关闭的优雅退出」（393 行起）
      状态改为**已落地**，并点名三件：本 change 的 `agent-shell` delta、上游
      `Docs/graceful-quit.md`（该节"协议能力待上游确认"的答复——不需要协议
      能力，stdin EOF 就是钩子）、pin `0381823b`；原"要做的事"保留为历史
      —— 验证：该节状态行含"已落地"与上述三个引用，且**未删除**历史段落；
      同一次改动不触碰 `pending-decisions.md` 其他节

## 5. 全量验证与提交（仅集成检查）

- [x] 5.1 `cargo test --workspace` 全绿，记录 passed/failed 与上次基线
      **601 / 0** 的差值 —— 验证：exit 0，failed = 0，差值逐条能解释
- [x] 5.2 `cargo clippy --workspace --all-targets --locked` —— 验证：exit 0
- [x] 5.3 提交 —— 验证：commit `d13daab` 信息为
      `feat(agent-shell): 优雅关闭会话 —— quit 换底 + 非 idle 中断确认
      （graceful-session-close）`，`git show --stat` **14 文件**覆盖代码 +
      `specs/agent-shell` delta + `Docs/pending-decisions.md`，工作区干净
