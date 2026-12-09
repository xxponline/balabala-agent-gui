//! `detail-content` — 文件详情内容域（change detail-content-file-service
//! design D9/D11）：**内容数据主权**的持有者 —— 内容长期住 VM，
//! IO/监听归 `file-service`，view 只渲染。
//!
//! 模块划分（asset-kameo 三块模板的两 crate 变体）：
//! - [`vm`] — `DetailContentVM` 域 actor（entry 状态机、认领门、快照
//!   发布）与 `DetailDomain` handle（GUI 唯一入口）、[`vm::TabOpener`]
//!   开签口（实现在 `src/shell`）与 [`vm::claim_file`] 认领分派
//! - [`view`] — `PureTextView`（text）与 `MdView`（md）两个只读 viewer
//!   与共用顶栏 chrome（task 3.x 落地）
//!
//! ## 职责链
//!
//! ```text
//! AssetVM ── Tell{path} ──▶ DetailContentVM ── Open (ask) ──▶ FileService
//! DetailContentVM ── TabOpener (接口) ──▶ shell ──▶ TabsVM::open_tab
//! FileService ── FileEvent (PushPort tell) ──▶ DetailContentVM
//! DetailContentVM ── 版本化快照 (arc-swap) ──▶ view 渲染
//! ```
//!
//! ## 数据主权（spec: Content data lives in the domain model）
//!
//! 读出的内容长期住本域（`EntryView::content`）；file-service 交付即弃；
//! view 只读快照、零存储；关签即丢（spec: Content is dropped on close）。

/// vm 块：域 actor、快照、认领门与开签口。
pub mod vm;
/// view 块：只读 viewer（task 3.1 落地）。
pub mod view;

pub use vm::{
    claim_file, DetailDomain, DetailSnapshot, EntryState, EntryView, FileViewKind, QueueOpener,
    TabOpener, VM_MAILBOX_BOUND,
};
