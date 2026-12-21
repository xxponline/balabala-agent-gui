//! `detail-content` — 文件详情内容域（change detail-content-file-subsystem
//! design D9/D11）：**内容数据主权**的持有者 —— 内容长期住 VM，
//! IO/监听归 `file-subsystem`，view 只渲染。
//!
//! 模块划分（asset-kameo 三块模板的两 crate 变体）：
//! - [`vm`] — `DetailContentVM` 域 actor（entry 状态机、认领门、快照
//!   发布）与 `DetailDomain` handle（GUI 唯一入口）、`DetailVm::take_effects`
//!   开签口（实现在 `src/shell`）与 [`vm::claim_file`] 认领分派
//! - [`view`] — `PureTextView`（text）、`MdView`（md）与
//!   `MissiveChainView`（书信链）三个只读 viewer 与共用顶栏 chrome
//!   （task 3.x 落地）
//!
//! ## 职责链
//!
//! ```text
//! AssetVM ── Tell{path} ──▶ DetailContentVM ── Open (ask) ──▶ FileService
//! DetailContentVM ── Effect::OpenTab ──▶ 宿主泵 ──▶ TabsPort::open_tab
//! FileService ── FileEvent (PushPort tell) ──▶ DetailContentVM
//! DetailContentVM ── 版本化快照 (arc-swap) ──▶ view 渲染
//! ```
//!
//! ## 数据主权（spec: Content data lives in the domain model）
//!
//! 读出的内容长期住本域（文件形态 `EntryBody::File` 的 content、书信
//! 形态 `EntryBody::Missive` 的链）；file-subsystem / missive-subsystem 交付
//! 即弃；view 只读快照、零存储；关签即丢（spec: Content is dropped on
//! close）。

/// vm 块：域 actor、快照、认领门与开签口。
pub mod assembly;
pub mod vm;
/// view 块：只读 viewer（task 3.1 落地）。
pub mod view;

/// 测试共用夹具（真书信服务 + 临时工作区 + 链构造；生产零表面）。
#[cfg(test)]
mod testkit;

pub use vm::{
    claim_file, AnswerFlow, AnswerPort, DetailDomain, DetailSnapshot, EntryBody, EntryState,
    EntryView, FileViewKind, ObjectKey, VM_MAILBOX_BOUND, inert_answer_port,
};
// T1 插件/内置统一注册入口：把本 crate 的 `assembly::subsystems()` 声明进宿主共享 `Skeleton`。
app_core::export_plugin!(detail_register, "detail");
