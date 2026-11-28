# Proposal

## Why

控制台当前经两段"假装是终端"的管线渲染：pi-shell-rs 把结构化会话压成
ratatui 单元格 → ANSI 字节 → 我们再用 vt100 逐格解回 GPUI 画字符格——
cell 网格的全部复杂度（字体度量、无漂移契约、坐标选区、宽字符占位）都是
这次往返的衍生成本。上游 pi-shell-rs 已交付 `gpui-support` 构建模式：
`GPUIAgentTerminal` 以 gpui-kit 内建控件原生渲染会话（与本仓同框架同
版本），并即将补齐宿主直嵌缝（上游 `add-host-embed`）与输出区选区全覆盖
（上游 `add-output-area-selection`）。远期规划
`Docs/future-agent-terminal-native-rpc.md` 记录的换代方向，其触发条件
"pi 侧主动推力"已经到达。

## What Changes

- **直接替换（不留 ANSI 双轨）**：控制台中心面板改为挂载上游
  `GPUIAgentTerminal` 组件；删除本仓 vt100 解析、cell 网格构建/绘制、
  网格度量、坐标换选区、按键→crossterm 映射、滚轮行数换算、网格尺寸
  传播整层。
- **会话所有权定型**：服务侧（AgentEntity）持有 `RpcSession`（pi 进程
  生死、close = shutdown 语义不变）；组件是可销毁可重连的视图。新增
  **attach 地址登记**：GUI 建组件后经 envelope 把组件的 kameo 身份登记到
  服务配对表（1:1，活配对拒绝/陈旧替换），回执携带全 Clone 句柄
  （路由 actor 引用 + 命令句柄 + 探活快照）。
- **分域通信**：控制面（create/attach/close/sessions_changed/徽章）继续
  走 envelope 总线；数据面（事件流/命令）kameo 直连组件，不倒进 envelope。
- **切换与重连**：会话切换 = 常驻组件可见性挪动（零重接、零重放）；
  组件销毁后重连 = `get_state` + `get_messages` 恢复链补历史（客户端态
  草稿/队列/滚动/展开不恢复，已定）。
- **状态徽章换源**：`starting/running/exited` 由服务经上游 liveness
  观察口推导（进程存活/已见事件/已关闭），不再从 drain 字节观测。
- **选区行为换代**：拖选/`Cmd+C` 复制改由框架窗口级选区承载
  （上游选区全覆盖补齐工具卡/`!bash`/通知）；cell 坐标选区语义消亡。
- **BREAKING（规格层）**：`agent-shell` 删 8 / 改 11 / 留 13，并新增
  原生渲染、组件-会话绑定、断开重连恢复 3 条需求；`theming` 中 ANSI 调色板与
  TuiTheme 注入路径作废，会话内容随框架全局主题。
- **依赖**：pi-shell-rs pin 跟进 + 启用 `features = ["gpui-support"]`
  （kameo/tokio 随之进宿主编译面，推翻 Cargo.toml "kameo 不在宿主侧"
  的 D11 注记，记入 design）。

## Capabilities

### New Capabilities

（无）

### Modified Capabilities

- `agent-shell`：渲染模型从 cell 网格换代为原生组件（删终端绘制/网格
  契约/坐标换算类 8 条）、键盘/退出观测/滚轮族/选区四类共 11 条按
  组件与框架机制改写（可观察行为保留）；新增原生渲染、组件-会话绑定
  （attach/1:1/常驻切换）、断开重连恢复 3 条需求。
- `theming`：终端网格默认色与 ANSI 0-15 调色板需求随 cell 网格消亡
  （REMOVED）；"会话内容随注入配色"改写为"会话内容随框架全局主题"
  （GPUI 组件读 gpui_kit 全局 Theme，无注入通路）。

### 不受影响（已核查）

`app-menu-bar`（Edit>Copy 需求不指定选区机制，改写后仍满足）、
`center-tabs`（console 恒首 tab 不变）、`debug-console`、
`service-routing`/`service-lifecycle`（FrameBytes/input 消息契约从未
入规格，仅在 agent-service design 中）。

## Impact

- **代码**：`crates/agent-service/src/terminal/mod.rs`（3156 行整层
  弃换）、`shell.rs`（ANSI drain 路径）、`contract.rs`（frame/input/
  resize/theme 消息退役，增 attach 契约）、`service.rs`（drain tick 与
  字节状态观测换 liveness）、`src/app.rs`（send_key/text/wheel/click、
  propagate_grid_size 消亡）、`src/service_layer.rs`、`Cargo.toml`
  （pi-shell-rs feature + kameo 注记推翻）。
- **测试**：`tests/embed_layout.rs`、选区/网格/字体契约测试删除或换底座
  重钉（拖选 → Cmd+C → 剪贴板行为断言）；菜单 Copy enable 链改读框架
  选区；新增 attach 配对、重连恢复、"流式中重连"竞态（R1）集成测试。
- **顺序约束**：① 上游两 change（`add-host-embed` +
  `add-output-area-selection`）归档发版 → 本仓 pin 跟进为硬前置；
  ② 在途 `add-theme-preference`（8/9）先归档，`theming` delta 再同步
  （两 change 改不同 requirement，delta 文件无冲突，归档按序即可）。
- **文档**：`Docs/future-agent-terminal-native-rpc.md` 标记为已交付；
  `Cargo.toml` D11 注记与 agent-service 消息契约表随 design 更新。
