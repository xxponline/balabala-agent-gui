# Tasks

## 1. 修复与验证

- [x] 1.1 `on_create_worktree` 中 `create_dir_all` 后 canonicalize `parent`
      （过 `strip_verbatim_prefix`），验证：`cargo check --workspace` 通过
- [x] 1.2 补服务端断言：create 回执的 `GitOpFinished.statuses[].path` 与
      git 枚举出的行路径同口径（测试工作区路径含 symlink 时二者相等），
      验证：`cargo test -p solution-service worktree` 相关测试通过
- [x] 1.3 全量验证：`cargo test app::tests::repo_badge_follows_git_outcomes`
      在 macOS 上转绿（「新行即绿」段），`cargo test --workspace` 无回归

## 2. 收尾

- [x] 2.1 `openspec validate fix-worktree-badge-canonical-path --strict` 通过
      （`skip_specs: true`，无规格 delta）
