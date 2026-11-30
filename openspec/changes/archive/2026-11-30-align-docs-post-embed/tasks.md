# Tasks

## 1. 代码陈旧注释清扫

- [x] 1.1 `src/shell/mod.rs:29` 注释去掉对已删 `AppTerminalBus` 的援引，
      保留"面板只表达语义、不直触 `TerminalApp`"的原则陈述（design D4）。
      验证：`rg "AppTerminalBus" src/` 零命中；`cargo check --all-targets`
      0 errors（注释级改动编译无扰）

## 2. `Docs/pending-decisions.md` 逐节对齐

- [x] 2.1 头注推进对齐轮次："最近一次对齐: 2026-11-30 (change
      `embed-gpui-agent-terminal` 落地后)"，原 2026-11-19 行降为"上一次"
      链式记录。验证：头注含新日期与 change 名，旧行保留
- [x] 2.2 **多 agent 的 IO 调度**整节重写（design D1 档 1 + D2/D3）：
      当前选择 = 上游 `GPUIAgentTerminal` 组件自渲染（宿主零帧管线、
      零输入转发）；现"当前选择"整段降为"上一版 (2026-11-19)"存档；
      备选 A/B 销号（各写明被什么解决）、C 改述（线程数问题移交上游）；
      term-rate 实测段随工具删除移除。验证：新段不出现 `AnsiBuffer`/
      `FrameBytes`/50ms drain/`vt100` 字样（除降档存档段）；三个备选
      方案均有明确去向（销号×2/改述×1）
- [x] 2.3 **终端尺寸 (resize) 同步**节状态改写（档 2）：状态 = "已随
      渲染层删除"——spec 两条 requirement 与 `vt100::set_size`/
      `EmbeddedApp::resize` 已删，resize 归上游组件自有 text metrics。
      验证：`rg "Adaptive terminal grid|Grid resize propagation"
      openspec/specs/agent-shell/spec.md` 零命中与文档陈述一致；节内
      不再把已删 API 列为"已落地"
- [x] 2.4 **Agent 关闭的优雅退出**节更新（档 2）：当前选择 = `rpc_io.rs
      ::shutdown()` 现状（`UiEvent::Shutdown` 与 embed 注入通道已删）；
      "要做的事"（注入 `\x04`）前提消失，重述到 RPC 关闭链。验证：
      `rg "UiEvent" crates/agent-service/src/` 零命中与陈述一致；节内
      无"经 embed 注入通道"的现行表述
- [x] 2.5 **键盘输入范围 (Ctrl 组合键)**节按新 spec 重写（档 2）：对照
      `Keyboard input forwarding` requirement 现文——可交付集合 +
      "console surface 自有快捷键不作 raw bytes 下发"；字面
      `Ctrl-combination keys SHALL NOT be delivered` 与 GUI 侧
      `handle_key_down` 早退均不再作为现行机制陈述。验证：`rg
      "handle_key_down" src/` 零命中与陈述一致；节内条款引用与 spec
      原文逐字可对
- [x] 2.6 **IME preedit**节"要做的事"重述（档 2）：落点从"vt100 网格
      底部预览行"改为 input editor 路径（spec 已定案 preedit 由 input
      editor 本地渲染）。验证：`rg "vt100" Docs/pending-decisions.md`
      仅命中历史/存档标注段
- [x] 2.7 **Streaming 活动指示**节背景更新（档 3）：已删测试
      `status_badge_refreshes_via_drain_loop` 与 drain 链的引用改为
      `liveness()` 三原子位 + status 轮询，守卫测试名改
      `liveness_no_subscription.rs`。验证：`rg "drain_loop" Docs/
      pending-decisions.md` 零命中；新测试名 `rg` 存在
- [x] 2.8 **一步切 pane focus** 尾注与 **pi-shell-rs 不处理 Tab 键**
      节复验叙述更新（档 3）："Terminal context 绑定"/embed 注入路径的
      机制引用改述（Tab 键节"已解决"结论不变）。验证：两节内已删机制
      引用仅存于明确标注的历史叙述

## 3. 集成核对

- [x] 3.1 全量陈旧标识符扫描（design D5）：`rg "AnsiBuffer|FrameBytes|
      AppTerminalBus|UiEvent|status_badge_refreshes_via_drain_loop|
      term_rate" Docs/pending-decisions.md src/shell/mod.rs` —— 每处
      命中人工确认位于降档存档段；文档内提及的测试名/类型名逐一 `rg`
      确认仍存在。验证：命中清单全部有"存档段"归属，无现行陈述残留
- [x] 3.2 编译与既有测试无扰：`cargo check --all-targets` 0 errors；
      `cargo test --workspace -- --skip repo_badge_follows_git_outcomes`
      0 failed（纯文档+注释改动，测试全绿为回归护栏）。验证：两条命令
      输出如述

## Workflow follow-up

- `openspec validate "align-docs-post-embed"` → 0 failed（对基线 warnings）
- 实现完成并经用户确认后：`openspec archive "align-docs-post-embed" --yes`
- 单 commit（`docs:` 前缀，feat 无涉）并推送
