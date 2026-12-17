//! notice overlay 薄壳 —— **面板本体在 `notice_subsystem::view`**（change
//! `add-notice-module` design D5：纯内存域 crate 的 view 块，面板只持
//! `NoticeDomain`、不触 `TerminalApp`）。
//!
//! 本文件留两样 bin 面：
//! 1. re-export [`NoticeView`]（保 bin 内既有 `crate::view::notice::NoticeView`
//!    引用零改）；
//! 2. `#[path]` 原位挂载的 `notice_tests.rs`（驱动 `TerminalApp` 的集成
//!    测试 —— 泵/装配留 bin，dialog `overlay_tests` 先例、design D5）。
//!
//! 效果泵（`notice_wake`）、`TerminalApp.notice_view` 字段与 render 挂载
//! 留 `src/app.rs`（与 dialog/asset wake 同形）。

pub use notice_subsystem::view::NoticeView;

#[cfg(test)]
#[path = "notice_tests.rs"]
mod tests;
