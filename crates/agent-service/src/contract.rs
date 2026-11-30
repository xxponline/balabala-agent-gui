//! 消息契约（design D3）：kind 常量与载荷类型——GUI 与 `AgentService`
//! 之间唯一的共享词汇。全部类型宿主同二进制（非 dylib 边界，不进
//! `contracts`）；payload 经 `Payload::Typed(Arc<..>)` 零拷贝透传。

use kameo::actor::ActorRef;
use pi_shell_rs::gpui_agent::actor::RpcActor;
use pi_shell_rs::rpc::client::CommandSender;
use serde_json::Value;
use std::path::PathBuf;
use std::sync::Arc;

use crate::pairing::TerminalSink;

// ----------契约类标记 ----------

/// agent 契约类标记（change `singleton-per-contract`, design D1）：骨架侧
/// "agent 这一类服务"的身份判据——只承载 `TypeId`，无字段无行为；宿主以
/// `ContractId::of::<AgentContract>()` 铸造（进程内服务不经 dylib 符号）。
pub struct AgentContract;

// ---------- 身份与投影 ----------

/// 会话稳定身份（服务分配；`gpui EntityId` 消亡后的替代，design D4）。
#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug, PartialOrd, Ord)]
pub struct SessionId(pub u64);

impl std::fmt::Display for SessionId {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{}", self.0)
    }
}

/// 会话语义状态（与旧 GUI `SessionStatus` 同义，随 change 移入服务侧）：
/// `Starting`（已创建无输出）→ `Running`（已有输出）→ `Exited`（io 终止）。
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum SessionStatus {
    Starting,
    Running,
    Exited,
}

/// 单会话清单项（列表/徽章/状态栏渲染源）。
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SessionInfo {
    pub id: SessionId,
    pub name: String,
    pub project_root: PathBuf,
    pub status: SessionStatus,
}

/// 全量会话投影（`sessions_changed` 事件载荷 = 快照，零回程，D10）。
#[derive(Clone, Debug)]
pub struct SessionView {
    pub sessions: Arc<[SessionInfo]>,
    pub active: Option<SessionId>,
}

// ---------- 控制（GUI → 服务，一律 ask，D6） ----------

pub struct SelectReq(pub SessionId);
pub struct CreateReq {
    pub root: PathBuf,
}
pub struct CloseReq(pub SessionId);

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct SelectOk;
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct CloseOk;
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct CreateOk(pub SessionId);

/// 控制失败载荷（spec delta: notice 点名失败操作的文案来源）。
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ControlErr(pub String);

/// 控制回执：`Result<Ok, ControlErr>`（回复 kind = `KIND_CONTROL_REPLY`）。
pub type ControlResult<T> = Result<T, ControlErr>;

// ---------- 观察/订阅（服务 → GUI） ----------

/// watch 握手载荷（订阅身份取信封 `from`，不走载荷，D3）。
pub struct WatchReq;

/// 会话投影事件（事件自带快照）。
#[derive(Clone, Debug)]
pub struct SessionsChanged(pub SessionView);

// ---------- attach 配对（embed-gpui-agent-terminal task 2.3, design D4） ----------

/// attach 请求：GUI 登记组件侧身份（控制面，envelope ask）。
#[derive(Clone)]
pub struct AttachReq {
    /// 目标会话。
    pub id: SessionId,
    /// GUI 侧身份 actor（强引用住 GUI 映射表；表内存 Weak —— S2 RAII）。
    pub sink: ActorRef<TerminalSink>,
}

/// attach 回执三件（组件 `from_parts` 入参，全 Clone —— design D4）。
#[derive(Clone)]
pub struct AttachOk {
    /// 路由 actor（组件经它自订阅事件扇出）。
    pub rpc_actor: ActorRef<RpcActor>,
    /// 命令句柄（prompt/abort 等出站）。
    pub commander: CommandSender,
    /// `get_state` 探活原始返回（组件状态注入）。
    pub probe: Value,
}

// CommandSender 只 derive了 Clone（无 Debug）——手写最小面。
impl std::fmt::Debug for AttachOk {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("AttachOk")
            .field("rpc_actor", &self.rpc_actor)
            .field("commander", &"<CommandSender>")
            .field("probe", &self.probe)
            .finish()
    }
}

// ---------- kind 常量（Envelope.kind；追踪/分发用，不依赖 TypeId，D5） ----------

pub const KIND_SELECT: &str = "select";
pub const KIND_CREATE: &str = "create";
pub const KIND_CLOSE: &str = "close";
pub const KIND_WATCH: &str = "watch";
/// attach 配对登记（ask → `ControlResult<AttachOk>`，task 2.3 / design D4）。
pub const KIND_ATTACH: &str = "attach";
pub const KIND_SESSIONS_CHANGED: &str = "sessions_changed";
/// 控制 ask 的回执 kind（载荷 = 各操作的 `ControlResult<_>`）。
pub const KIND_CONTROL_REPLY: &str = "control.reply";
