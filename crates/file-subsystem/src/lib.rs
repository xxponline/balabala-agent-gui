//! `file-subsystem` — 文件读路的纯服务（change detail-content-file-subsystem
//! design D8/D9）：**五动词** `Open / Progress / Cancel / Watch / Unwatch`
//! 与三态回执，save/codec 为预留方向、不进 API。
//!
//! 职责链：
//!
//! ```text
//! DetailContentVM ── Open (ask) ──▶ FileService actor ── ReadCmd ──▶ work thread
//! work thread ── ReadProgress / ReadDone / FileChanged (tell) ──▶ actor
//! actor ── FileEvent (PushPort tell) ──▶ DetailContentVM
//! ```
//!
//! 模块划分（asset-kameo 三块模板的两 crate 变体，design D9）：
//! - [`contract`] — 消息词汇：五动词载荷、三态回执、推送事件、推口握手
//! - [`local_file`] — work thread 与读文件/校验（**全部同步 fs 落这里**，
//!   actor 执行流不碰文件系统）
//! - [`service`] — `FileService` actor：句柄台账、在途读镜像、订阅者、
//!   完成落地与监听指令转发
//!
//! ## 数据主权（spec: The service does not retain file content）
//!
//! 读出的内容**交付即弃**：服务的长期状态只有「该文件是否在读/在听」，
//! 没有任何可取回已交付内容的口。内容的长期住处是 detail-content 域。
//!
//! ## 执行归属
//!
//! 同步 fs（读、stat、mtime 轮询）一律在 work 线程；actor 只做簿记与
//! 转发（对齐 asset "handler 只做同步簿记" 纪律）。变更监听 = work 线程
//! `recv_timeout` 轮询 mtime（零新依赖；轮询是实现手段，语义按 spec：
//! 变更必达通知、只带 path 不带内容）。

/// 消息词汇（五动词 + 三态回执 + 推送事件与推口）。
pub mod assembly;
pub mod contract;
/// work 线程：读文件、有效性校验、mtime 轮询监听。
pub mod local_file;
/// `FileService` actor（句柄台账 + 订阅者 + 完成落地）。
pub mod service;

pub use app_core::contract::file::{
    Cancel, FileChanged, FileEvent, FileEvents, FileServicePort, Open, OpenReply, Progress,
    ReadComplete, ReadHandle, Unwatch,
};
pub use contract::Watch;
pub use service::{FileService, FileServiceAdapter, SERVICE_MAILBOX_BOUND, spawn_service};
// T1 插件/内置统一注册入口：把本 crate 的 `assembly::subsystems()` 声明进宿主共享 `Skeleton`。
app_core::export_plugin!(file_register, "file");
