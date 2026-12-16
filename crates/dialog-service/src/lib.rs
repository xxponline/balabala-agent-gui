//! `dialog-service` — 弹框服务（change `add-dialog-module`，第 7 域）。
//!
//! 跨模块边界的弹框通路：发起方经脚手架发起弹框并对账回执，[`DialogVM`]
//! 排队呈现、超时兜底并裁决唯一回执，GUI 以**同窗口 overlay** 呈现，测试
//! 全程不依赖原生对话框（spec `dialog` 10 条需求的行为契约见 change
//! `specs/dialog/spec.md`）。
//!
//! ## 四件分工（proposal Impact）
//!
//! - [`contract`] — **跨边界词汇最小集**（design D10）：`DialogSpec /
//!   Answer / Feedback / DialogId / Show / Cancel / Effect`。业务键
//!   （`DlgKey`）与执行逻辑**永不进本 crate**；
//! - [`shared`] — 效果队列（asset `take_effects` 同款：actor 写、GUI
//!   前台泵拉；服务侧零面板触碰）；
//! - [`service`] — [`DialogVM`] actor：排队串行（队首才开框）、开框才起
//!   超时钟、pending 查表裁决单赢家、[`spawn_service`] 直起面 +
//!   [`DialogDomain`] GUI 句柄；
//! - [`client`] — 发起方内嵌脚手架 [`DialogClient`]：`show / received /
//!   cancel` 三个调用面（design D2：P1 无泵纯封装）。
//!
//! ## 职责链
//!
//! ```text
//! 发起方 ── Show (tell) ──▶ DialogVM ── Effect::Open/Close ──▶ 共享效果队列
//! GUI overlay ── Feedback/Cancel (tell) ──▶ DialogVM                    │
//! DialogVM ── 回执口 (发起方铸的 wrap+tell) ──▶ 发起方 mailbox          │
//! GUI dialog_wake 泵 ◀── take_effects ──────────────────────────────────┘
//! ```
//!
//! 原生 `host::dialogs` 不在本 crate：它继续负责 fatal/exit 低频框
//! （change 不迁移既有路径）。

/// 发起方脚手架（design D2）：`show / received / cancel` 三面。
pub mod client;
/// 跨边界词汇最小集（design D10）：业务键与执行逻辑不进本 crate。
pub mod contract;
/// `DialogVM` actor + 直起面 [`spawn_service`] + GUI 句柄 [`DialogDomain`]。
pub mod service;
/// 共享效果队列（asset `take_effects` 同款）。
pub mod shared;

pub use client::DialogClient;
pub use contract::{
    Answer, Cancel, DialogId, DialogSpec, Effect, Feedback, ReplyPort, Show,
};
pub use service::{DialogDomain, DialogVM, SERVICE_MAILBOX_BOUND, spawn_service};

/// crate 内单测替身：回执记录探针（service/client 两组测试共用）。
#[cfg(test)]
mod testkit;
