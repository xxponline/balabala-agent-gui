//! Workspace 实体: 单实例工作区 (change: single-workspace-project-model)。
//!
//! 一个应用实例同时只打开一个 workspace (design D1): 目录本身即工作区,
//! Solution/Project 域状态归 solution 服务 (change solution-service 5.4:
//! 视图经服务镜像读), 会话按 Project 挂载。持久化分工: workspace 内文件
//! 见 `crate::project_model`, 全局历史见 `history`, legacy 迁移见 `store`。

pub mod history;
pub mod store;

// task 2.6 (D15): `Workspace` 实体迁 `view-model-layer`（模型区, 零 gpui）
// —— 它是 `WorkspaceVM` 的字段类型, 与域状态同居; 本模块保留原路径
// 兼容（`crate::workspace::Workspace`）与持久化分工（history/store）。
pub use view_model_layer::Workspace;
