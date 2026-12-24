//! `lua-language-subsystem` — Lua 索引域（change lua-language-subsystem-bus；
//! change clean-batch-actor-migration 整对迁 kameo actor，**分块自投**定型）。
//!
//! - **actor 形态**: [`contract`]（typed 消息 + 快照 DTO + 推口）+
//!   [`service::LuaIndexService`] actor（注册名 `"lua"`）— 注入/搜索只经
//!   typed 消息，自由函数公开面已退役（spec: reachable only through the bus）。
//! - **公开面只出本 crate 类型**: `SymbolHit` / `LuaDiagnostic` /
//!   `IndexStatus`，后端（`emmylua_code_analysis`）藏在 service 块私有
//!   `Backend` trait 之后 — 换后端不动调用方。
//! - **分块自投（design D2）**: 信箱即 job 队列，长任务拆有界 handler
//!   消息流，每段代际守卫；搜索 ask 块间插队 ⇒ 部分可见性粒度逐字保留。
//! - **debug 视图经窄缝 [`LuaHost`]**: view 住 crate，宿主实现由 binary 提供。
//!
//! 模块划分（clean-batch 目录模板：**一个域 = 三块**）：
//! - [`contract`] — 共享词汇；[`types`] — 后端中立公开类型
//! - [`service`] — actor + 换后端缝 + 生命周期适配壳/工厂 + 测试组
//! - [`vm`] — `LuaVM` 域 actor + `LuaDomain` handle（GUI 唯一入口）
//! - [`view`] — debug section 视图（窄缝回访宿主）
//!
//! 依赖方向：`vm → service + contract`、`view → contract + types`、
//! `service → contract + types`，service 不认识 vm。

/// 消息契约（typed 消息 + DTO + 推口）。
pub mod assembly;
pub mod contract;
pub mod service;
pub mod types;
/// debug section 视图 — 随 debug_assertions 门控。
#[cfg(debug_assertions)]
pub mod view;
pub mod vm;

pub use service::LuaIndexService;
pub use types::{
    DiagnosticSeverity, IndexPhase, IndexStatus, LuaDiagnostic, SymbolHit, SymbolKind,
};
#[cfg(debug_assertions)]
pub use view::LuaIndexView;
pub use vm::{LuaCounters, LuaDomain, LuaEffect, LuaVM, LuaVmSnapshot};
// T1 插件/内置统一注册入口：把本 crate 的 `assembly::subsystems()` 声明进宿主共享 `Skeleton`。
app_core::export_plugin!(lua_register, "lua");
