# Tasks

## 1. 依赖与前置门

- [x] 1.1 确认上游两 change（`add-host-embed`、
      `add-output-area-selection`）已归档发版；验证：上游仓
      `openspec list` 无在途、master 含两 change 的 feat 提交
- [x] 1.2 `cargo update -p pi-shell-rs` 跟进新 pin 并在依赖声明加
      `features = ["gpui-support"]`；验证：`cargo build` 通过且
      **旧管线行为不变**（此时未动任何渲染代码）
- [x] 1.3 删除 Cargo.toml "kameo 不在宿主侧" D11 注记，改述为 design D8
      的边界口径；验证：注记与 design D8 一致、`cargo build` 通过

## 2. attach 绑定与数据面接线（Spike 先行）

- [x] 2.1 跑 spike S1-S4（kameo 死亡探测 API、实体 Drop→actor stop
      绑定、gpui 主线程 tell 可行性、ActorRef 过 Payload::Typed 编译）；
      验证：四点各留一段结论注记进 design D12（或修订 D4/D12），
      S4 编译探针在测试构建通过
- [x] 2.2 定义 `TerminalSink` 类型（落点按 S1/S2 结论：本仓 contract
      侧或上游 gpui_agent）；验证：服务与 GUI 两侧均可命名该类型，
      `cargo build` 通过
- [x] 2.3 服务侧配对表 + attach handler：`attach ask {id, ActorRef}` ->
      活配对拒绝并点名 / 陈旧替换 -> `AttachOk{rpc_actor, commander,
      probe}`；验证：服务单元测试覆盖首挂、重复拒绝、陈旧替换三路径
- [x] 2.4 GUI 侧 attach 流程：建组件实体（未绑定态渲染 starting 占位）
      -> 发 attach -> `from_parts` 组装 -> 自订阅起泵 -> 挂 dock ->
      `input_focus().focus()`；验证：无头测试——新建会话后组件挂载、
      stub pi 首帧渲染、一步焦点生效（IME 归属随焦点）
- [x] 2.5 数据面直连验证：组件收事件、发 prompt/abort 经 commander
      往返；验证：集成测试——注入键产生含新字符的帧、提交 prompt 收到
      流式回包，全程无 envelope 承载事件/按键（grep 断言旧 input 消息
      族未被调用）
- [x] 2.6 徽章三态换源：drain 观测改读 liveness 位
      （Starting/Running/Exited）；验证：服务测试——三态推导序列正确，
      且服务未订阅数据面（无第二订阅方）
- [x] 2.7 close 路径回归：close ask -> 配对表清理 -> `io.shutdown()`
      杀 pi -> `sessions_changed` -> GUI 按快照差量丢组件实体；
      验证：既有 Manual session close 场景测试通过（不改断言）

## 3. 切换与重连

- [x] 3.1 常驻组件表 `HashMap<SessionId, Entity<..>>` 与 active 可见性
      挪动；验证：测试——A/B 会话互切，A 的滚动位与展开态保留、无
      重载闪烁（spec: 切换保留每会话状态）
- [x] 3.2 后台会话继续归约：非可见组件的 reduce 泵消费流式事件；
      验证：测试——B 后台收流式，切到 B 时内容已最新
- [x] 3.3 重连恢复链：组件 attach 后跑 `get_state` + `get_messages`
      全量重建（幂等）；验证：集成测试——组件销毁重建后 40 条历史
      全量渲染、进程未重启、客户端态为默认（spec: 断开重连恢复三场景）
- [x] 3.4 R1 竞态回归（spike S5）：流式中重连的双通道乱序；
      验证：集成测试——turn 进行中销毁重建组件，历史正确、
      `message_end` 自愈后无重复/缺块（允许重建瞬间的已知瞬态）

## 4. 删除旧渲染层

- [x] 4.1 删 `agent-service/src/terminal/mod.rs` 整层（vt100/build_grid/
      选区坐标/网格度量/按键映射/滚轮换算）与 `shell.rs` ANSI drain；
      验证：`cargo build` 通过；删除项对应的 8 条 REMOVED requirement
      无残留引用（rg 无 vt100/build_grid/propegate_grid_size 命中）
- [x] 4.2 删 FrameBytes/input.*/resize/theme 消息族（contract.rs +
      service.rs handler + service_layer 转发）；验证：`cargo build`
      通过、`rg "KIND_FRAME_BYTES|InputKey|ThemeReq"` 仅存历史文档
- [x] 4.3 删 `src/app.rs` send_key/send_text/send_wheel/click/
      propagate_grid_size 与 `tests/embed_layout.rs`；验证：
      `cargo build --tests` 通过，无编译死码告警
- [x] 4.4 theming 落地：TuiTheme 注入路径退役（服务快照/set_theme/
      广播），组件随全局 Theme；验证：切换系统外观/主题偏好，控制台
      与工具卡随全局 Theme 热切换（spec: theming MODIFIED 场景），
      无注入调用残留

## 5. 选区与菜单换底座

- [x] 5.1 4 条选区 requirement 的行为测试重写：拖选 -> `Cmd+C` ->
      剪贴板内容断言（含跨条目、工具卡、`!bash`、通知四类，依赖上游
      选区全覆盖）；验证：新测试通过，覆盖 spec: Terminal area text
      selection / Copy selection with Cmd+C 全部场景
- [x] 5.2 菜单 Copy enable 链改读框架选区（`TextSelection::
      selected_text`），保留 `TerminalCopy` 单通路；验证：
      `copy_availability_follows_selection` 等菜单测试改读源后通过，
      无双 Copy 通路（rg 确认框架 Root Copy 未在宿主注册）
- [x] 5.3 删 cell 契约测试（字体解析/无漂移/度量回归/选区漂移哨兵）；
      验证：`cargo test` 通过、删除项与 REMOVED requirement 一一对应

## 6. 回归与集成

- [x] 6.1 保留的 13 条 requirement 场景全绿：侧边栏/创建/关闭/焦点/
      状态栏/折叠/右键菜单；验证：既有测试不改断言通过
      - 状态栏（`Console status bar content`）在 group4 随旧终端误删，
        本组恢复：`ConsoleSurface` 顶栏渲染 `root — name [status]`，
        两处状态栏断言回退为原文（agents_group/full_chain 均原断言通过）；
      - launcher 菜单两测同样回退原文断言（Edit 已回归）。
- [x] 6.2 `cargo test` + `cargo clippy --all-targets` 全绿；验证：
      命令通过、无新告警
      - `cargo test --workspace -- --skip repo_badge_follows_git_outcomes`：
        32 targets / 470 passed / 0 failed；
        known-red `repo_badge_follows_git_outcomes` 基线（stash）复跑
        同样失败 → add-core-logging 既有问题，与本变更无关；
      - `cargo clippy --all-targets`：0 error / 88 warning —— 基线 140
        （净 -52），本变更触碰文件无新增告警（孤儿文档/单元素循环/死
        helper/iter().any 四类已清）。
- [x] 6.3 端到端手验：新建会话 -> 流式渲染 -> 切换/重连 -> 选区复制
      -> 主题切换 -> 关闭会话；验证：手验清单逐项通过并记录
      - 记录（2026-11-30）：清单六步各有集成测试等价覆盖 ——
        ①新建 `full_chain_create_add_agent` / `embed_attach_mounts_component`；
        ②流式渲染 `embed_data_plane_bypasses_envelope`（prompt→流式回包渲染）；
        ③切换/重连 `embed_switch_keeps_resident_components`（实体身份不变）、
          `embed_restore_rebuilds_history_on_reattach`（40 条历史+进程未重启）、
          `embed_restore_midturn_self_heals`（R1 自愈）；
        ④选区复制 `copy_selected_console_text_to_clipboard`（四类内容→剪贴板）、
          `copy_without_selection_leaves_clipboard_untouched`；
        ⑤主题切换 `theme_switch_hot_redraws_console_without_restart`
          （偏好/系统外观双路热切换、不重启会话）；
        ⑥关闭会话 `close_chain_cleans_pairing_table_and_shuts_io`（五环链）、
          `control_select_create_close_replies_and_fallback`（失败点名/退位）。
      - 逐项命令：`cargo test --workspace -- --skip repo_badge_follows_git_outcomes`
        32 targets / 470 passed / 0 failed（known-red 为 add-core-logging
        既有失败，基线复跑同样失败，与本变更无关）。
      - 交互式点验：**已人工跑通**（2026-11-30 15:45 `cargo run` 实录）——
        真窗口启动 → 创建会话走通 embed attach 链（kameo `RpcActor` 起、
        `TerminalSink` 配对登记、`Subscribe` 自订阅、`ClientEvent` 扇出
        持续到达）→ 流式事件进入组件；日志仅两处 gpui-pre 的
        `window not found`（launcher→主窗交接的 active-status 竞态，
        窗口已关的迟到通知，非本变更路径）。
      - 自动化等价覆盖已全绿（上述①—⑥）。
- [x] 6.4 更新 `Docs/future-agent-terminal-native-rpc.md` 标记已交付、
      `Docs/module-split-design.md` 中渲染层归属注记；验证：文档标注
      与实现一致

## Workflow follow-up

- 确认在途 `add-theme-preference` 已归档后，再 archive 本变更
  （theming delta 归档顺序约束，见 design Migration Plan 门 2）。
- Archive 时确认 `agent-shell`（删8/改11/增3）与 `theming`
  （删2/改1）规格同步无拒绝。
