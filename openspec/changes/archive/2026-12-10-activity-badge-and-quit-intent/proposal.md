# Proposal

## Why

`workspace-overview` 的 agent 状态点只有生命周期三态（starting/running/exited）：
健康会话自首帧输出（<100ms）起恒绿直到进程死亡，表达不了用户真正关心的
"等待用户输入 vs 正在执行（流式/工具/压缩）"；与此同时，宿主形态的退出意图
（`/quit`、500ms 内双击 ctrl+c、空输入 ctrl+d）在当前钉住的上游版本上会
`remove_window()` 掉宿主主窗——`QuitMode::LastWindowClosed` 下**整个 GUI
进程直接退出**，会话徽章永远轮不到 exited。上游 `pi-shell-rs` 已落
`Activity::busy()` 观察口与 `Event::QuitIntent` 回抛（`76022e5`），本仓需要
接线并消费。

## What Changes

- **依赖**：`pi-shell-rs` rev `0381823` → `76022e5`。增量恰好是上游本需求的
  两提交（feat + 归档），零夹带；钉版策略按现行决策留待 milestone 再议。
- **徽章换源（绿/黄/红）**：`SessionIo` 增忙闲读口 → `AgentService::tick()`
  在存活三态**或**忙闲任一变化时推投影 → `SessionInfo` 增 `busy` 字段 →
  `AgentRow` → 状态点着色：先判存活（`exited` 红，上游钉死"关闭后忙位不复位，
  必须先判存活"），再判忙闲（执行中黄、等待输入绿）。`starting` 视觉态消亡
  ——新建会话探活种子即闲，创建即绿（与"等待用户输入"语义一致）。
- **退出意图接线**：挂载组件时 `cx.subscribe` 观察 `QuitIntent` → 复用
  `ask_idle` 三态判决（idle 直接退、busy 弹中断确认，与 × 按钮同款）→
  执行体为**新动词 `agent-service::Quit`（退进程、留行）**——现无此动词：
  `Close` 是"退进程+删行"，不合用。进程退出后 liveness 翻 `exited` →
  红点 + 断开通知，与 `/exit` 自退汇入完全相同的下游。
- **不含**：状态栏 `[Running]`（生命周期词保持，见下）；徽章动画/渐变；
  上游仓库改动（已另行立项归档）。

## Capabilities

### New Capabilities

（无）

### Modified Capabilities

- `workspace-overview`: 「Session item display」整块替换为「Agent item
  display」（REMOVED + ADDED——场景身份硬约束下无法原名改写）：徽章三态
  换源 `starting`/`running`/`exited` → 绿（等待输入）/ 黄（执行中）/
  红（已退出），场景重写；行结构与 hover 关闭行为原样保留。
- `agent-shell`: 「Observed subprocess exit」触发面扩展——除 pi 自退外，
  宿主退出意图（`/quit`、双击 ctrl+c、空 ctrl+d）同样以"退进程、留行、
  红点、断开通知"收场，且 MUST NOT 退出宿主应用。
- `theming`: 「Chrome surfaces are theme-consistent」的徽章词表场景措辞
  随之更新（starting/running/exited → 新三态）。

## Impact

- 代码：`Cargo.toml`（rev 一行）；`crates/contracts/src/shared.rs`
  （`SessionInfo` 增字段）；`crates/agent-service`（`SessionIo::busy` +
  `RpcSessionIo` 覆写、`tick()` 双源变化发布、新 `Quit` 控制动词与
  `VmQuit`、测试桩默认实现）；`crates/workspace-service`（`AgentRow.busy`、
  `build_agent_row` 颜色映射）；`src/app.rs`（`mount_attached` 订阅
  `QuitIntent` + `on_quit_intent` 三态分派）。
- 规格：上列三个 capability 的 delta；`SessionStatus` 生命周期枚举与
  消费方（启动占位 `[Running]` 状态栏、worktree 删除门、关闭判决
  `needs_interrupt_confirm`）**零改动**——两轴设计（生命周期 × 忙闲）的
  直接红利。
- 唤醒链零新增：忙闲翻转走既有 publish → 版本门 → `poll_sessions` →
  `notify_panels` 通道。
- 测试：徽章三色映射（含 exited 优先于 busy）、双源变化即推、QuitIntent
  三径 × 三态判决、Quit 留行/Close 删行的行为分野、既有关闭链回归。

## 已记录的默认（如异议请在评审时指出）

1. **QuitIntent 复用 `ask_idle` 三态确认**：idle 直接退（不弹框）、busy 弹
   中断确认——与 × 按钮同款；理由是双击 ctrl+c 是手滑可触发的动作，busy 时
   静默 abort 在跑的 run 风险不对称，而 `/quit` 常态在空闲时敲、走此路径
   本就不弹。
2. **rev 挪 `76022e5`**（让本 change 可编译；milestone 再议钉版策略）。
3. **状态栏 `[Running]` 保持**生命周期词，不动
   「Console status bar content」。
