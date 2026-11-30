# Design

## Context

`Docs/pending-decisions.md` 的体例是"每节 = 当前选择 + 为什么 + 未来重评
信号 + 要做的事 + 备选方案"，并在节内保留"上一版"存档（如 IO 调度节的
2026-11-15 存档），头注记录对齐轮次（上次 2026-11-19，`agent-service`
落地后）。

`embed-gpui-agent-terminal`（2026-11-30 归档）删除的机制与文档的对应
关系（本 change 的事实底座，逐条已核实）：

| 已删机制 | 文档受影响处 |
|---|---|
| `AnsiBuffer` / `FrameBytes` / 50ms drain / 三拍补采 | IO 调度节"当前选择"整段 |
| 输入经 Router → embed `UiEvent`（键/滚轮/点击/文本） | IO 调度节、键盘输入节 |
| vt100 parser（`vt100::Parser::set_size`）、`EmbeddedApp::resize` | resize 节 |
| `vt100` 网格（预览行的落点） | IME preedit 节"要做的事" |
| `UiEvent::Shutdown` 注入通道 | 关闭优雅退出节 |
| `handle_key_down` control 早退（GUI 侧） | 键盘输入节 |
| `Terminal context` 绑定 / `TerminalTab` 动作 | 一步切 focus 尾注、Tab 键节 |
| 测试 `status_badge_refreshes_via_drain_loop` | badge 节背景 |
| `src/debug/term_rate*` 实测工具 | IO 调度节实测段 |
| `AppTerminalBus` | `src/shell/mod.rs:29` 注释 |

spec 侧同步事实（改写时的对齐基准）：`Adaptive terminal grid sizing` /
`Grid resize propagation` 两条 requirement 已删；`Keyboard input
forwarding` 已改写（Ctrl 明文字面消失，改为可交付集合 + surface 自有
快捷键语义）；IME preedit 已定案"由 input editor 本地渲染"。

## Goals / Non-Goals

**Goals:**

- 文档描述与归档后代码/spec 事实逐节一致，供下一轮立项直接引用
- 保留文档"当前选择/上一版/重评信号"的既有体例与历史存档价值
- 陈旧引用零残留：改写后对已删标识符（`AnsiBuffer`、`FrameBytes`、
  `vt100`、`UiEvent`、`AppTerminalBus`、drain 测试名等）的 rg 命中
  仅允许出现在"上一版/历史"标注段

**Non-Goals:**

- 不改任何 spec requirement、可执行代码、测试（`skip_specs: true`）
- 不重构文档结构、不合并/删除章节（含"已消解"节的既有惯例保留）
- 不对齐 `Docs/future-agent-terminal-native-rpc.md`（历史设计文档，
  标注 ✅ 已交付即为准确）与 `Docs/module-split-design.md`（其 vt100
  引用是本 change 前的 dated note，表述正确）
- 不顺手扩大清扫面：仅改列明的 8 节 + 1 处注释

## Decisions

**D1 分级处置**：按"该节与已删机制的耦合深度"分四档，而非一律重写——

1. **整节重写**（当前选择的主体就是已删架构）：IO 调度节
2. **状态改写 + 要做的事重述**（结论仍成立、前提/落点变了）：resize、
   关闭退出、键盘输入、IME preedit
3. **引用级更新**（结论与重评信号仍成立，仅机制引用失效）：badge 背景、
   一步切 focus 尾注、Tab 键复验叙述
4. **不动**：其余节（dock/文件树/持久化/rfd 等与渲染层无涉）

理由：四档对应不同的信息价值——档 2/3 的历史诊断仍有用，重写会丢
"为什么曾这样选"；档 1 若不重写则整节误导。

**D2 旧版降档而非删除**：IO 调度节重写时，现"当前选择"整段降为
"上一版 (2026-11-19, agent-service 换底)"存档，与节内已有的 2026-11-15
存档并列。理由：文档既有体例就是版本并列；重评信号里 term-rate/H5 归因
等结论在新架构下仍是判断材料。

**D3 备选方案逐条判定**：A 销号（"帧就绪通知宿主"——上游组件自渲染后
宿主不再消费帧，问题消失）、B 销号（`AnsiBuffer` 无对象）、C 保留但
改述（~5 线程/session 的线程数问题移交上游 `pi-shell-rs`，宿主侧仅剩
服务侧 RPC 线程）。理由：销号必须写明"被什么解决"，否则下轮会误以为
仍是待办。

**D4 注释修法**：删"形态对齐上方 `AppTerminalBus`"援引，保留"面板只
表达语义、不直触 `TerminalApp`"的原则本身。备选：找现存类型作新参照
（如 `ConsoleSurface`）——否决，原则陈述无需对齐具体先例，援引只会
制造下一处陈旧。

**D5 验证 = 只读核对**：改写完成后 `rg` 已删标识符（命中须全在标注
的存档段）+ 文档内提及的测试名/类型名逐一 `rg` 确认仍存在 + 头注日期
与归档 change 名一致。无编译/测试可跑（纯文档 + 注释）。

## Risks / Trade-offs

- [改写段与现存 spec 措辞不一致] → 每节动笔前重读对应 spec requirement
  原文（Keyboard input forwarding / 原生控制台渲染 / 断开重连恢复），
  引用条款只抄现文不凭记忆
- [历史信息在重写中丢失] → D2 降档存档；改写 diff 逐段对照旧文核对
  "未来重评信号"是否全部有去处（保留/销号/改述三选一，不留悬空）
- [范围蔓延到其他文档] → Non-Goals 明列两份不改的文档及理由

## Migration Plan

单 commit 文档对齐（`docs:` 前缀），无部署/回滚序列；回滚 = revert
该 commit。若与并行 change 的文档改动冲突，以冲突解决为准、不改变本
design 的四档处置。

## Open Questions

（无——四档处置与逐节去向已在 proposal/design 定死，实施无待决点）
