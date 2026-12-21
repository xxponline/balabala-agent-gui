//! solution-config-tab —— **面板半边已迁
//! `workspace-subsystem::view::solution_config`**（阶段 C：终端方法已移入 app.rs；本文件仅保留 bin 面 re-export 与集成测试挂载）。

pub use workspace_subsystem::view::solution_config::SOLUTION_CONFIG_TAB_KEY;
/// edit/create 模式枚举 — 仅测试断言面消费 (panel_tests)。
#[cfg(test)]
pub use workspace_subsystem::view::solution_config::FormMode;
/// 面板本体 — 仅集成测试挂载 (panel_tests) 消费。
#[cfg(test)]
pub use workspace_subsystem::view::solution_config::SolutionConfigPanel;

#[cfg(test)]
#[path = "panel_tests.rs"]
mod tests;
