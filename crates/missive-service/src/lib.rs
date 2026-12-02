//! `missive-service` — 书信域的总线服务（change add-missive-service）。
//!
//! **形态对齐 asset/solution**：同一 crate 内既装总线服务
//! （[`service::MissiveService`]）也装右槽面板（[`panel::MissivesPanel`]），
//! 因此依赖 `gpui-kit`（既有先例：`asset-service`、`agent-service`）。
//!
//! 职责链（同构 asset-service）：
//!
//! ```text
//! GUI ── missive.set_workspace (tell) ──▶ MissiveService ── SQLite (阻塞池)
//! GUI ── missive.create/... (ask)     ──▶ MissiveService ── 校验 + 落库 (阻塞池)
//! MissiveService ── missive.changed (tell) ──▶ GUI 镜像
//! MissivesPanel ◀── 读镜像 ── service_layer.rs
//! ```
//!
//! 模块划分：
//! - [`contract`] — 线合同：`MissiveContract`、请求 DTO、状态机词汇、
//!   `MissiveSnapshot` / `MissivesChanged`、kind 常量
//! - [`store`] — `MissiveStore` 抽象 + SQLite 实现（`<workspace>/.balabala.missive.db`）
//! - [`service`] — `impl Service for MissiveService`：不变量、阻塞池执行、
//!   发布视图与 watch 推送
//! - [`ops`] — 结构化操作规格（schema + 模板 + 校验分发）
//! - [`panel`] — 右槽书信面板（读 service_layer 镜像）
//! - [`view`] — debug 结构化调用视图（随 `debug_assertions` 门控）
//!
//! 依赖方向：`src/`（二进制）→ 本 crate；本 crate 不认识 GUI 实体 ——
//! 面板/视图经窄缝 trait（[`MissiveHost`] / [`view::MissivesDebugHost`]）
//! 回访宿主。

pub mod contract;
pub mod ops;
pub mod panel;
pub mod service;
pub mod store;
/// debug section 视图 — 随 debug_assertions 门控: release 构建的库不含
/// 任何 debug section 代码 (spec: no debug section code retained)。
#[cfg(debug_assertions)]
pub mod view;

pub use panel::{MissiveHost, MissivesPanel};
pub use service::{MissiveService, missive_service_factory};
#[cfg(debug_assertions)]
pub use view::{MissivesDebugHost, MissivesDebugView};

#[cfg(test)]
#[path = "service_tests.rs"]
mod service_tests;
/// 实例态测试脚手架（`TestMessaging` + ctx 助手）。
#[cfg(test)]
mod testkit;
