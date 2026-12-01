# Design

## Context

徽标链：`GitOpFinished.statuses[].path` → `repo_status[badge_key(path)]`；
渲染时行按自身路径 `repo_badge(row_path)` 查同键。`badge_key` 只归一分隔符
（`contract.rs:340`），不碰 symlink。worktree 行路径来自 git 枚举（realpath，
macOS 上 `/var` → `/private/var`），而 `on_create_worktree` 的 `target`
= 绑定 `ws_dir.join(WORKTREES_DIR).join(name)` —— `ws_dir` 是用户打开工作区
时的原文路径，含 symlink 时两形态不一致 → 键查不到 → 新行恒 unknown。
sync/delete/pull/push 的 target 取自行上 node（canonical），无此问题。

## Goals / Non-Goals

**Goals:**

- 创建 worktree 回传的徽标 path 与行路径（git 枚举口径）恒等，任何平台任何
  symlink 形态下「新行即绿」成立。

**Non-Goals:**

- 不改 `badge_key`/`repo_badge`（central 归一化需对每行每次渲染做
  `fs::canonicalize` 系统调用，且项目行按 item 原文路径渲染，两侧口径会引入
  新的不对称）。
- 不动其他 git 操作的 target 推导（它们取自 row node，已正确）。

## Decisions

### D1: 在 `on_create_worktree` 里 canonicalize 父目录

`create_dir_all(&parent)` 成功后：

```rust
let parent = std::fs::canonicalize(&parent)
    .map(|p| loader::strip_verbatim_prefix(&p))
    .unwrap_or(parent);
```

- 归一发生在目录已存在之后（canonicalize 才会成功），失败兜底原文路径
  （行为不劣于现状）。
- `strip_verbatim_prefix` 处理 Windows `\\?\` 前缀 —— git 枚举不带该前缀，
  不剥掉会把 macOS 的修复在 Windows 上变成新的不匹配（仓内 `on_create` 已有
  同款先例）。
- 替代方案（在 `service_layer` 插入/查询两侧 central canonicalize）被否：
  每渲染帧每行一次系统调用，且项目行（item 原文路径）与 worktree 行
  （realpath）两种口径并存，central 归一无法同时满足两侧。

## Risks / Trade-offs

- [Windows 上 canonicalize 引入 `\\?\`] → D1 已内联 `strip_verbatim_prefix`
  消解（有单测先例 `strip_verbatim_prefix_three_forms_and_idempotent`）。
- [canonicalize 依赖目录存在] → 紧跟 `create_dir_all` 成功分支；失败兜底原文，
  不引入新的失败路径。

## Migration Plan

无数据/格式变更。回滚 = revert 该函数内两行。

## Open Questions

无。
