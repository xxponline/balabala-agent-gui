//! `asset` 域契约（阶段 A：数据与端口 trait 迁 `app_core::contract::asset`；
//! 本模块保留 app_core::kameo 内部消息/订阅握手与既有路径 re-export）。

use std::sync::Arc;

pub use app_core::contract::asset::*;
pub use app_core::vocab::AssetKind;

/// asset 契约类标记。
pub struct AssetContract;

/// 视图变更订阅握手（tell；单订阅者推口）。
#[derive(Clone)]
pub struct WatchReq {
    pub vm: Arc<dyn AssetEvents>,
}

/// 读当前视图（ask）。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct GetState;

/// 控制回执统一别名。
pub type AskReply = OpResult;

/// 枚举完成（服务向自己发的内部 tell）。
#[derive(Debug, Clone, PartialEq)]
pub struct EnumerationDone {
    pub seq: u64,
    pub result: Result<Vec<AssetNode>, String>,
    pub fs_thread: Option<std::thread::ThreadId>,
}

/// 崩溃注入钉（仅测试或 `crash-probe` feature 编译）。
#[cfg(any(test, feature = "crash-probe"))]
#[derive(Clone)]
pub struct CrashProbe;
