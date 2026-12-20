//! `cpp` 域契约（阶段 A：数据与端口 trait 迁 `app_core::contract::cpp`；
//! 本模块保留 app_core::kameo 内部消息/订阅握手与既有路径 re-export）。

use std::path::PathBuf;
use std::sync::Arc;

pub use app_core::contract::cpp::*;

/// 视图订阅握手（tell；单订阅者推口 + workspace 绑定）。
pub struct WatchReq {
    pub vm: Arc<dyn CppEvents>,
    pub workspace_dir: Option<PathBuf>,
}

/// 读当前索引快照（ask）。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct GetState;

/// 符号搜索调用（tell + 内部回执通道；适配器实现 `CppServicePort::search`）。
pub struct SearchCall {
    pub query: String,
    pub reply: app_core::tokio::sync::oneshot::Sender<SearchHits>,
}
