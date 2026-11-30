# Proposal

## Why

`embed-gpui-agent-terminal`（2026-11-30 归档）删除了旧渲染层（vt100/cell
网格、`AnsiBuffer`/`FrameBytes` 帧管线、`UiEvent` 输入转发、drain 循环、
`AppTerminalBus` 总线），但 `Docs/pending-decisions.md` 仍以这些组件为
主体记录"当前选择"（8 节受影响、16 处引用），代码里也残留一处对已删
`AppTerminalBus` 的注释援引。该文档自带"每大 change 落地后对齐一轮"的
惯例（上次：2026-11-19, `agent-service` 落地后），本次对齐尚未执行——
不改的话，下一轮立项会基于不存在的架构做决策。

## What Changes

- `Docs/pending-decisions.md` 头注推进到"最近一次对齐: 2026-11-30
  (change `embed-gpui-agent-terminal` 落地后)"，并逐节对齐：
  - **多 agent 的 IO 调度**：整节重写——当前选择改为上游
    `GPUIAgentTerminal` 组件自渲染（宿主零帧管线、零输入转发）；旧版
    整段降为"上一版"存档；备选 A（condvar 帧通知）销号（已被上游组件
    架构解决）、B（`AnsiBuffer` 有界化）无对象、C（线程池化）保留但
    线程数问题移交上游；term-rate 实测段随 `src/debug/term_rate*` 删除
    移除
  - **终端尺寸 (resize) 同步**：状态改"已随渲染层删除"——spec 两条
    requirement（Adaptive grid / Grid resize propagation）与
    `vt100::set_size`/`EmbeddedApp::resize` 均已删，resize 归上游组件
    自有 text metrics
  - **Agent 关闭的优雅退出**：`UiEvent::Shutdown` 与 embed 注入通道已删，
    "当前选择"更新为 `rpc_io.rs::shutdown()` 现状；"要做的事"（注入
    `\x04`）前提消失，重述到 RPC 关闭链
  - **键盘输入范围 (Ctrl 组合键)**：spec 条款已改写（字面
    `Ctrl-combination keys SHALL NOT be delivered` 不复存在）、GUI 侧
    `handle_key_down` 早退已删——按新 spec 语义重写（可交付集合 +
    console surface 自有快捷键不作 raw bytes 下发）
  - **IME preedit**："要做的事"基于已删 vt100 网格——重述到 input
    editor 路径（spec 已定案 preedit 由 input editor 本地渲染）
  - **Streaming 活动指示**：背景引用的 `status_badge_refreshes_via_
    drain_loop` 测试与 drain 链已删——更新为 `liveness()` 三原子位 +
    status 轮询（新守卫 `liveness_no_subscription.rs`）
  - **一步切 pane focus**：尾注 "Terminal context 绑定" 机制已删，更新
  - **pi-shell-rs 不处理 Tab 键**：状态"已解决"不变，复验叙述里已删的
    embed 注入路径引用更新
- `src/shell/mod.rs:29` 注释去掉对已删 `AppTerminalBus` 的援引，保留
  "面板只表达语义、不直触 `TerminalApp`"的原则陈述
- 零行为变更：不改任何可执行逻辑、spec、测试

## Capabilities

### New Capabilities

（无）

### Modified Capabilities

（无——纯文档/注释对齐，spec 级行为零变化；`.openspec.yaml` 已声明
`skip_specs: true`，不为凑校验发明需求）

## Impact

- `Docs/pending-decisions.md`（8 节改写 + 头注日期）
- `src/shell/mod.rs`（1 处注释，无代码行为影响）
- 不影响：spec、测试、依赖、构建产物、运行时行为
