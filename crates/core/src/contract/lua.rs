//! `lua` 域契约（阶段 A 迁移）：后端中立数据类型 + 请求/回执/快照词汇 +
//! 端口 trait + `Effect`。

use std::any::Any;
use std::sync::Arc;

use super::PortFuture;

use std::path::PathBuf;
use serde::{Deserialize, Serialize};

/// 符号种类 (spec: Symbol search answers by name — kind 分类)。
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum SymbolKind {
    /// 函数 (`function` / 方法定义)。
    Function,
    /// 变量 (local / global 赋值)。
    Variable,
    /// table 字段 / 成员。
    Field,
    /// 模块 (文件即模块的模块级实体)。
    Module,
    /// 无法归类 (后端未给出可映射信息)。
    Unknown,
}

impl SymbolKind {
    /// 行文用短名 (view / MCP 序列化同源)。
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
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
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

/// 诊断严重度 (spec: Workspace diagnostics — severity 由本 enum 承载)。
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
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

/// 一条工作区诊断 (spec: Workspace diagnostics cover all indexed files)。
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct LuaDiagnostic {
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

/// 索引阶段 (spec: Lua index section injects roots and shows index state)。
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum IndexPhase {
    /// 从未注入 / 已清空。
    Empty,
    /// 索引进行中。
    InProgress,
    /// 索引完成, 可查询。
    Idle,
    /// 索引失败。
    Failed,
}

/// 索引状态快照 (view / 调试展示同源)。
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct IndexStatus {
    /// 当前注入的 root 集 (全量替换后的集合)。
    pub roots: Vec<PathBuf>,
    /// 已索引文件数。
    pub file_count: usize,
    /// 最近一次索引耗时 (ms); 从未完成 = None。
    pub elapsed_ms: Option<u64>,
    /// 当前阶段。
    pub phase: IndexPhase,
    /// 失败时的行文 (phase != Failed 时为 None)。
    pub error: Option<String>,
}


// ---------- 请求 / 回执 / 快照 ----------

/// root 集全量替换注入（tell/ask 载荷）。
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct SetRootsReq {
    pub roots: Vec<PathBuf>,
}

/// 符号搜索（载荷）。
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct SearchReq {
    pub query: String,
}

/// 注入回执：`Ok(())` = 已受理；`Err` = 拒绝原因（VM 点名进 notice）。
pub type OpResult = Result<(), String>;

/// 搜索回执——自带 query 回显。
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct SearchHits {
    pub query: String,
    pub hits: Vec<SymbolHit>,
}

/// 索引快照（状态 + 全量诊断；`Arc` 共享诊断切片）。
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct IndexSnapshot {
    pub status: IndexStatus,
    pub diagnostics: Arc<[LuaDiagnostic]>,
}

/// 索引状态与诊断推送载荷。
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct IndexChanged(pub IndexSnapshot);

// ---------- 效果 ----------

/// 提示条效果（VM → 宿主）：注入失败点名回显（搜索失败静默不留痕）。
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub enum Effect {
    Notice(String),
}

// ---------- 端口 trait ----------

/// 服务 → VM 的推送口（命名 trait，取代 `PushPort`/`VmHandle`）。
pub trait LuaEvents: Send + Sync + 'static {
    fn on_index_changed(&self, event: IndexChanged);
}

/// Lua 服务端口（请求-响应，`PortFuture`）。
pub trait LuaServicePort: Send + Sync + Any + 'static {
    fn set_roots(&self, roots: Vec<PathBuf>) -> PortFuture<OpResult>;
    fn search(&self, query: String) -> PortFuture<SearchHits>;
}

/// Lua VM 端口（tell 命令 + 快照读口 + 效果取件）。
pub trait LuaVm: Send + Sync + Any + 'static {
    fn version(&self) -> u64;
    fn view(&self) -> Option<IndexSnapshot>;
    fn hits(&self) -> Option<(String, Vec<SymbolHit>)>;
    fn take_effects(&self) -> Vec<Effect>;
    fn set_roots(&self, roots: Vec<PathBuf>) -> bool;
    fn search(&self, query: String) -> bool;
}

/// lua 服务端口键。
pub const LUA_SERVICE_KEY: crate::skeleton::PortKey<dyn LuaServicePort> =
    crate::skeleton::PortKey::new("lua.service");
/// lua VM 端口键。
pub const LUA_VM_KEY: crate::skeleton::PortKey<dyn LuaVm> =
    crate::skeleton::PortKey::new("lua.vm");
