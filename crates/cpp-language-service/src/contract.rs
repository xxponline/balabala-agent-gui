//! 消息契约（change cpp-language-service design D7；change
//! clean-batch-actor-migration 改 actor 通路）：请求类型、状态机词汇与
//! 视图快照 —— GUI 与 `CppIndexService` actor 之间唯一的共享词汇。
//!
//! actor 通路（clean-batch design D3/D4）：注入/配置 = ask（受理/拒绝
//! 直答）；搜索 = **嵌入式回执通道**（`SearchCall` tell + oneshot，读线程
//! 应答经 actor 配对直答，信箱不阻塞）；订阅 = `WatchReq` 携 `VmHandle`
//! 推口；状态推送 = `IndexChanged` typed tell。旧 Envelope kind 常量退役。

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
#[derive(Clone, Debug)]
pub struct SetRootsReq {
    /// 注入的 root 集（全量替换；空 = 清空）。
    pub roots: Vec<PathBuf>,
    /// 当前 workspace 根（Some = 绑定并重载配置）。
    pub workspace_dir: Option<PathBuf>,
}

/// 符号搜索（ask；实时搜索 = 每次输入变化一发，spec: as the user
/// types）。
#[derive(Clone, Debug)]
pub struct SearchReq {
    /// 查询串——**回执原样回显**，宿主按它丢弃陈旧回执（design D7）。
    pub query: String,
}

/// clangd 安装目录配置（ask；spec: clangd path configuration persists
/// through the service——服务校验 → 服务写 `.balabala.clangd.json` →
/// 回执；拒绝零写入）。
#[derive(Clone, Debug)]
pub struct SetClangdPathReq {
    /// workspace 根（配置文件落点；空 = 拒绝 "no workspace"）。
    pub workspace_dir: PathBuf,
    /// 待持久化的 clangd 安装目录（须含可执行 clangd）。
    pub clangd_dir: PathBuf,
}

/// 视图订阅握手（tell；单订阅者推口）。`workspace_dir`（design D10）：
/// 配置面板开面板时带当前 workspace 补发——服务重载配置并即刻推快照
/// （面板预填源）。
#[derive(Clone)]
pub struct WatchReq {
    /// 订阅者推口（VM actor 句柄包装）。
    pub vm: VmHandle,
    /// 当前 workspace 根（Some = 绑定并重载配置 + 即推快照）。
    pub workspace_dir: Option<PathBuf>,
}

/// 读当前索引快照（ask，冷启动补读/测试观测；无载荷）。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct GetState;

/// 符号搜索调用（tell + **嵌入式回执通道**，clean-batch design D3）：
/// handler 登记 pending + 写请求帧即返回（信箱不阻塞）；clangd 读线程
/// 应答经 actor 按 id 配对后由 `reply` oneshot 直答（调用方自持截止）。
pub struct SearchCall {
    /// 查询串（回执原样回显）。
    pub query: String,
    /// 回执通道（落地/拒绝/EOF 后发送；接收端 drop = 调用方已走）。
    pub reply: tokio::sync::oneshot::Sender<SearchHits>,
}

// ---------- 回执 ----------

/// 操作回执（`set_roots` 与 `set_clangd_path` 同型，design D7）：
/// `Ok(())` = 已受理（进程/配置在后台推进，结果经 [`IndexChanged`]
/// 推进）；`Err` = 拒绝原因——VM 点名进 notice（spec: failure ...
/// naming the operation）。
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

/// 索引快照（状态 + 全量诊断；`Arc` 共享诊断切片）。
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct IndexSnapshot {
    /// 状态快照（phase / roots / file_count / elapsed / error /
    /// 解析来源与回落提示 / 配置目录）。
    pub status: IndexStatus,
    /// 全量诊断（按文件累积、按文件替换；`Arc` 共享）。
    pub diagnostics: Arc<[CppDiagnostic]>,
}

/// 索引状态与诊断推送（typed tell，载荷自带快照；phase/来源翻转必推、
/// 进度 ≥1s 节流，design D7）。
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

/// 通用实现：VM actor 侧直接以 `ActorRef<Vm>` 包进来。
impl<Vm> PushPort for kameo::actor::ActorRef<Vm>
where
    Vm: kameo::Actor + kameo::message::Message<IndexChanged, Reply = ()> + Send + Sync + 'static,
{
    fn push(&self, event: IndexChanged) {
        let _ = self.tell(event).try_send();
    }
}
