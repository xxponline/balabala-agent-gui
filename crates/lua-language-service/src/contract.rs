//! 消息契约（change lua-language-service-bus design D3）：kind 常量与
//! DTO——GUI 与 `LuaIndexService` 之间唯一的共享词汇。形态对齐
//! `asset_service::contract`：契约住服务 crate，宿主 import 本模块。
//!
//! **两 ask 两 tell**：注入/搜索是 ask（用户操作失败必须可见），
//! 订阅握手/状态推送是 tell（快照 `Arc` 带内，逐推零克隆）。

use std::path::PathBuf;
use std::sync::Arc;

use crate::types::{IndexStatus, LuaDiagnostic, SymbolHit};

/// lua 契约类标记（对齐 `AgentContract`/`SolutionContract`/
/// `AssetContract`）："lua 这一类服务"的身份判据，宿主以
/// `ContractId::of::<LuaContract>()` 铸造。
pub struct LuaContract;

// ---------- 请求载荷 ----------

/// root 集全量替换注入（ask；spec: Root injection replaces the workspace
/// set——空表 = 清空 workspace）。
pub struct SetRootsReq {
    /// 注入的 root 集（全量替换；空 = 清空）。
    pub roots: Vec<PathBuf>,
}

/// 符号搜索（ask；实时搜索 = 每次输入变化一发，spec: as the user
/// types）。
pub struct SearchReq {
    /// 查询串——**回执原样回显**，宿主按它丢弃陈旧回执（design D3）。
    pub query: String,
}

/// 视图订阅握手（tell；单订阅者，对齐 asset/solution/agent 的 watch
/// 形态——loading 期发会被 fail-fast 拒，故由 GUI 见 `Available` 后
/// 补发）。
pub struct WatchReq;

// ---------- 回执 ----------

/// 注入回执：`Ok(())` = 已受理（索引在后台跑，结果经
/// [`KIND_LUA_INDEX_CHANGED`] 推进）；`Err` = 拒绝原因——由服务层配对
/// `pending_ops` 进 notice 点名（spec: failure is returned to the user
/// and surfaced as a failure notice naming the operation）。
pub type OpResult = Result<(), String>;

/// 搜索回执——**自带 query 回显**：宿主比对当前输入，不符即丢
/// （陈旧回执/迟到 route error 同路，不进 notice——spec: no error is
/// shown）。
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SearchHits {
    /// 回显的查询串（= 发出该 ask 时的输入）。
    pub query: String,
    /// 命中列表（无 workspace / 无命中 = 空表）。
    pub hits: Vec<SymbolHit>,
}

// ---------- 推送快照 ----------

/// 索引快照（[`KIND_LUA_INDEX_CHANGED`] 的载荷——设计记法
/// `IndexChanged(Arc<IndexSnapshot>)` 中的 `Arc` 由 `Payload::Typed`
/// 承担，载荷类型即本类型）。
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct IndexSnapshot {
    /// 状态快照（phase / roots / file_count / elapsed / error）。
    pub status: IndexStatus,
    /// 全量诊断——Idle 封才换新，中途封沿用上一份（`Arc` 共享）。
    pub diagnostics: Arc<[LuaDiagnostic]>,
}

// ---------- kind 常量（Envelope.kind） ----------

/// root 注入（ask）。
pub const KIND_LUA_SET_ROOTS: &str = "lua.set_roots";
/// 注入回执（ask 回执）。
pub const KIND_LUA_OP_REPLY: &str = "lua.op_reply";
/// 符号搜索（ask）。
pub const KIND_LUA_SEARCH: &str = "lua.search";
/// 搜索回执（ask 回执，带 query 回显）。
pub const KIND_LUA_SEARCH_REPLY: &str = "lua.search_reply";
/// 视图订阅握手（tell）。
pub const KIND_LUA_WATCH: &str = "lua.watch";
/// 索引状态与诊断推送（tell——`corr = None`，载荷 [`IndexSnapshot`]；
/// phase 转换必推、进度 ≥1s 节流，design D4）。
pub const KIND_LUA_INDEX_CHANGED: &str = "lua.index_changed";
