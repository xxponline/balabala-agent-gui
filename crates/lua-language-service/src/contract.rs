//! 消息契约（change lua-language-service-bus design D3；change
//! clean-batch-actor-migration 改 actor 通路）：请求类型、状态机词汇与
//! 视图快照 —— GUI / debug 视图与 `LuaIndexService` actor 之间唯一的
//! 共享词汇。形态对齐 `asset_service::contract`。
//!
//! actor 通路（clean-batch design D2）：注入 = `SetRootsReq` ask（受理即
//! 回执，索引经分块自投后台跑）；搜索 = `SearchReq` ask（直读活后端，
//! 块间插队 ⇒ 部分可见性）；订阅 = `WatchReq` 携 `VmHandle` 推口；状态
//! 推送 = `IndexChanged` typed tell。旧 Envelope kind 常量退役。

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
#[derive(Clone, Debug)]
pub struct SetRootsReq {
    /// 注入的 root 集（全量替换；空 = 清空）。
    pub roots: Vec<PathBuf>,
}

/// 符号搜索（ask；实时搜索 = 每次输入变化一发，spec: as the user
/// types）。
#[derive(Clone, Debug)]
pub struct SearchReq {
    /// 查询串——**回执原样回显**，宿主按它丢弃陈旧回执（design D3）。
    pub query: String,
}

/// 视图订阅握手（tell；单订阅者推口，对齐 asset/missive）。
#[derive(Clone)]
pub struct WatchReq {
    /// 订阅者推口（VM actor 句柄包装）。
    pub vm: VmHandle,
}

/// 读当前索引快照（ask，冷启动补读/测试观测；无载荷）。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct GetState;

// ---------- 回执 ----------

/// 注入回执：`Ok(())` = 已受理（索引在后台跑，结果经
/// [`IndexChanged`] 推进）；`Err` = 拒绝原因——VM 点名进 notice
/// （spec: failure is returned to the user and surfaced as a failure
/// notice naming the operation）。
pub type OpResult = Result<(), String>;

/// 搜索回执——**自带 query 回显**：宿主比对当前输入，不符即丢
/// （陈旧回执不进 notice——spec: no error is shown）。
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SearchHits {
    /// 回显的查询串（= 发出该 ask 时的输入）。
    pub query: String,
    /// 命中列表（无 workspace / 无命中 = 空表）。
    pub hits: Vec<SymbolHit>,
}

// ---------- 推送快照 ----------

/// 索引快照（状态 + 全量诊断；`Arc` 共享诊断切片，逐推零克隆）。
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct IndexSnapshot {
    /// 状态快照（phase / roots / file_count / elapsed / error）。
    pub status: IndexStatus,
    /// 全量诊断——Idle 封才换新，中途封沿用上一份（`Arc` 共享）。
    pub diagnostics: Arc<[LuaDiagnostic]>,
}

/// 索引状态与诊断推送（typed tell，载荷自带快照；phase 转换必推、
/// 进度 ≥1s 节流，design D4）。
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct IndexChanged(pub IndexSnapshot);

// ---------- VM 推口（依赖方向钉死：service 不认识 vm） ----------

/// 视图推送口（asset `PushPort` 同款）：服务侧只依赖本 trait。
pub trait PushPort: Send + Sync + 'static {
    /// 推一帧索引快照（tell 语义，无回执）。
    fn push(&self, event: IndexChanged);
}

/// 订阅者句柄（`WatchReq` 携带；不透明推口）。
#[derive(Clone)]
pub struct VmHandle(pub Arc<dyn PushPort>);

/// 通用实现：VM actor 侧直接以 `ActorRef<Vm>` 包进来（Vm 实现
/// `Message<IndexChanged, Reply = ()>`）。
impl<Vm> PushPort for kameo::actor::ActorRef<Vm>
where
    Vm: kameo::Actor + kameo::message::Message<IndexChanged, Reply = ()> + Send + Sync + 'static,
{
    fn push(&self, event: IndexChanged) {
        // fail-fast: try_send 满即弃（快照单调，下一条必达 ⇒ 无旧态残留）
        let _ = self.tell(event).try_send();
    }
}