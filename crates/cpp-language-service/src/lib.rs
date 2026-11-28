//! `cpp-language-service` — C++ 索引域的总线服务 (change
//! cpp-language-service; 形态对齐 lua-language-service-bus 的成熟形态)。
//!
//! **与 lua 的差别**: 后端是**外部 clangd 进程**经 LSP/stdio 驱动 —
//! 真正的新工作是 LSP 客户端 + 进程监督 (design D3/D4), 全部关在 crate
//! 私有 [`backend`] 之后; 公开面只出本 crate 类型
//! (spec: Public API exposes backend-neutral types)。
//!
//! - **总线形态**: [`contract`] (三 ask 两 tell + 快照 DTO) +
//!   [`service::CppIndexService`] (注册名 `"cpp"`)。
//! - **配置写路径** (design D6/D10): `cpp.set_clangd_path` ask → 服务校验
//!   → [`service_config::save`] 落 `.balabala.clangd.json` → 回执; 面板
//!   无写路径 (service-config 单一写者纪律)。

mod backend; // design D3: 私有换后端缝 (LSP 客户端 + 进程监督)
/// 消息契约 (design D7): kind + DTO — GUI 经它收发 (lua contract 同构)。
pub mod contract;
/// clangd 配置面板 (design D8): **release 级** — 经 service-config 注册表
/// 从 View > Settings… 开签, 不随 debug_assertions 门控。
pub mod panel;
pub mod service;
pub mod types;
/// debug section 视图 — 随 debug_assertions 门控 (release 不含 debug
/// section 代码, 同 lua view 纪律)。
#[cfg(debug_assertions)]
pub mod view;

/// 实例态测试脚手架 + 假 clangd 桩 (design D12: in-crate 测试与
/// `test-support` feature 两用)。
#[cfg(any(test, feature = "test-support"))]
pub mod test_support;
#[cfg(test)]
mod testkit;

pub use panel::{ClangdConfigHost, ClangdConfigView};
pub use service::{CppIndexService, cpp_service_factory};
pub use types::{
    ClangdSource, CppDiagnostic, DiagnosticSeverity, IndexPhase, IndexStatus, SymbolHit,
    SymbolKind,
};
#[cfg(debug_assertions)]
pub use view::{CppHost, CppIndexView};
