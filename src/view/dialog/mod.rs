//! dialog-view 薄壳 —— **面板本体已迁 `dialog_subsystem::view`**（change
//! `align-dialog-crate` D3：纯内存域 crate 归位 vm + view，面板只持
//! `DialogDomain`、不触 `TerminalApp`，无需宿主缝）。
//!
//! 本文件留两样 bin 面：
//! 1. re-export [`DialogView`]（保 bin 内既有 `crate::view::dialog::DialogView`
//!    引用零改）；
//! 2. `#[path]` 原位挂载的 `overlay_tests.rs`（驱动 `TerminalApp` 的集成
//!    测试 —— 泵/装配留 bin，solution_config 先例、design D5）。
//!
//! 效果泵（`dialog_wake`）、`TerminalApp.dialog_view` 字段与 render 挂载
//! 留 `src/app.rs`（与 asset/missive wake 同形）。

pub use dialog_subsystem::view::DialogView;

#[cfg(test)]
#[path = "overlay_tests.rs"]
mod tests;
