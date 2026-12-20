//! Agent template model（阶段 A 迁 `core::contract::agent`；本模块保留
//! 既有路径 re-export，既有 `crate::template::*` 引用零改写）。

pub use app_core::contract::agent::{
    AgentTemplate, LaunchRecipe, TemplateId, TemplateKind, ToolSwitches, default_template,
};
