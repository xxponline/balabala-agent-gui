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

/// 门控胶水 (change `no-native-dialogs-in-tests`, spec `test-hermeticity`)：
/// 本 crate 的 rfd 只住这里（panel 与 debug 两处 browse 共用）——生产 =
/// 原生 picker；测试构建回 `None` (= 用户取消, 不弹原生框)。
#[cfg(not(test))]
pub(crate) async fn native_pick_folder() -> Option<std::path::PathBuf> {
    let handle = rfd::AsyncFileDialog::new().pick_folder().await?;
    Some(handle.path().to_path_buf())
}

#[cfg(test)]
pub(crate) async fn native_pick_folder() -> Option<std::path::PathBuf> {
    None
}