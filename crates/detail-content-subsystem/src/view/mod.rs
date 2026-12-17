//! view 块：只读 viewer（change detail-content-file-subsystem task 3.x，
//! 决议 #5 命名）—— view 只渲染：内容读 `DetailDomain` 快照、chrome 按
//! entry 状态换页、IO 零触碰（spec: Views SHALL NOT read storage）。
//!
//! - [`common`] — 三态 chrome（Loading 进度 / Dirty 仅[重载] / Failed
//!   错误页）与版本唤醒
//! - [`text`] — [`text::PureTextView`]（`.rs`/`.lua` 只读文本 viewer，
//!   自 center 面板迁入改名 — 决议 #5）
//! - [`md`] — [`md::MdView`]（markdown 双模式 viewer，自 center 面板迁入
//!   改名 — 决议 #5）与 `ToggleMdView` action
//! - [`missive`] — [`missive::MissiveChainView`]（书信链只读 viewer，
//!   add-missive-chain-detail task 3.1 —— 全量渲染链 + loading/错误态）

/// 共用 chrome 与唤醒。
pub mod common;
/// markdown viewer（`MdView` + `ToggleMdView`）。
pub mod md;
/// 书信链 viewer（`MissiveChainView`）。
pub mod missive;
/// 只读文本 viewer（`PureTextView`）。
pub mod text;

#[cfg(test)]
mod tests;
