# Design

## Context

- **挂载链**（`src/app.rs`）：attach 回执 → `wants_mount()` → 后台
  `get_state` 探活 → `mount_attached` → `GPUIAgentTerminal::from_parts`
  （`src/app.rs:2031`）→ 焦点/换底/`finish_mount` 销账。`mount_attached`
  现有入参只有 `SessionId`（u64）与 `AttachOk`（`rpc_actor`/`commander`/
  `probe`，**不含 root**）。
- **上游锚点 API 已存在**：pinned rev `a39907a` 的 change
  `fix-resume-list-cwd-scope` 提供 `GPUIAgentTerminal::set_session_cwd`
  （`terminal.rs:1168`）→ `App::set_session_cwd`（规范化：相对路径绝对化
  + 剥 verbatim）→ `/resume` 选择器 `open_session_selector` 取
  `list_sessions_json_at(cwd)`；未注入（`None`）回退进程 `current_dir()`。
  本仓零调用，恒走回退分支。
- **root 的既有来源**：spawn 用 `LaunchOpts.root`（spec "Session working
  directory" 钉死 = 项目根/worktree 路径）；agent-service 注册表
  `insert_session(name, root, io)` 存同一值；投影 `SessionInfo.project_root`
  发布同一值。pi 把自己的 cwd 写进会话 header，列表目录
  `--<cwd>--` 由它派生。
- **本仓未接 `HostApi`**（grep 零调用点），宿主侧 `list_session` 不涉及；
  进程内无任何 `set_current_dir`。

动机见 proposal.md - Why。

## Goals / Non-Goals

**Goals:**

- `/resume` 列表在任何启动方式（Finder 打包启动、终端任意目录启动）下
  都锚到会话自身的工作目录。
- 只接上游现成入口：不改 pi-shell-rs、不升 rev、不复刻列表逻辑。
- 兜底不劣于今日：root 取不到时行为 = 现行为，挂载不失败。

**Non-Goals:**

- 会话持久化（spec "Collapse state and agent sessions SHALL NOT be
  persisted" 不动；本 change 只修**列表作用域**，不扩大恢复语义）。
- `HostApi::list_session` 接线（本仓无调用点，上游同源入口已随组件
  注入一并正确，未来接线时直接复用）。
- 上游 non-goal 的同源消费者：trust.json 的 `current_cwd_key`、路径补全
  的 cwd 消费（另行评估）。
- TUI 形态（进程 cwd 恒等于 pi cwd）行为——天然不变。

## Decisions

### D1 注入点 = `mount_attached` 内 `from_parts` 之后立刻注入

组件建出（`cx.new(|cx| GPUIAgentTerminal::from_parts(...))`）后、焦点与
换底之前，对组件实体调 `set_session_cwd(Some(root))`。上游注释明确
"不刷帧（调用发生在首帧之前）"——挂载路径正好满足；stale-binding 重挂
走同一条 `mount_attached`，组件是新建的，锚点按次生效（spec 场景
"Re-attached console keeps the same scope"）。

- **备选 B：`set_current_dir` 到项目根** —— 否决。GUI 多项目共用一个
  进程 cwd，chdir 只能对一个项目生效，别的会话列表照旧错；且污染宿主
  进程（上游 proposal 同款判决："embed 形态会污染宿主进程 cwd"）。
- **备选 C：扩 `AttachOk` 携带 root** —— 需要改 `agent-service` contract
  与 attach 回执构造链，收益仅是省一次投影查询。不值当；投影已经是
  既有发布面（零 contract 改动）。

### D2 root 来源 = 挂载时按 `SessionId` 查投影

`mount_attached`（或其调用点）经 `domains.sessions_view()` 按 id 取
`SessionInfo.project_root`。该值与 spawn 的 `LaunchOpts.root` 同源
（`insert_session(name, root, …)` 发布的就是它）。

**查不到 → 不注入**（锚点 `None` = 今日回退行为），挂载继续：会话行在
create 成功即发布、attach 回执在其后，正常路径必有；查不到是异常时序，
兜底保证"不比今天差"。

### D3 同源口径归上游，本仓不实现列表

列表目录派生、header.cwd 过滤、规范化全部走
`set_session_cwd` → `list_sessions_json_at`，本仓只负责把正确的 cwd
递进去。自己复刻列表 = 第二份口径，迟早与 pi 分叉。

### D4 每次挂载都注入，不做一次性/全局状态

锚点是组件级状态（上游 `App` 槽位），随组件生灭；不存在"进程级设置
一次"的路径——这正是 D1 选组件入口而非全局入口的原因。

## Risks / Trade-offs

- **[投影与挂载时序]** attach 回执先于投影可见 → 查不到走 D2 兜底
  （行为不劣于今日），测试钉住正常路径必注入。
- **[root 与 pi 实际 cwd 分叉]** 若未来投影 root 被 canon 化而 spawn
  仍传原值，列表会偏 → 两者必须同源（已有先例纪律：`src/vm/mod.rs:365`
  "改 canon 会让锚点失配"）；验收场景覆盖。
- **[上游 API 漂移]** rev 升级改 `set_session_cwd` 签名 → 直接调用，
  `cargo check` 编译期即断，无静默回退。
- **[只修了开发机]** 打包启动才暴露，本机验收必须真机 Finder 启动
  （见 tasks 验收项），不能只靠单元测试。

## Migration Plan

单 PR、无数据迁移、无配置变更。回滚 = 去掉注入行，行为退回今日
（锚点 `None` 回退进程 cwd），无残留状态。

## Open Questions

（无）
