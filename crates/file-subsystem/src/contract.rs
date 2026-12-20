//! `file` 域契约（阶段 A：词汇与端口 trait 迁 `app_core::contract::file`；
//! 本模块保留 app_core::kameo 内部消息与 work 线程回投消息，并 re-export 既有路径）。

pub use app_core::contract::file::*;

use std::sync::Arc;

/// 订阅握手（client → FileService，app_core::kameo 内部消息；tell）。
pub struct Watch {
    pub subscriber: Arc<dyn FileEvents>,
}

// ---------- 内部回投（work 线程 → actor） ----------

/// 进度回投（work 线程 → actor）。
#[derive(Clone, Debug, PartialEq)]
pub struct ReadProgress {
    pub handle: ReadHandle,
    pub pct: u8,
}

/// 慢读完成回投（work 线程 → actor）。
#[derive(Clone, Debug, PartialEq)]
pub struct ReadDone {
    pub handle: ReadHandle,
    pub path: std::path::PathBuf,
    pub result: Result<Arc<str>, String>,
}
