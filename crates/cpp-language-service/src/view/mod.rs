//! **view 块**（change clean-batch-actor-migration 目录模板）：cpp 域的
//! GUI 面 —— clangd 配置面板（[`panel`]，release 级）与 debug 索引视图
//! （[`debug`]，随 `debug_assertions` 门控）。依赖方向 view → contract +
//! types；经窄缝 trait 回访宿主，不认识 service/vm 内部。

pub mod panel;
#[cfg(debug_assertions)]
pub mod debug;

pub use panel::{ClangdConfigHost, ClangdConfigView};
#[cfg(debug_assertions)]
pub use debug::{CppHost, CppIndexView};