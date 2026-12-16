# Proposal

## Why

打包后的应用（Finder / `open` 启动）里，会话内 `/resume` 选择器列表恒空：
选择器把列表作用域锚在 **GUI 进程自己的 `current_dir()`** 上（上游
`list_sessions_json()` 未注入锚点时的回退链），而会话文件写在 spawn 时显式
传入的项目根（`~/.pi/agent/sessions/--<root>--`）。Finder 启动的进程 cwd 是
`/`，派生出的目录 `--` 不存在 → 恒空；只有"从项目根用终端启动"时两个 cwd
恰好相等，问题被掩盖。上游 pi-shell-rs pinned rev `a39907a` 已带
`fix-resume-list-cwd-scope` 的锚点注入 API（`GPUIAgentTerminal::
set_session_cwd`），本仓从未调用，恒走回退分支 —— 上游 proposal 里
"漏接一处即回退进程 cwd" 说的正是这里。

## What Changes

- **挂载链注入锚点**：`mount_attached` 在 `GPUIAgentTerminal::from_parts`
  之后调用现成的 `set_session_cwd(Some(project_root))`，让 `/resume`
  选择器（及其同源的宿主 `list_session`）锚到会话 `pi` 的运行目录。
- **挂载链携带 root**：`mount_attached` 现有入参只有 `SessionId`（u64）与
  `AttachOk`（不含 root），改为在挂载时从会话投影按 id 取
  `SessionInfo.project_root` 注入（与 spawn 的 `LaunchOpts.root` 同源）。
- **不改进程 cwd**：不调用 `set_current_dir` —— 多个项目共用一个进程
  cwd，改它只会把别的会话的列表也带偏（上游同款判决）。
- **兜底不加重**：投影查不到 root 时保持锚点 `None`（回退进程 cwd，即
  今日行为），挂载本身不受影响。

## Capabilities

### New Capabilities

（无）

### Modified Capabilities

- `agent-shell`: 新增"resume 列表按会话工作目录锚定"需求 —— 会话恢复
  选择器的列表范围由该会话 `pi` 进程的工作目录（项目根 / worktree 路径）
  决定，与应用进程的启动目录无关。

## Impact

- 代码：`src/app.rs`（`mount_attached` 签名与挂载链调用点；root 取自
  `domains.sessions_view()` 投影）。
- 上游依赖：只用 pi-shell-rs pinned rev `a39907a` 现成入口
  （`GPUIAgentTerminal::set_session_cwd` → `App::set_session_cwd` →
  `list_sessions_json_at`），不改上游、不升 rev。
- 行为：打包启动 / 从任意目录启动时，`/resume` 列出会话自身工作目录下的
  历史会话；从项目根终端启动的既有行为逐字节不变（锚点值相同）。
- 不受影响：`HostApi` 本仓未接线（无调用点），信任注入、spawn cwd、
  会话持久化语义均不动。
