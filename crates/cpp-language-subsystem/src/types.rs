//! 公开数据类型（阶段 A 迁 `app_core::contract::cpp`；本模块保留既有路径 re-export）。

pub use app_core::contract::cpp::{
    ClangdSource, CppDiagnostic, DiagnosticSeverity, IndexPhase, IndexStatus, SymbolHit,
    SymbolKind,
};
