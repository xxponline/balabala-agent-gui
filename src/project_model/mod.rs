//! 领域模型层: Project/Module 结构 (资产枚举链的 Project 域)。
//!
//! - **纯数据层** — 不依赖 gpui, 可无头单测。
//! - Solution/Project 的加载解析与配置语义已迁 solution 服务
//!   (change solution-service; 见 `crates/workspace-service`)。
//! - **枚举与过滤已迁资产服务** (change asset-service task 2.2/2.4; 见
//!   `crates/asset-service`) —— 依赖方向 `src/` → `crates/asset-service`,
//!   本层只留 `Project`/`Module` 数据与 `Project → 注册 DTO` 的转换。
//! - `files.rs` (工作区 marker / solutions 文件契约) 与枚举无关, 留在本层。
//!
//! 行为契约: openspec/specs/project-model/spec.md。

// task 2.10 (D26) 一刀两断:
// - `Project`/`Module` 数据模型 → `model.rs` (change retire-router-vml
//   3.4 归位, 原模型区迁出的反向) —— 此处 re-export 缝保持使用点零改。
// - `files` = **re-export 缝** (change merge-workspace-domain 1.2, 方案 C):
//   workspace 文件契约 (marker/solutions 两文件、marker 校验、创建落盘)
//   的**实现**已随数据边界 P2 迁 `workspace-service::lifecycle` ——
//   workspace 域的数据语义住 workspace 域, 且服务 crate 不能反向依赖
//   主 crate。此处只留路径收口 (D2: 经 view-model-layer 门面取),
//   调用点与 spec `project-model` 一字不动; 单测随实现迁 lifecycle。
pub mod files;
// Project/Module 数据模型 (retire-router-vml 3.4 归位, 原 vml project.rs)
mod model;

// `create_workspace_files` 的调用点全在 `#[cfg(test)]` (app/launcher/asset
// 测试夹具) —— 非测试构建下 "未使用" 属预期, 不是死码, 故放行。
#[allow(unused_imports)]
pub use files::{MarkerStatus, create_workspace_files, marker_status};
pub use model::Project;
