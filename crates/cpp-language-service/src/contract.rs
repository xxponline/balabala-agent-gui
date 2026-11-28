//! 消息契约（change cpp-language-service design D7）：kind 常量与
//! DTO——GUI 与 `CppIndexService` 之间唯一的共享词汇。形态对齐
//! `lua_language_service::contract`：契约住服务 crate，宿主 import 本模块。
//!
//! **三 ask 两 tell**：注入/搜索/clangd 路径配置是 ask（用户操作失败
//! 必须可见），订阅握手/状态推送是 tell（快照 `Arc` 带内，逐推零克隆）。
//! `set_roots` 与 `set_clangd_path` 共用 `cpp.op_reply` 回执 kind —
//! GUI 按 corr 配对、按 pending 台账的 op 点名（design D7）。

use std::path::PathBuf;
use std::sync::Arc;

use crate::types::{CppDiagnostic, IndexStatus, SymbolHit};

/// cpp 契约类标记（对齐 `LuaContract`/`AgentContract`）："cpp 这一类
/// 服务"的身份判据，宿主以 `ContractId::of::<CppContract>()` 铸造。
pub struct CppContract;

// ---------- 请求载荷 ----------

/// root 集全量替换注入（ask；spec: Root injection replaces the workspace
/// set——空表 = 清空 workspace、停进程、发布空状态）。
///
/// `workspace_dir`（design D10）：当前 workspace 根——服务据此定位
/// `.balabala.clangd.json`（解析时读配置）；`None` = 不改已知绑定。
pub struct SetRootsReq {
    /// 注入的 root 集（全量替换；空 = 清空）。
    pub roots: Vec<PathBuf>,
    /// 当前 workspace 根（Some = 绑定并重载配置）。
    pub workspace_dir: Option<PathBuf>,
}

/// 符号搜索（ask；实时搜索 = 每次输入变化一发，spec: as the user
/// types）。
pub struct SearchReq {
    /// 查询串——**回执原样回显**，宿主按它丢弃陈旧回执（design D7）。
    pub query: String,
}

/// clangd 安装目录配置（ask；spec: clangd path configuration persists
/// through the service——服务校验 → 服务写 `.balabala.clangd.json` →
/// 回执；拒绝零写入）。
pub struct SetClangdPathReq {
    /// workspace 根（配置文件落点；空 = 拒绝 "no workspace"）。
    pub workspace_dir: PathBuf,
    /// 待持久化的 clangd 安装目录（须含可执行 clangd）。
    pub clangd_dir: PathBuf,
}

/// 视图订阅握手（tell；单订阅者，对齐 asset/solution/agent 的 watch
/// 形态——loading 期发会被 fail-fast 拒，故由 GUI 见 `Available` 后
/// 补发）。`workspace_dir`（design D10）：配置面板开面板时带当前
/// workspace 补发——服务重载配置并即刻推快照（面板预填源）。
pub struct WatchReq {
    /// 当前 workspace 根（Some = 绑定并重载配置 + 即推快照）。
    pub workspace_dir: Option<PathBuf>,
}

// ---------- 回执 ----------

/// 操作回执（`set_roots` 与 `set_clangd_path` 同型同 kind，design D7）：
/// `Ok(())` = 已受理（进程/配置在后台推进，结果经
/// [`KIND_CPP_INDEX_CHANGED`] 推进）；`Err` = 拒绝原因——由服务层配对
/// pending 台账进 notice 点名（spec: failure ... naming the operation）。
pub type OpResult = Result<(), String>;

/// 搜索回执——**自带 query 回显**：宿主比对当前输入，不符即丢
/// （陈旧回执/迟到 route error 同路，不进 notice——spec: no error is
/// shown）。无 workspace / 进程不可用 = 空表（spec: an empty list
/// rather than failing）。
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SearchHits {
    /// 回显的查询串（= 发出该 ask 时的输入）。
    pub query: String,
    /// 命中列表（无 workspace / 无命中 = 空表）。
    pub hits: Vec<SymbolHit>,
}

// ---------- 推送快照 ----------

/// 索引快照（[`KIND_CPP_INDEX_CHANGED`] 的载荷——`Arc` 由
/// `Payload::Typed` 承担，载荷类型即本类型）。
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct IndexSnapshot {
    /// 状态快照（phase / roots / file_count / elapsed / error /
    /// 解析来源与回落提示 / 配置目录）。
    pub status: IndexStatus,
    /// 全量诊断（按文件累积、按文件替换；`Arc` 共享）。
    pub diagnostics: Arc<[CppDiagnostic]>,
}

// ---------- kind 常量（Envelope.kind） ----------

/// root 注入（ask）。
pub const KIND_CPP_SET_ROOTS: &str = "cpp.set_roots";
/// 操作回执（`set_roots` / `set_clangd_path` 共用，design D7）。
pub const KIND_CPP_OP_REPLY: &str = "cpp.op_reply";
/// 符号搜索（ask）。
pub const KIND_CPP_SEARCH: &str = "cpp.search";
/// 搜索回执（ask 回执，带 query 回显）。
pub const KIND_CPP_SEARCH_REPLY: &str = "cpp.search_reply";
/// clangd 安装目录配置（ask；回执走 [`KIND_CPP_OP_REPLY`]）。
pub const KIND_CPP_SET_CLANGD_PATH: &str = "cpp.set_clangd_path";
/// 视图订阅握手（tell）。
pub const KIND_CPP_WATCH: &str = "cpp.watch";
/// 索引状态与诊断推送（tell——`corr = None`，载荷 [`IndexSnapshot`]；
/// phase/来源翻转必推、进度 ≥1s 节流，design D7）。
pub const KIND_CPP_INDEX_CHANGED: &str = "cpp.index_changed";
