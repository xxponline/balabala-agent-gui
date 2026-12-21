//! `notice` — 瞬态提示条通知域（change `add-notice-module`）。
//!
//! **纯内存域**：**无 IO、不落盘、不登记服务注册表**（dialog /
//! detail-content 同口径，design D1）—— 只含 `contract + vm + client +
//! view` 四块。
//!
//! 与 `dialog` 分界：dialog 是**要用户回应**的居中弹框（串行、单槽、有回执
//! 对账）；本模块是**看一眼即走**的右下角提示条 —— 并列呈现、双通道容量、
//! 发起即忘、反馈是一次性事件（spec `notice` 7 条需求 14 场景的行为契约见
//! `specs/notice/spec.md`）。
//!
//! ## 分工
//!
//! - [`contract`] — **跨边界词汇最小集**（design D1）：`NoticeSpec /
//!   NoticeLevel / NoticeFeedback`（+ 同族的 `NoticeId / Show / Effect /
//!   NoticePort`）。**业务键与执行逻辑永不进本 crate**；
//! - [`vm`] — [`NoticeVM`] actor（双通道队列、上屏才起超时钟、超时/点击
//!   同一出队口）+ [`NoticeDomain`] GUI 句柄 + 共享效果队列；
//! - [`client`] — 发起方内嵌脚手架 [`NoticeClient`]（design D2 O1：类型
//!   擦除端口 + 发起即忘，**无** pending 簿记 / 对账 / 撤旧）；
//! - [`view`] — 右下角提示条堆叠 overlay（[`NoticeView`]，三级别、单段
//!   文案无标题，与 dialog overlay 分层同屏）。
//!
//! ## 职责链
//!
//! ```text
//! 发起方 ── Show (tell) ──▶ NoticeVM ── Effect::Show/Close ──▶ 共享效果队列
//! GUI overlay ── Click (tell) ──▶ NoticeVM                          │
//! NoticeVM ── 反馈口 (发起方铸的 wrap+tell) ──▶ 发起方 mailbox      │
//! GUI notice_wake 泵 ◀── take_effects ──────────────────────────────┘
//! ```
//!
//! **v1 零生产点**：只立模块 + 装配 + 脚手架，失败反馈/提注意等接线另行
//! 立项；本版**无声音提醒**（仓库零音频设施，将来在"上屏"事件挂副作用）。

/// 发起方脚手架（design D2）：`notify` 一个调用面，发起即忘。
pub mod assembly;
pub mod client;
/// 跨边界词汇最小集（design D1）：业务键与执行逻辑不进本 crate。
pub mod contract;
/// 纯内存域 vm 块：`NoticeVM` actor + [`NoticeDomain`] 句柄 + 效果队列。
pub mod vm;
/// view 块：右下角提示条堆叠 overlay。
pub mod view;

pub use client::NoticeClient;
pub use contract::{
    Effect, ERROR_TIMEOUT, FnNoticeSink, INFO_TIMEOUT, NoticeFeedback, NoticeFeedbackKind,
    NoticeId, NoticeLevel, NoticePort, NoticeReplySink, NoticeSpec, NoticeVm, Show,
};
pub use view::NoticeView;
pub use vm::{NoticeDomain, NoticeVM, VM_MAILBOX_BOUND};

/// crate 内单测替身：反馈记录探针（vm/client/view 三组测试共用）。
#[cfg(test)]
mod testkit;
// T1 插件/内置统一注册入口：把本 crate 的 `assembly::subsystems()` 声明进宿主共享 `Skeleton`。
app_core::export_plugin!(notice_register, "notice");
