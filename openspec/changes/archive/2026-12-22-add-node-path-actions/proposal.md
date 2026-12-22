# Proposal

## Why

资产树的每一行右键都能「复制路径」和「在 Finder 显示」，但 workspace-overview
左槽的 project / worktree 行只能做 git 或会话相关动作 —— 操作者想跳到某个项目或
worktree 的目录、或把路径贴进终端，只能靠行内 tooltip 手抄路径。这两个节点本来
就各持一条绝对路径，能力（剪贴板、OS reveal）也已在视图层落地过一遍，缺的只是
把声明挂上去。

## What Changes

- **契约声明**：`project_actions()` / `worktree_actions()` 尾部各追加两项
  `ExecutedBy::View` 描述符 ——「复制路径」（id 与 `core::contract::asset` 的
  `ACTION_COPY_PATH` 同一词汇）与「在 Finder 显示」（`ACTION_REVEAL`）；既有
  git / worktree / `+ agent` 项与顺序不动，服务端 `on_op` 无新增分派臂。
- **视图执行**：workspace-overview 的 `activate_view_action` 新增这两个分支 ——
  路径取该行的目录（project 行 = project root，worktree 行 = worktree path），
  `复制路径` 写剪贴板，`在 Finder 显示` 调共享 reveal helper；全程零 invoke。
  solution 行与 agent 行不动。
- **共享 reveal helper**：把 `asset-subsystem` 里私有的 `reveal_in_finder`
  提到 `core_ui`，资产树与 workspace-overview 共用同一处 `open -R`（非 macOS
  no-op）。
- **标签与语义与资产树一致**：「在 Finder 显示」= `open -R <path>`（定位选中该
  项本身），不是 `open <path>`。

## Capabilities

### New Capabilities

（无——这是既有节点动作模型的新声明与新视图执行分支，不引入新的能力面。）

### Modified Capabilities

- `workspace-overview`: 新增需求「project / worktree 行右键提供路径动作」——
  菜单项由服务声明、视图执行、零 invoke；激活「复制路径」写该行绝对路径进剪贴板，
  激活「在 Finder 显示」在系统文件管理器中定位该路径。

## Impact

- `crates/core/src/contract/workspace.rs`：`project_actions()` /
  `worktree_actions()` 追加两个视图执行描述符；复用
  `core::contract::asset` 的 `ACTION_COPY_PATH` / `ACTION_REVEAL` 常量与文案。
- `crates/workspace-subsystem/src/view/mod.rs`：`activate_view_action` 新增
  两个分支（路径 = `SessionLocation.working_dir`）；相关测试。
- `crates/core-ui/src/lib.rs`（新模块，如 `os`）：共享 `reveal_in_finder`。
- `crates/asset-subsystem/src/view/mod.rs`：私有 `reveal_in_finder` 改为调用
  共享 helper。
- 不改动：`ws_view()` 快照形状（`ProjectRow.root` / `WorktreeRow.path` 已够用）、
  service 的 `on_op` 分派、solution 行与 agent 行的菜单。
