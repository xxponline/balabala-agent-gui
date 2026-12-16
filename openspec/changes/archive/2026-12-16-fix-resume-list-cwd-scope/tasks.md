# Tasks

## 1. 挂载链注入锚点（design D1/D2）

- [x] 1.1 在挂载链取出待注入的 root：按 `SessionId` 从
      `domains.sessions_view()` 查 `SessionInfo.project_root`，抽成纯函数
      （如 `project_root_of(&SessionView, SessionId) -> Option<PathBuf>`）
      并在 `mount_attached` 入参/调用点接上。验证：
      `cargo check` 通过；新增单测覆盖"命中返回该 root / 未命中返回
      `None`"两支（`cargo test project_root_of`）。
- [x] 1.2 在 `GPUIAgentTerminal::from_parts` 建出组件后、焦点与换底之前
      调 `set_session_cwd(Some(root))`；root 查不到时不调用（锚点保持
      `None` = 今日回退），挂载流程不受影响。验证：`cargo check` 通过；
      既有测试全绿（`cargo test`）；代码位置落在 `mount_attached` 内，
      使首挂与 stale-binding 重挂共用同一注入点（design D4）。
- [x] 1.3 确认注入值与 spawn 同源：断言/单测钉住注入的 root 即
      `LaunchOpts.root`（`insert_session(name, root, …)` 发布的同一值），
      未做 canon 化改写。验证：新增单测（同一 `LaunchOpts.root` 走
      投影 → 注入值逐字相等），`cargo test` 通过。

## 2. 回归与验收

- [x] 2.1 全量检查：`cargo check` 与 `cargo test` 全绿，既有测试零
      回归（含 `agent-shell` 相关挂载/切换测试）。验证：命令退出码 0。
- [x] 2.2 spec 场景"Packaged application lists sessions despite process
      cwd `/`"：真机 Finder（或 `open`）启动打包应用，进程 cwd 为 `/`，
      打开既有项目会话的 `/resume` → 列出 `~/.pi/agent/sessions/--<root>--`
      下的历史会话（修复前为空）。验证：截图或会话名清单与
      `ls ~/.pi/agent/sessions/--<root>--` 对齐。
- [x] 2.3 spec 场景"Launch directory does not leak"与"Each project's
      sessions stay in their own list"：从非项目根目录启动应用（终端
      `cd /tmp` 后启动），`/resume` 仍列会话自身 root 的会话；两个不同
      root 的会话各自只列自己的。验证：两项目列表互不串。
- [x] 2.4 重挂作用域（spec 场景"Re-attached console keeps the same
      scope"）：销毁组件后重新 attach 同一会话（stale-binding 重挂路径），
      `/resume` 列表与重挂前一致。验证：重挂前后列表条目相同；结构上由
      1.2 的注入点（每次 `mount_attached` 都注入）保证。
- [x] 2.5 跑 `openspec validate fix-resume-list-cwd-scope --strict` 与
      `scripts/acceptance-check.sh`，确认 delta 校验通过且验收体检无
      新增失败面。验证：两条命令均无失败输出。

## Workflow follow-up

- 实现完成并验收后，归档该 change（`openspec archive fix-resume-list-cwd-scope`），
  使 `agent-shell` delta 合入主 specs。
