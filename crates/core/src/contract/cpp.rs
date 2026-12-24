//! `cpp` 域契约（阶段 A 迁移）：后端中立数据类型 + 请求/回执/快照词汇 +
//! 端口 trait + `Effect`。

use std::any::Any;
use std::path::PathBuf;
use std::sync::Arc;

use super::PortFuture;

/// 符号种类 (spec: Symbol search answers by name — kind 分类)。
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, serde::Serialize, serde::Deserialize)]
pub enum SymbolKind {
    /// 函数 / 方法。
    Function,
    /// 变量 / 常量。
    Variable,
    /// 字段 / 属性。
    Field,
    /// 模块 / 命名空间。
    Module,
    /// 无法归类 (后端未给出可映射信息 — 如 class/struct/enum)。
    Unknown,
}

impl SymbolKind {
    /// 行文用短名 (view / 测试同源)。
    pub fn label(self) -> &'static str {
        match self {
            SymbolKind::Function => "fn",
            SymbolKind::Variable => "var",
            SymbolKind::Field => "field",
            SymbolKind::Module => "module",
            SymbolKind::Unknown => "?",
        }
    }
}

/// 一个符号命中 (spec: Symbol search answers by name)。
#[derive(Clone, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct SymbolHit {
    /// 符号名。
    pub name: String,
    /// 种类。
    pub kind: SymbolKind,
    /// 定义所在文件 (绝对路径)。
    pub file: PathBuf,
    /// 1-based 行号。
    pub line: u32,
    /// 1-based 列号。
    pub col: u32,
}

/// 诊断严重度 (spec: Published diagnostics cover the workspace)。
#[derive(
    Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, serde::Serialize, serde::Deserialize,
)]
pub enum DiagnosticSeverity {
    /// 错误。
    Error,
    /// 警告。
    Warning,
    /// 提示 / 信息。
    Info,
    /// 无关紧要。
    Hint,
}

impl DiagnosticSeverity {
    /// 行文用短名。
    pub fn label(self) -> &'static str {
        match self {
            DiagnosticSeverity::Error => "error",
            DiagnosticSeverity::Warning => "warn",
            DiagnosticSeverity::Info => "info",
            DiagnosticSeverity::Hint => "hint",
        }
    }
}

/// 一条工作区诊断 (spec: file path, position, severity, message)。
#[derive(Clone, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct CppDiagnostic {
    /// 所在文件 (绝对路径)。
    pub file: PathBuf,
    /// 1-based 行号。
    pub line: u32,
    /// 1-based 列号。
    pub col: u32,
    /// 严重度。
    pub severity: DiagnosticSeverity,
    /// 诊断消息。
    pub message: String,
}

/// 索引阶段 (spec: phase in progress / idle / failed)。
#[derive(Clone, Copy, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub enum IndexPhase {
    /// 从未注入 / 已清空。
    Empty,
    /// 进程启动 / 握手进行中。
    InProgress,
    /// 握手完成, 可查询 (clangd 后台索引仍可能在推诊断)。
    Idle,
    /// 启动失败 / 进程退出。
    Failed,
}

/// clangd 解析来源 (design D5: `clangd_source` — spec: Resolution outcome
/// is visible in published status; `Unresolved` = 尚未解析过的初态)。
#[derive(Clone, Copy, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub enum ClangdSource {
    /// 尚未解析 (未注入过 / 已清空后未再解析)。
    Unresolved,
    /// 用配置目录中的可执行文件启动。
    Configured,
    /// 配置目录未命中 (或未配置), 回落 PATH。
    Path,
    /// 两处都没有找到 — phase=Failed。
    NotFound,
}

impl ClangdSource {
    /// 行文用短名 (view 状态行同源)。
    pub fn label(self) -> &'static str {
        match self {
            ClangdSource::Unresolved => "unresolved",
            ClangdSource::Configured => "configured",
            ClangdSource::Path => "path",
            ClangdSource::NotFound => "not found",
        }
    }
}

/// 索引状态快照 (view / 配置面板同源)。
///
/// `clangd_source` + `resolution_hint` 承载 spec 的解析结果可见性:
/// 回落 PATH **永不静默** (hint 写明配置路径被跳过)。
#[derive(Clone, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct IndexStatus {
    /// 当前注入的 root 集 (全量替换后的集合)。
    pub roots: Vec<PathBuf>,
    /// workspace 源文件数 (注入后由壳侧后台清点)。
    pub file_count: usize,
    /// 最近一次启动到 Idle 的耗时 (ms); 从未完成 = None。
    pub elapsed_ms: Option<u64>,
    /// 当前阶段。
    pub phase: IndexPhase,
    /// 失败时的行文 (phase != Failed 时为 None)。
    pub error: Option<String>,
    /// 最近一次解析的来源。
    pub clangd_source: ClangdSource,
    /// 解析提示 (如 "configured path missed, fell back to PATH");
    /// 回落不静默 (spec: Fallback to PATH SHALL NOT be silent)。
    pub resolution_hint: Option<String>,
    /// 服务已知的配置目录 (来自 `.balabala.clangd.json`; 配置面板的
    /// 预填源 — design D8)。未绑定 workspace / 无配置 = None。
    pub configured_dir: Option<PathBuf>,
}

/// cpp 服务端口键。
pub const CPP_SERVICE_KEY: crate::skeleton::PortKey<dyn CppServicePort> =
    crate::skeleton::PortKey::new("cpp.service");
/// cpp VM 端口键。
pub const CPP_VM_KEY: crate::skeleton::PortKey<dyn CppVm> = crate::skeleton::PortKey::new("cpp.vm");

#[cfg(test)]
mod tests {
    use super::*;

    /// task 1.2: 构造 + 序列化 roundtrip (serde_json 稳定形状)。
    #[test]
    fn status_constructs_and_roundtrips() {
        let status = IndexStatus {
            roots: vec![PathBuf::from("/ws")],
            file_count: 3,
            elapsed_ms: Some(12),
            phase: IndexPhase::Idle,
            error: None,
            clangd_source: ClangdSource::Path,
            resolution_hint: Some("configured path missed, fell back to PATH".into()),
            configured_dir: Some(PathBuf::from("/opt/llvm/bin")),
        };
        let text = serde_json::to_string(&status).expect("序列化");
        assert!(
            text.contains("\"configured path missed"),
            "hint 入 wire: {text}"
        );
        let back: IndexStatus = serde_json::from_str(&text).expect("反序列化");
        assert_eq!(back, status, "roundtrip 一致");
    }

    /// task 1.2: 枚举序列化为稳定字符串 (view 行文与 wire 同源)。
    #[test]
    fn enums_serialize_stably() {
        assert_eq!(
            serde_json::to_string(&ClangdSource::Configured).unwrap(),
            "\"Configured\""
        );
        assert_eq!(
            serde_json::to_string(&SymbolKind::Function).unwrap(),
            "\"Function\""
        );
        assert_eq!(
            serde_json::to_string(&DiagnosticSeverity::Warning).unwrap(),
            "\"Warning\""
        );
        assert_eq!(
            serde_json::to_string(&IndexPhase::Failed).unwrap(),
            "\"Failed\""
        );
        assert_eq!(ClangdSource::Path.label(), "path");
        assert_eq!(SymbolKind::Field.label(), "field");
    }

    /// task 1.2: 命中与诊断构造 (spec 字段完备)。
    #[test]
    fn hit_and_diagnostic_construct() {
        let hit = SymbolHit {
            name: "connect".into(),
            kind: SymbolKind::Function,
            file: PathBuf::from("/ws/src/net.cpp"),
            line: 4,
            col: 9,
        };
        assert_eq!((hit.line, hit.col), (4, 9));
        let d = CppDiagnostic {
            file: PathBuf::from("/ws/a.cpp"),
            line: 1,
            col: 2,
            severity: DiagnosticSeverity::Error,
            message: "expected ';'".into(),
        };
        let text = serde_json::to_string(&d).unwrap();
        let back: CppDiagnostic = serde_json::from_str(&text).unwrap();
        assert_eq!(back, d);
    }
}

// ---------- 请求 / 回执 / 快照 ----------

/// root 集全量替换注入载荷。
#[derive(Clone, Debug, serde::Serialize, serde::Deserialize)]
pub struct SetRootsReq {
    pub roots: Vec<PathBuf>,
    pub workspace_dir: Option<PathBuf>,
}

/// 符号搜索载荷。
#[derive(Clone, Debug, serde::Serialize, serde::Deserialize)]
pub struct SearchReq {
    pub query: String,
}

/// clangd 安装目录配置载荷。
#[derive(Clone, Debug, serde::Serialize, serde::Deserialize)]
pub struct SetClangdPathReq {
    pub workspace_dir: PathBuf,
    pub clangd_dir: PathBuf,
}

/// 操作回执：`Ok(())` = 已受理；`Err` = 拒绝原因。
pub type OpResult = Result<(), String>;

/// 搜索回执——自带 query 回显。
#[derive(Clone, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct SearchHits {
    pub query: String,
    pub hits: Vec<SymbolHit>,
}

/// 索引快照（状态 + 全量诊断；`Arc` 共享诊断切片）。
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct IndexSnapshot {
    pub status: IndexStatus,
    pub diagnostics: Arc<[CppDiagnostic]>,
}

/// 索引状态与诊断推送载荷。
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct IndexChanged(pub IndexSnapshot);

// ---------- 效果 ----------

/// 提示条效果（VM → 宿主）：失败点名。
#[derive(Clone, Debug, PartialEq, serde::Serialize, serde::Deserialize)]
pub enum Effect {
    Notice(String),
}

// ---------- 端口 trait ----------

/// 服务 → VM 的推送口（命名 trait，取代 `PushPort`/`VmHandle`）。
pub trait CppEvents: Send + Sync + 'static {
    fn on_index_changed(&self, event: IndexChanged);
}

/// Cpp 服务端口（请求-响应，`PortFuture`）。
pub trait CppServicePort: Send + Sync + Any + 'static {
    fn set_roots(
        &self,
        roots: Vec<PathBuf>,
        workspace_dir: Option<PathBuf>,
    ) -> PortFuture<OpResult>;
    fn search(&self, query: String) -> PortFuture<SearchHits>;
    fn set_clangd_path(&self, workspace_dir: PathBuf, clangd_dir: PathBuf) -> PortFuture<OpResult>;
}

/// Cpp VM 端口（tell 命令 + 快照读口 + 效果取件）。
pub trait CppVm: Send + Sync + Any + 'static {
    fn version(&self) -> u64;
    fn view(&self) -> Option<IndexSnapshot>;
    fn hits(&self) -> Option<(String, Vec<SymbolHit>)>;
    fn take_effects(&self) -> Vec<Effect>;
    fn set_roots(&self, roots: Vec<PathBuf>, workspace_dir: Option<PathBuf>) -> bool;
    fn search(&self, query: String) -> bool;
    fn set_clangd_path(&self, workspace_dir: PathBuf, clangd_dir: PathBuf) -> bool;
    fn watch(&self, workspace_dir: Option<PathBuf>) -> bool;
}
