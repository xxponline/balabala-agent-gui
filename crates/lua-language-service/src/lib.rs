//! `lua-language-service` — Lua 索引域的总线服务 (change
//! lua-language-service-bus; 形态对齐 agent/solution/asset)。
//!
//! - **总线形态**: [`contract`] (两 ask 两 tell + 快照 DTO) +
//!   [`service::LuaIndexService`] (注册名 `"lua"`) — 注入/搜索只经
//!   信封, 自由函数公开面已退役 (spec: reachable only through the bus;
//!   no direct-call surface)。
//! - **公开面只出本 crate 类型** (原 add-lua-language-service D3 不变):
//!   `SymbolHit` / `LuaDiagnostic` / `IndexStatus`, 后端
//!   (`emmylua_code_analysis`) 藏在 crate 私有 `Backend` trait 之后 —
//!   换后端不动调用方 (spec: Public API exposes backend-neutral types)。
//! - **状态随实例 + 后台单 worker 线程** (design D1/D5): 实例自持
//!   `Arc<RwLock<ServiceState>>`, worker 惰性起、unload 即停; 读方拿
//!   读锁 — UI 线程永不阻塞 (spec: Analysis runs off the UI thread)。
//! - **debug 视图经窄缝 [`LuaHost`]**: view 住 crate, 宿主实现由
//!   binary 提供 (形态对齐 `AssetHost` / `TerminalBus`)。

mod backend; // design D3: 私有换后端缝, 公开面不出后端类型
/// 消息契约（change lua-language-service-bus design D3）：kind + DTO——
/// 总线服务形态, GUI 经它收发（形态对齐 `asset_service::contract`）。
pub mod contract;
pub mod service;
pub mod types;
/// debug section 视图 — 随 debug_assertions 门控: release 构建的库不含
/// 任何 debug section 代码 (spec: no debug section code retained);
/// 主 crate 的 register_builtin 同门控, 两侧一致。
#[cfg(debug_assertions)]
pub mod view;

pub use service::{LuaIndexService, lua_service_factory};
pub use types::{DiagnosticSeverity, IndexPhase, IndexStatus, LuaDiagnostic, SymbolHit, SymbolKind};
/// 实例态测试脚手架 (design D8: TestMessaging + ctx 助手)。
#[cfg(test)]
mod testkit;
#[cfg(debug_assertions)]
pub use view::{LuaHost, LuaIndexView};
