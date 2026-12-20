//! `dialog` 域契约（阶段 A：词汇/端口 trait 已迁 `app_core::contract::dialog`；
//! 本模块保留 app_core::kameo 内部消息载荷与既有路径 re-export）。

pub use app_core::contract::dialog::*;

use std::sync::Arc;
use std::time::Duration;

/// 回执口（命名 trait 端口的兼容别名：`Arc<dyn DialogReplySink>`）。
pub type ReplyPort = Arc<dyn DialogReplySink>;

/// 发起弹框（client → DialogVM，app_core::kameo 内部消息；tell）。
pub struct Show {
    /// 分配好的弹框标识（client 分配，VM 只认）。
    pub id: DialogId,
    /// 规格（含默认值）。
    pub spec: DialogSpec,
    /// 呈现时起钟的超时时长（排队不计时）。
    pub timeout: Duration,
    /// 回执口（裁决时调用；`NoticeError` 忽略）。
    pub reply: ReplyPort,
}

/// 撤销/关闭（client 撤旧、GUI 通知框 dismiss；tell，无回执）。
pub struct Cancel(pub DialogId);
