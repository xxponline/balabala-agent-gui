# Proposal

## Why

创建 worktree 成功后新行的「绿」徽标在路径含 symlink 的工作区下永远落不到行上
（macOS `/var`、`/tmp`、用户自建软链皆可触发）：`on_create_worktree` 用绑定的
workspace 目录拼出 `GitOpFinished.statuses` 的 path（symlink 形态），而树里
worktree 行的路径来自 git 自己的枚举（realpath 形态）——`repo_badge()` 只经
`badge_key` 归一分隔符、不归一 symlink，于是键查不到行，新行恒为 unknown。
本 bug 由 change `solution-create-flags` 实施期排查暴露（macOS 上
`repo_badge_follows_git_outcomes` 失败的第二段根因；第一段为测试侧路径未归一，
已随该 change 修复）。

## What Changes

- `on_create_worktree` 在 `create_dir_all` 之后把 worktree 父目录 canonicalize
  （Windows 再过 `strip_verbatim_prefix` 去 `\\?\` 前缀），使回传徽标的 path
  与 git 枚举出的行路径同口径。
- sync / delete / pull / push 不受影响：它们的 target 来自行上的 node（已是
  canonical）。

## Capabilities

### New Capabilities

(none)

### Modified Capabilities

(none) — `solution-service` 的徽标需求（"every repository the run examined
badges clean on its row"、"never been observed SHALL badge as unknown"）已覆盖
正确行为；本 change 是实现违规的修复，规格文本不变，故 `.openspec.yaml` 设
`skip_specs: true`。

## Impact

- **Code**: `crates/solution-service/src/service.rs` 的 `on_create_worktree`
  （约 3 行）。
- **Tests**: `app::tests::repo_badge_follows_git_outcomes` 的「新行即绿」段
  即回归覆盖（macOS 上现必挂，修后转绿；Linux 因两形态相同而不可见）。
- **Specs**: 无变更。
