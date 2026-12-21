//! `cpp-language-subsystem` — C++ 索引域（change cpp-language-subsystem；
//! change clean-batch-actor-migration 整对迁 kameo actor，**嵌入式回执**
//! + **读线程留任**定型）。
//!
//! **与 lua 的差别**: 后端是**外部 clangd 进程**经 LSP/stdio 驱动 —
//! LSP 客户端 + 进程监督关在 service 块私有 [`service::backend`] 之后；
//! 公开面只出本 crate 类型（spec: backend-neutral types）。
//!
//! 模块划分（clean-batch 目录模板：**一个域 = 三块**）：
//! - [`contract`] — 共享词汇；[`types`] — 后端中立公开类型
//! - [`service`] — actor + LSP 客户端/进程监督 + 生命周期适配壳/工厂
//! - [`vm`] — `CppVM` 域 actor + `CppDomain` handle（GUI 唯一入口）
//! - [`view`] — clangd 配置面板（release 级）+ debug 索引视图
//!
//! 配置写路径（design D6/D10）：`SetClangdPathReq` ask → 服务校验 →
//! `app_core::config::save` 落 `.balabala.clangd.json`（服务唯一写者）。

pub mod assembly;
pub mod contract;
pub mod service;
pub mod types;
pub mod vm;
pub mod view;

/// 实例态测试脚手架 + 假 clangd 桩（design D12: in-crate 测试与
/// `test-support` feature 两用）。
#[cfg(any(test, feature = "test-support"))]
pub mod test_support;

pub use service::CppIndexService;
pub use types::{
    ClangdSource, CppDiagnostic, DiagnosticSeverity, IndexPhase, IndexStatus, SymbolHit,
    SymbolKind,
};
pub use view::ClangdConfigView;
#[cfg(debug_assertions)]
pub use view::CppIndexView;
pub use vm::{CppCounters, CppDomain, CppEffect, CppVM, CppVmSnapshot};
// T1 插件/内置统一注册入口：把本 crate 的 `assembly::subsystems()` 声明进宿主共享 `Skeleton`。
app_core::export_plugin!(cpp_register, "cpp");
