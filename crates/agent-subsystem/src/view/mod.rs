//! `agent-subsystem` 的 GUI 视图块（change `add-agent-templates` D6）：
//! 配置面板视图经窄缝 trait 回访宿主，不直接写文件。

pub mod panel;
pub use panel::{AgentTemplatesHost, AgentTemplatesView};

#[cfg(test)]
mod panel_tests;
