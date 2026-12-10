# Tasks

## 1. 依赖与契约

- [x] 1.1 `Cargo.toml` 的 pi-shell-rs rev `0381823` → `76022e5`；验证：
      `git log --oneline 0381823..76022e5` 恰为上游两提交（feat + 归档、
      零夹带），且 `cargo check` 编译通过。
- [x] 1.2 `crates/contracts/src/shared.rs` 的 `SessionInfo` 增 `busy: bool`
      字段（中文注释写明两轴语义）；验证：`cargo check` 全 workspace 通过，
      构造点编译错误全部以显式字段修复。
- [x] 1.3 `SessionIo` 增 `fn busy(&self) -> bool` 默认 `false`，
      `RpcSessionIo` 覆写为 `session.activity().busy()`；验证：单测——桩走
      默认回 `false`，生产读口在 fake-pi 探活种子（isStreaming=true）下回
      `true`。

## 2. 服务推送与 Quit 动词

- [x] 2.1 `AgentService::tick()` 的 `changed` 判据扩为"三态**或** busy 任一
      变化"，`SessionHandle` 增 `busy` 快照并进 `session_view()` 投影；
      验证：单测——只翻 busy（三态不变）也 publish、投影版本 bump，
      双稳态不重复推。
- [x] 2.2 新控制动词 `Quit`：`contract` 增消息与 `CtrlOp::Quit`，
      `SessionsVM` 增 `VmQuit` 与命令口 `quit(id)`，服务侧 `core_quit`
      执行 `io.quit(false, QUIT_TIMEOUT)` 且**不动 registry / active /
      配对表**；验证：单测——quit 后会话行仍在投影中且下个 tick 转
      `exited`、`Close` 对照仍删行、未知 id 回 Err、成功回执不含
      `Select`（不触发切台）。

## 3. 视图徽章

- [x] 3.1 `AgentRow` 增 `busy`，`agent_rows_for` 从 `SessionInfo` 传递；
      验证：workspace VM 快照单测断言行携带 busy。
- [x] 3.2 `build_agent_row` 着色改判（design D3）：`Exited` → 红优先，
      其余 `busy` → 黄、否则绿；验证：渲染测试覆盖三色，另钉
      "Exited 且 busy 仍红"与"新建会话（闲）即绿"两条边界。

## 4. 退出意图接线

- [x] 4.1 `mount_attached` 处 `cx.subscribe` 组件 `Event::QuitIntent`，
      `Subscription` 存 `console_surface` 与 `components` 表相邻处、随
      `live_ids` retain 同步脱落；验证：单测——挂载即订阅、实体脱落订阅
      同落、重挂后意图仍被消费。
- [x] 4.2 壳侧 `pending_idle_op: (SessionId, Close|Quit)` 单槽（与
      `idle_for_close` 同序同覆盖），`quit_intent()` 走 `ask_idle`，
      `on_close_idle` 按 op 分派执行体，rfd 弹框文案按 op 参数化；
      验证：无头单测——idle/Exited 直接执行不弹、busy/不可答弹框（判决
      复用 `needs_interrupt_confirm` 零改动）、取消零变化、连点 × 与
      /quit 的配对序列不错位。
- [x] 4.3 `finish_quit` 执行体：`sessions.quit(id)` + `kick_input_drain`，
      投递即败走既有红条点名；验证：单测——消息发出计数、失败 notice
      文案与关闭路径同款。
- [x] 4.4 端到端：三触发径（`/quit`、500ms 内双击 ctrl+c、空输入 ctrl+d）
      → 会话 `pi` 进程退出 → 红点留行 + 断开通知，**宿主窗口数与应用
      生命周期不变**；验证：fake-pi 端到端测试断言行在场、badge 为
      `exited`、窗口未被移除。

## 5. 集成与回归

- [x] 5.1 全量门禁：`cargo test` 与 `cargo clippy --all-targets` 全绿，
      既有关闭链（`graceful-session-close` 一族）测试不改仍通过；验证：
      命令输出零失败。
- [x] 5.2 规格场景对照：三个 delta 共 11 个场景逐一映射到测试名成文于本
      任务下；验证：`openspec validate "activity-badge-and-quit-intent"
      --strict` 通过。

  **11 场景 → 测试对照表**（2026-12-10 成文；*斜体*为先例缺口注记）：

  `workspace-overview`「Agent item display」：
  1. Waiting session shows green → `view::tests::agent_badge_three_colors_follow_liveness_then_activity`（`agent-status-1/3-idle`）
  2. Executing session shows yellow → 同上（`agent-status-2-busy`、`2 非 idle` 互斥）
  3. Exited session shows red → 同上（`agent-status-4-exited`、`4 非 busy` 红优先）+ 三径 e2e `quit_intent_e2e_via_*` / `natural_process_exit_keeps_row_and_badges_exited` 的红点锚点断言
  4. Close button on hover → 同上（`agent-close-btn-1` 在场）；*hover 显隐为 `group_hover` 纯 CSS，快照面无 opacity API——仓内先例同限*（repo-badge 同款状态词断言）

  `agent-shell`「Observed subprocess exit」：
  5. Subprocess exits on its own → `natural_process_exit_keeps_row_and_badges_exited`
  6. Quit intent ends the session, not the application → `quit_intent_e2e_via_slash_quit` / `quit_intent_e2e_via_double_ctrl_c` / `quit_intent_e2e_via_empty_ctrl_d`（行留红点 + 断开通知 + `cx.windows().len()==1`）
  7. Quit intent on a busy session confirms first → `quit_busy_routes_to_confirm_slot_and_cancel_keeps_session`（含取消零变化）
  8. Quit intent on an idle session needs no prompt → `quit_idle_finishes_quit_and_keeps_row`（不弹 + 留行转 exited）
  9. User closes an exited session → `close_exited_session_removes_item`（行移除、零弹框）

  `theming`「Chrome surfaces are theme-consistent」：
  10. Status badges and destructive affordances → `agent_badge_three_colors_follow_liveness_then_activity`（三徽章 token 两两互异且 != `background`/`list_hover`/`list_active`；徽章消费 `success/warning/danger` 语义 token，*逐像素颜色断言为快照面能力缺口*）
  11. Sidebar hover and active rows in both themes → `theme_follows_window_appearance_on_startup` + `theme_switch_hot_redraws_console_without_restart`（chrome 面随活动主题重渲；*hover/active 可辨性逐像素断言同上为缺口，本 delta 前即无直测、场景内容未变*）

  任务自身验证另有承接：双源发布 `service::tests::tick_publishes_on_busy_flip_only`、
  动词分野 `service::tests::quit_keeps_row_while_close_removes_it` /
  `vm::tests::quit_keeps_row_and_receipt_excludes_select`、读口三测
  `tests/activity_busy.rs`、行携带 busy `vm::tests::agent_row_carries_busy_from_projection`、
  订阅寿命 `quit_intent_subscription_mounts_and_lives_with_component`、
  配对与失败面 `quit_pairing_last_ask_wins_and_unmatched_slot_survives` /
  `quit_absent_session_fails_with_notice`。

## Workflow follow-up

- 实现完成、评审通过后归档本 change 并同步主规格
  （`workspace-overview` 的 REMOVED+ADDED、`agent-shell` 与 `theming` 的
  MODIFIED 落主规格）。
- 钉版策略按现行决策留待 milestone 重新议定（本 change 只挪一行 rev）。
