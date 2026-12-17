//! `Workspace` 实体的再导出缝（change merge-workspace-domain 2.1）。
//!
//! `Workspace` 类型本体在 `workspace-subsystem::vm`（模型区, 零 gpui,
//! `WorkspaceVM` 的字段类型）；此处只留路径兼容 —— 主 crate 使用点
//! （`crate::vm::workspace::Workspace`）零改动。
//!
//! 原 `src/workspace/` 目录已退役：**B 类数据**（全局历史 `history`、
//! legacy 迁移源 `store`）随数据边界 P2 归位 launcher 区
//! （`crate::launcher::{history, store}`）—— 它们住应用数据目录 / app 根,
//! 不在 workspace 根内, 不属 workspace 域。workspace 内文件契约见
//! `crate::project_model::files`（实现已迁 `workspace-subsystem::lifecycle`）。


// 路径兼容缝 (change merge-workspace-domain 2.1): 主 crate/测试使用点
// `crate::vm::workspace::Workspace` 零改动。非测试构建无引用 → allow。
#[allow(unused_imports)]
pub use workspace_subsystem::vm::Workspace;
