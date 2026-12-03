//! 领域模型层: Project/Module 结构 (资产枚举链的 Project 域)。
//!
//! - **纯数据层** — 不依赖 gpui, 可无头单测。
//! - Solution/Project 的加载解析与配置语义已迁 solution 服务
//!   (change solution-service; 见 `crates/solution-service`)。
//! - **枚举与过滤已迁资产服务** (change asset-service task 2.2/2.4; 见
//!   `crates/asset-service`) —— 依赖方向 `src/` → `crates/asset-service`,
//!   本层只留 `Project`/`Module` 数据与 `Project → 注册 DTO` 的转换。
//! - `files.rs` (工作区 marker / solutions 文件契约) 与枚举无关, 留在本层。
//!
//! 行为契约: openspec/specs/project-model/spec.md。

// task 2.10 (D26) 一刀两断:
// - `Project`/`Module` 数据模型 → 模型区 (`view_model_layer::project`),
//   此处只留 re-export 缝 (迁移期主 crate 使用点零改路径)。
// - `files` = **宿主能力** (D25 第四区): 工作区标识落盘/预检, 纯函数、
//   无 gpui、无头可测 (launcher::model 同款住户; `hosts/` 定名挂
//   glossary【待定】, 定名前物理位置不动)。
pub mod files;

pub use files::{MarkerStatus, create_workspace_files, marker_status};
pub use view_model_layer::Project;
