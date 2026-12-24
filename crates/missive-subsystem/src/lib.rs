//! `missive-subsystem` — 书信域的总线服务 + 面板（change add-missive-subsystem；
//! change clean-batch-actor-migration 整对迁 kameo actor）。
//!
//! **形态对齐 asset-subsystem**：同一 crate 内既装总线服务
//! （[`service`] 的书信域 actor）也装 GUI 面板（[`view`] 的
//! `MissivesPanel` / debug 视图），因此依赖 `gpui-kit`（既定先例）。
//!
//! 职责链（actor 通路）：
//!
//! ```text
//! GUI ── VmBindWorkspace / VmDebugOp (命令) ──▶ MissiveVM actor
//! MissiveVM ── OpCall (oneshot 回执) / SetWorkspaceReq ──▶ MissiveService actor
//! MissiveService ── spawn_blocking ──▶ SQLite   ← 单 worker, 不得内联
//! MissiveService ── MissivesChanged (typed tell) ──▶ MissiveVM 快照
//! MissivesPanel / debug 视图 ◀── 读版本化快照 ── MissiveDomain handle
//! ```
//!
//! 模块划分（clean-batch 目录模板：**一个域 = 三块**，对齐 asset-subsystem）：
//! - [`contract`] — 共享词汇（不属于任何一块）：`MissiveContract`、请求
//!   DTO、状态机、`MissiveSnapshot` / `MissivesChanged`、typed 消息
//!   （`OpCall` / `GetState` / `WatchReq`）与 `VmHandle` 推口
//! - [`ops`] — 结构化操作规格（schema + 模板 + 校验分发；共享词汇）
//! - [`content`] — content 载荷校验（type 与 content 同构；schema 与校验
//!   同源，detail-content 渲染端复用）
//! - [`store`] — `MissiveStore` 抽象 + SQLite 实现（服务侧专属）
//! - [`service`] — `MissiveService` actor（不变量、阻塞池执行、发布视图）
//!   + 生命周期适配壳/工厂 + 测试组
//! - [`vm`] — `MissiveVM` 域 actor（单写者、快照发布、绑定自愈）与
//!   `MissiveDomain` handle（GUI 唯一入口）
//! - [`view`] — 右槽书信面板 + debug 结构化调用视图（窄缝回访宿主）
//!
//! 依赖方向：`vm → service + contract`、`view → contract (+ ops)`、
//! `service → contract (+ store/ops)`，service 不认识 vm。

pub mod assembly;
pub mod content;
pub mod contract;
/// 转发交付流水线（change `iterate-handoff-forward-dialog` D4：自 bin
/// `handoff.rs` 迁入 missive-subsystem）。
pub mod forward;
pub mod ops;
pub mod service;
pub mod store;
pub mod view;
pub mod vm;

// 旧读口路径保持（types 门面纪律）：`missive::panel::*` 经 view 块转口。
#[cfg(debug_assertions)]
pub use view::MissivesDebugView;
pub use view::MissivesPanel;
pub use view::panel;

pub use service::MissiveService;
pub use vm::{MissiveCounters, MissiveDomain, MissiveVM, MissiveVmSnapshot};
// T1 插件/内置统一注册入口：把本 crate 的 `assembly::subsystems()` 声明进宿主共享 `Skeleton`。
app_core::export_plugin!(missive_register, "missive");
