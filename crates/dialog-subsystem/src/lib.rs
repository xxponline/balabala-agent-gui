//! `dialog` — 弹框域（change `add-dialog-module`；change `align-dialog-crate`
//! 归位纯内存域：**无 IO、不落盘、不登记 ServiceRegistry** —— 形态对齐
//! `detail-content`，只含 `vm` + `view` 两块）。
//!
//! 跨模块边界的弹框通路：发起方经脚手架发起弹框并对账回执，[`DialogVM`]
//! 排队呈现、超时兜底并裁决唯一回执，GUI 以**同窗口 overlay** 呈现，测试
//! 全程不依赖原生对话框（spec `dialog` 10 条需求的行为契约见
//! `specs/dialog/spec.md`）。
//!
//! ## 分工
//!
//! - [`contract`] — **跨边界词汇最小集**（design D10）：`DialogSpec /
//!   Answer（含 `InputDecision`）/ Feedback / DialogId / Show / Cancel / Effect`。业务键
//!   （`DlgKey`）与执行逻辑**永不进本 crate**；
//! - [`client`] — 发起方内嵌脚手架 [`DialogClient`]：`show / received /
//!   cancel` 三个调用面（design D2：P1 无泵纯封装）；
//! - [`vm`] — [`DialogVM`] actor（排队串行、开框才起超时钟、pending 查表
//!   裁决单赢家）+ [`DialogDomain`] GUI 句柄 + 共享效果队列（actor 写、
//!   GUI 前台泵拉；VM 侧零面板触碰）；
//! - [`view`] — 同窗口 overlay 三型组件（[`DialogView`]，change
//!   `align-dialog-crate` 自主 crate 的 `src/view/dialog` 迁入）。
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
pub mod assembly;
pub mod client;
/// 跨边界词汇最小集（design D10）：业务键与执行逻辑不进本 crate。
pub mod contract;
/// view 块：同窗口 overlay 三型组件（change `align-dialog-crate` 迁入）。
pub mod view;
/// 纯内存域 vm 块：`DialogVM` actor + [`DialogDomain`] 句柄 + 效果队列。
pub mod vm;

pub use client::DialogClient;
pub use contract::{
    Answer, Cancel, DialogId, DialogOption, DialogReplySink, DialogSpec, DialogVm, Effect,
    Feedback, FnReplySink, InputDecision, NOTICE_TIMEOUT, ReplyPort, Show,
};
pub use view::DialogView;
pub use vm::{DialogDomain, DialogVM, VM_MAILBOX_BOUND};

/// crate 内单测替身：回执记录探针（vm/client 两组测试共用）。
#[cfg(test)]
mod testkit;
// T1 插件/内置统一注册入口：把本 crate 的 `assembly::subsystems()` 声明进宿主共享 `Skeleton`。
app_core::export_plugin!(dialog_register, "dialog");
