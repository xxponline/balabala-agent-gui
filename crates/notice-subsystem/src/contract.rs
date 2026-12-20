//! `notice` 域契约（阶段 A：词汇/端口 trait 已迁 `app_core::contract::notice`；
//! 本模块保留 app_core::kameo 内部消息载荷与既有路径 re-export）。

pub use app_core::contract::notice::*;

use std::sync::Arc;

/// 反馈口（命名 trait 端口的兼容别名：`Arc<dyn NoticeReplySink>`）。
pub type NoticePort = Arc<dyn NoticeReplySink>;

/// 发起一条提示条（client → NoticeVM，app_core::kameo 内部消息；tell）。
pub struct Show {
    /// 分配好的提示条标识。
    pub id: NoticeId,
    /// 规格（级别 + 单段文案 + 逐条时限）。
    pub spec: NoticeSpec,
    /// 反馈口（消亡时调用一次；发起方可忽略）。
    pub reply: NoticePort,
}
