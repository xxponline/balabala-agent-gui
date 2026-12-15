//! **view 块**（change clean-batch-actor-migration 目录模板，对齐
//! asset-service）：书信域的 GUI 面 —— 右槽面板（[`panel`]）与 debug
//! 结构化调用视图（[`debug`]，随 `debug_assertions` 门控）。
//!
//! 依赖方向钉死：view → contract（+ ops 共享词汇）；面板/视图经窄缝
//! trait（[`panel::MissiveHost`] / [`debug::MissivesDebugHost`]）回访
//! 宿主，不认识 service/vm 内部。

pub mod panel;

/// debug section 视图 — 随 debug_assertions 门控: release 构建的库不含
/// 任何 debug section 代码 (spec: no debug section code retained)。
#[cfg(debug_assertions)]
pub mod debug;

pub use panel::{AgentCandidate, ForwardPopup, MissiveHost, MissivesPanel};
#[cfg(debug_assertions)]
pub use debug::{MissivesDebugHost, MissivesDebugView};