//! `workspace-subsystem` — Solution/Project 域的总线服务（change solution-service,
//! design D1/D2）：加载/解析 `balabala.solutions.json`、配置语义（注册门控 /
//! git 口子）、向资产侧交出 Project 描述树；**对 module 与资产零感知**。
//!
//! 形态对齐 `agent-subsystem`：`contract`（线合同）+ `service`（Service impl）+
//! `valid_checker`（幂等工具，View/Server 共用）+ `loader`（解析内核，
//! design D8 同步入口）+ `git`（系统 git 统一出口, change
//! solution-git-worktree design D6）+ `lifecycle`（workspace 生命周期纯
//! 函数：两文件契约 / marker 校验 / 创建落盘 / launcher 预检判决，
//! change merge-workspace-domain 1.2 —— 服务未起也可调）。

pub mod assembly;
pub mod contract;
pub mod git;
pub mod lifecycle;
pub mod loader;
pub mod service;
pub mod valid_checker;

#[cfg(test)]
mod testkit;

pub use contract::{
    ACTION_CONFIGURE, ACTION_CONFIGURE_OPEN, ACTION_CREATE, ACTION_CREATE_WORKTREE,
    ACTION_DELETE_WORKTREE, ACTION_PULL, ACTION_PUSH, ACTION_SYNC_PROJECT_FROM_WORKTREE,
    ACTION_SYNC_WORKTREE_FROM_PROJECT, ActionChild, ActionDesc, ActionInvoke, ExecutedBy,
    GitOpFinished, LoadError, OpError, ProjectDesc, ProjectNode, ProjectTree,
    RepoState, RepoStatus, SOLUTION_NODE_PREFIX, SolutionItem, SolutionNode, TreeSnapshot,
    WorktreeNode, action_args, action_label, badge_key, parse_solution_node,
    project_actions, project_node_id, solution_actions, solution_node_id, worktree_actions,
    worktree_display_name,
};
/// 幂等工具 crate 根导出（design D6: View/Server 共用同一实现）。
pub use valid_checker::{configure_is_noop, create_is_noop, path_taken};
pub mod vm;
/// change workspace-view-crate-move (design D2): workspace 域 view 块 —
/// 面板只表达语义, 宿主窄缝 (WorkspaceOverviewHost) 实现在 bin 的 src/shell。
pub mod view;
// T1 插件/内置统一注册入口：把本 crate 的 `assembly::subsystems()` 声明进宿主共享 `Skeleton`。
app_core::export_plugin!(workspace_register, "workspace");
