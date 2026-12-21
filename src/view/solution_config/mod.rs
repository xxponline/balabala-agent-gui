//! solution-config-tab —— **面板半边已迁
//! `workspace-subsystem::view::solution_config`**（阶段 C：终端方法已移入 app.rs；本文件仅保留 bin 面 re-export 与集成测试挂载）。

pub use workspace_subsystem::view::solution_config::{
    SOLUTION_CONFIG_TAB_KEY, SolutionConfigPanel,
};
/// edit/create 模式枚举 — 仅测试断言面消费 (panel_tests)。
#[cfg(test)]
pub use workspace_subsystem::view::solution_config::FormMode;

#[cfg(test)]
#[path = "panel_tests.rs"]
mod tests;
