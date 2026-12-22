# Design

## Context

见 proposal.md — Why。约束形状：

- 左槽菜单完全由服务的节点快照派生（`node-actions`）：`project_actions()` /
  `worktree_actions()` 在 `crates/core/src/contract/workspace.rs` 声明
  `ActionDesc`，视图按 `execution` 分流 —— `ExecutedBy::View` 走
  `activate_view_action`（零 invoke），`ExecutedBy::Service` 走 `invoke_action`。
- 资产树已有同一对能力的单源实现：`core::contract::asset::view_row_actions()`
  返回 `Arc<[ActionDesc]>`（两项：`ACTION_COPY_PATH`「复制路径」、`ACTION_REVEAL`
  「在 Finder 显示」，均 `ExecutedBy::View`），`asset-subsystem` 视图内执行
  （剪贴板 + 私有 `reveal_in_finder`）。
- 两行都已有自己的绝对路径：project 行 `ProjectRow.root`，worktree 行
  `WorktreeRow.path`；`build_project_row` / `build_worktree_row` 的菜单闭包里
  已各自持有它（并已构造 `SessionLocation`）。

## Goals / Non-Goals

**Goals:**
- project / worktree 行菜单尾部多出两个路径动作，行为与资产树逐字一致。
- 能力 id、文案、OS 命令单源 —— 不出现第二份拷贝。

**Non-Goals:**
- 不动 solution 行（多路径，无单一「路径」）与 agent 行。
- 不改 `WsView` / `SidebarSnapshot` 形状、不改 service 的 `on_op` 分派、
  不落盘、不加设置项。
- 不做非 macOS 的 reveal 实现（沿用资产树 v1 口径：非 macOS no-op）。

## Decisions

**D1 直接复用 `asset::view_row_actions()`，不自建两份 `ActionDesc`。**
`project_actions()` / `worktree_actions()` 尾部 `extend` 这同一对描述符。
理由：id（按 id 路由）、文案、「视图执行」三元组天然同源，改一处两边同步；
同为 `ExecutedBy::View` 且无勾选态，形状完全匹配。备选：在 workspace 契约里
手写两个描述符并引用 `ACTION_COPY_PATH` / `ACTION_REVEAL` 常量 —— 文案成第二
份拷贝，漂移风险。代价：`core::contract::workspace` 需 `use` asset 的
`view_row_actions`（同在 core crate，无跨 crate 依赖变化）。

**D2 `activate_view_action` 显式收行路径参数，而非借 `SessionLocation.working_dir`。**
签名扩为 `activate_view_action(action_id, row_path: &Path, location, window, cx)`，
两个调用点传各自的 `root` / `w.path`。理由：路径动作的输入是「这一行的目录」，
与会话归属是两回事；眼下 `working_dir` 恰好等于行路径，但借用它会把两个语义
绑死，日后 project 行若支持子目录会话就会错。备选：读 `location.working_dir` ——
零签名改动，但耦合。

**D3 `reveal_in_finder` 提到 `core_ui`，两处共用。**
新模块 `core_ui::os`（`pub fn reveal_in_finder(path: &Path)`：macOS 走
`Command::new("open").args(["-R", path])`，其余平台 no-op）；`asset-subsystem`
私有函数删除并改调它。理由：一条 OS 命令单源；两个 crate 都已依赖 core-ui，
无新依赖。备选：workspace-subsystem 复制一份 5 行函数 —— 改动更小但命令双份。

**D4 视图执行失败按 id 路由的口径不变。**
两项都是「发起即生效」的视图能力，无失败回执面（`open` 的 spawn 错误沿用资产树
的 `let _ =`），因此不进 `action_label()` 静态表、不产生 notice；`on_op` 无需
新臂（真被 invoke 仍是 `UnknownAction`）。

**D5 测试口径沿用资产树。**
- 契约测试：`project_actions` / `worktree_actions` 尾部两项 id = `copy-path` /
  `reveal`、label、`ExecutedBy::View`；`solution_actions` / `agent_actions` 不含。
- 面板测试（`panel_tests.rs`，照 `agent_row_rename_entry_...` 的右键流程）：
  右键 project 行、worktree 行 → 菜单尾部两项 → 点「复制路径」→ 剪贴板等于该行
  路径，且 `host.invoked` 为空。
- 「在 Finder 显示」只断言菜单列出该项，**不点击** —— 点了会真 spawn `open -R`
  拉 Finder 窗口（资产树测试同口径）。

## Risks / Trade-offs

- [测试若点击「在 Finder 显示」会真开 Finder] → 面板测试不点击它；能力本身与
  资产树共用同一 helper，由资产树既有口径覆盖。
- [跨契约模块引用（workspace → asset 的 `view_row_actions`）] → 同在
  `core::contract`，名字直白；若日后能力词汇需上移，可再提到共用模块，本 change
  不做。
- [project / worktree 菜单变长（project 最多 6 项）] → 路径动作尾随其后，不打乱
  git / 会话入口的既有相对顺序。

## Migration Plan

纯增量，无数据/配置迁移；回滚即删两个 `extend` 与 `activate_view_action` 两臂。
