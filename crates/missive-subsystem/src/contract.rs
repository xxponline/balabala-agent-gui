//! 消息契约（change add-missive-subsystem design D2；change
//! clean-batch-actor-migration 改 actor 通路）：操作 id、请求类型、
//! 状态机词汇与视图快照 —— GUI / debug 视图 / 未来 agent 工具与
//! `MissiveService` actor 之间唯一的共享词汇。形态对齐 `asset_subsystem::contract`。
//!
//! **id 一律不透明**：`from.id` / `to.id` 是不做解析的字符串（身份解析
//! 属未来 AgentEntity）；`solution` / `project` 存既有节点 id 形式
//! （`solution://<path>` / `project://<path>`，workspace-subsystem 约定），
//! 记录但**不参与**视图过滤。
//!
//! actor 通路（clean-batch design D5）：操作 = `OpCall`（嵌入式回执通道，
//! D3 同款 —— 存储 offload 不阻塞信箱，spec "Message handler never blocks
//! on storage"）；读视图 = `GetState` ask；链整读 = `GetChain` ask
//! （add-missive-chain-detail D1 —— `ctx.spawn` 延迟直答，走链在
//! `spawn_blocking` 内，handler 不碰存储）；订阅 = `WatchReq` 携 `VmHandle`
//! 推口；绑定 = `SetWorkspaceReq` tell。六个**操作 id** 是结构化调用面
//! 的下拉键（非总线 kind）。

use app_core::vocab::{ActionDesc, ExecutedBy};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use std::fmt;
use std::path::PathBuf;
use std::sync::{Arc, OnceLock};

// ---------- 契约类标记 ----------

/// 书信契约类标记（对齐 `AssetContract` / `SolutionContract`）：
/// 宿主以 `ContractId::of::<MissiveContract>()` 铸造。
pub struct MissiveContract;

// ---------- 操作 id（结构化调用面下拉键；原 `missive.*` kind 家族） ----------

/// 创建书信 —— `CreateReq`。
pub const KIND_CREATE: &str = "missive.create";
/// 修改书信内容字段 —— `UpdateReq`。
pub const KIND_UPDATE: &str = "missive.update";
/// 认领（new → processing）—— `ClaimReq`。
pub const KIND_CLAIM: &str = "missive.claim";
/// 完成阶段（new|processing → PhaseDone）—— `CompleteReq`。
pub const KIND_COMPLETE: &str = "missive.complete";
/// 收口链条（PhaseDone 尾 → Done）—— `FinalizeReq`。
pub const KIND_FINALIZE: &str = "missive.finalize";
/// 删除整条已收口链条（Done 起点）—— `DeleteReq`。
pub const KIND_DELETE: &str = "missive.delete";

// ---------- 行动作描述符（change missive-row-context-menu D4；change
// add-handoff-to-implement 7.1 改按行构造） ----------

/// 书信行右键菜单的 `打开` 动作 id（`打开`）—— 节点动作 id 词汇与
/// `configure.open` 同族；回执/路由按 id 不按文案。
pub const ACTION_OPEN: &str = "open";

/// 书信行右键菜单的 `转发` 动作 id（change add-handoff-to-implement D7；
/// change add-common-missive 2.1 放宽）：`handoff_to_implement` 或
/// `common` 且 `new` 的行携带，label 同样归服务。
pub const ACTION_FORWARD: &str = "forward";

/// 书信行右键菜单的 `完成` 动作 id（change add-common-missive 2.1）：
/// 只有 `common` 且 `new` 的行携带，label 同样归服务。
pub const ACTION_COMPLETE: &str = "complete";

/// `打开` 描述符（所有行恒附；view-executed —— 开签是视图能力，服务无
/// 状态参与 ⇒ 视图执行不发 invoke；label 归服务）。
fn open_desc() -> ActionDesc {
    ActionDesc {
        id: ACTION_OPEN.to_string(),
        label: "打开".to_string(),
        checked: None,
        execution: ExecutedBy::View,
        children: Arc::from([]),
    }
}

/// `转发` 描述符（`handoff_to_implement` 或 `common` 且 `new` 的行；同样
/// view-executed ⇒ 激活不发 invoke，菜单零往返）。
fn forward_desc() -> ActionDesc {
    ActionDesc {
        id: ACTION_FORWARD.to_string(),
        label: "转发".to_string(),
        checked: None,
        execution: ExecutedBy::View,
        children: Arc::from([]),
    }
}

/// `完成` 描述符（仅 `common` 且 `new` 的行；view-executed ⇒ 菜单零往返）。
fn complete_desc() -> ActionDesc {
    ActionDesc {
        id: ACTION_COMPLETE.to_string(),
        label: "完成".to_string(),
        checked: None,
        execution: ExecutedBy::View,
        children: Arc::from([]),
    }
}

/// 按行构造书信行右键菜单动作（change add-common-missive 2.1；spec:
/// Published missive rows carry action descriptors —— 每行恒附 `打开`；
/// `handoff_to_implement` / `common` 且 `new` 的行再附 `转发`；`common`
/// 且 `new` 的行另附 `完成`，其余行不带）。
///
/// 共享三份 `OnceLock`（asset `view_row_actions` 同款）：`打开` 全行同
/// 一条 ⇒ 无附加动作的行 `Arc` 克隆只 bump 引用计数（每行零分配）；
/// `转发` 只在 handoff-new 行二次分配，`转发 + 完成` 只在 common-new 行。
/// label 归服务：视图不需认识 id 就能显示；描述符随快照下传 ⇒ 菜单构建
/// 零往返。
pub fn missive_actions(missive_type: MissiveType, status: Status) -> Arc<[ActionDesc]> {
    static OPEN: OnceLock<Arc<[ActionDesc]>> = OnceLock::new();
    static OPEN_FORWARD: OnceLock<Arc<[ActionDesc]>> = OnceLock::new();
    static OPEN_FORWARD_COMPLETE: OnceLock<Arc<[ActionDesc]>> = OnceLock::new();
    let open = OPEN.get_or_init(|| Arc::from(vec![open_desc()]));
    if missive_type == MissiveType::Common && status == Status::New {
        OPEN_FORWARD_COMPLETE
            .get_or_init(|| Arc::from(vec![open_desc(), forward_desc(), complete_desc()]))
            .clone()
    } else if missive_type == MissiveType::HandoffToImplement && status == Status::New {
        OPEN_FORWARD
            .get_or_init(|| Arc::from(vec![open_desc(), forward_desc()]))
            .clone()
    } else {
        open.clone()
    }
}

// ---------- 状态机 ----------

/// 书信状态：`new → processing → PhaseDone → Done`，只进不退。
///
/// 线上/JSON 形态由 serde rename 钉死为 `new` / `processing` /
/// `PhaseDone` / `Done`（spec: 状态词汇）。
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize, JsonSchema)]
pub enum Status {
    /// 待处理。
    #[serde(rename = "new")]
    New,
    /// 已认领、处理中。
    #[serde(rename = "processing")]
    Processing,
    /// 阶段完成（等价于"等待收口"）。
    #[serde(rename = "PhaseDone")]
    PhaseDone,
    /// 已收口；只有它可以被删除。
    #[serde(rename = "Done")]
    Done,
}

impl Status {
    /// 视图可见性：只有 `new` / `processing` 进发布快照。
    pub fn is_active(self) -> bool {
        matches!(self, Status::New | Status::Processing)
    }

    /// 前向转移是否合法（`from → to`，只允许 spec 规定的方向）。
    ///
    /// `claim` / `complete` / `finalize` 的具体前置在 service 侧再收紧
    /// （例如 complete 允许跳过 processing，但 finalize 只能从 PhaseDone）。
    pub fn can_move_to(self, to: Status) -> bool {
        matches!(
            (self, to),
            (Status::New, Status::Processing)
                | (Status::New, Status::PhaseDone)
                | (Status::Processing, Status::PhaseDone)
                | (Status::PhaseDone, Status::Done)
        )
    }
}

impl fmt::Display for Status {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            Status::New => "new",
            Status::Processing => "processing",
            Status::PhaseDone => "PhaseDone",
            Status::Done => "Done",
        })
    }
}

// ---------- 参与者 ----------

/// 参与者类型：agent 或 user。
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub enum ActorType {
    /// agent 侧。
    #[serde(rename = "agent")]
    Agent,
    /// 人类操作者。
    #[serde(rename = "user")]
    User,
}

impl fmt::Display for ActorType {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            ActorType::Agent => "agent",
            ActorType::User => "user",
        })
    }
}

/// 书信体裁（列值即枚举串；旧数据无体裁 / 未识别旧值 → `common`）。
///
/// change add-structured-ask-questions design D2：`type` 与 `content` 同构
/// —— `ask_questions` 的 content 是结构化 JSON、`ack_questions` 是平铺对账
/// 文本、`common` 永远裸文本不解析。change add-handoff-to-implement D1：
/// `handoff_to_implement` 与 `common` 同口径 —— 平铺 md 裸文本不校验。
/// change add-common-missive D1：`Default` 更名 `Common`（wire 名 `common`，
/// 兼容读取旧值 `default`）。
#[derive(
    Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema,
)]
pub enum MissiveType {
    /// 自由文本正文（v1 旧书信与无体裁记录的兜底）。
    #[default]
    #[serde(rename = "common", alias = "default")]
    Common,
    /// 结构化问题（content = `{context?, questions[]}` JSON 对象）。
    #[serde(rename = "ask_questions")]
    AskQuestions,
    /// 平铺对账正文（回答记录，content 不含 context）。
    #[serde(rename = "ack_questions")]
    AckQuestions,
    /// 工作交接正文（平铺 md 裸文本，与 `common` 同解析口径；
    /// change add-handoff-to-implement D1）。
    #[serde(rename = "handoff_to_implement")]
    HandoffToImplement,
}

impl fmt::Display for MissiveType {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            MissiveType::Common => "common",
            MissiveType::AskQuestions => "ask_questions",
            MissiveType::AckQuestions => "ack_questions",
            MissiveType::HandoffToImplement => "handoff_to_implement",
        })
    }
}

/// 参与者：类型 + **不透明** id 字符串（服务不解析 id 内容）。
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct Actor {
    /// agent | user。
    #[serde(rename = "type")]
    pub kind: ActorType,
    /// 不透明身份字符串（原样存储，不校验格式）。
    pub id: String,
}

impl fmt::Display for Actor {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}:{}", self.kind, self.id)
    }
}

// ---------- 请求载荷 ----------

/// 创建书信。`prev = Some(id)` 时服务校验前驱位置（存在 / PhaseDone /
/// 无后继），任一不满足即拒绝且不落库。
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct CreateReq {
    /// 标题。
    pub title: String,
    /// 正文。
    pub content: String,
    /// 体裁（wire 名 `type`；缺省 = `common`，兼容旧调用方）。
    #[serde(rename = "type", default)]
    pub missive_type: MissiveType,
    /// 发起方。
    pub from: Actor,
    /// 接收方。
    pub to: Actor,
    /// 来源会话标识（仅记录，不参与校验/路由）。
    #[serde(default)]
    pub from_session: Option<String>,
    /// 目标会话标识（仅记录）。
    #[serde(default)]
    pub to_session: Option<String>,
    /// 所属 solution 节点 id（`solution://<path>`），仅记录。
    #[serde(default)]
    pub solution: Option<String>,
    /// 所属 project 节点 id（`project://<path>`），仅记录。
    #[serde(default)]
    pub project: Option<String>,
    /// 因果前驱（无则链条起点）。
    #[serde(default)]
    pub prev: Option<i64>,
}

/// 修改书信的**内容字段**（状态只经 claim / complete / finalize / delete）。
/// 缺省字段 = 保持不变。
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct UpdateReq {
    /// 目标书信 id。
    pub id: i64,
    /// 新标题（None = 不变）。
    #[serde(default)]
    pub title: Option<String>,
    /// 新正文（None = 不变）。
    #[serde(default)]
    pub content: Option<String>,
    /// 新发起方（None = 不变）。
    #[serde(default)]
    pub from: Option<Actor>,
    /// 新接收方（None = 不变）。
    #[serde(default)]
    pub to: Option<Actor>,
    /// 新 solution 归属（None = 不变）。
    #[serde(default)]
    pub solution: Option<String>,
    /// 新 project 归属（None = 不变）。
    #[serde(default)]
    pub project: Option<String>,
}

/// 认领：`new → processing`。
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct ClaimReq {
    /// 目标书信 id。
    pub id: i64,
}

/// 完成阶段：`new | processing → PhaseDone`（人类路径可跳过 processing）。
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct CompleteReq {
    /// 目标书信 id。
    pub id: i64,
}

/// 收口：仅尾节点（无后继）且 `PhaseDone → Done`。
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct FinalizeReq {
    /// 目标书信 id。
    pub id: i64,
}

/// 删除：仅 `Done` 书信，连同全部前驱级联删除。
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct DeleteReq {
    /// 链条尾节点（Done）id。
    pub id: i64,
}

/// 视图订阅握手（tell；对齐 asset 的单订阅者推口形态）。
#[derive(Clone)]
pub struct WatchReq {
    /// 订阅者推口（VM actor 句柄包装）。
    pub vm: VmHandle,
}

/// 读当前视图（ask，冷启动补读；无载荷）。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct GetState;

/// 读整条链（ask，链中任意成员 id —— detail-content 链详情签的取链面，
/// change add-missive-chain-detail design D1）。
///
/// 真 ask + `ctx.spawn` 延迟直答：链读要碰存储，handler 立即返回、走链在
/// `spawn_blocking` 内完成（spec: Message handler never blocks on storage），
/// 回执随 future 结算直答调用方 —— 调用方自持截止时限（`VM_ASK_TIMEOUT`
/// 同款，detail-content design D7）。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct GetChain {
    /// 链中任意成员 id（未知 id → [`OpError::NotFound`]）。
    pub id: i64,
}

/// 链读回执：head→tail 有序全链（全字段记录、含活跃/已完成两面混态
/// 成员），或显式错误（[`OpError::NotFound`] / [`OpError::NoWorkspace`] /
/// [`OpError::Store`]）。链读零视图发布。
pub type ChainResult = Result<Vec<MissiveInfo>, OpError>;

/// 结构化操作调用（tell + **嵌入式回执通道**，clean-batch design D3/D5）：
/// 存储 offload 期间信箱不阻塞（spec: Message handler never blocks on
/// storage），结果经 `reply` oneshot 直答调用方（调用方自持截止时限）。
pub struct OpCall {
    /// 已校验的强类型操作（与 debug 视图分发同一词汇）。
    pub op: crate::ops::ParsedRequest,
    /// 回执通道（服务落地/拒绝后发送；接收端 drop = 调用方已走，静默弃）。
    pub reply: tokio::sync::oneshot::Sender<OpResult>,
}

/// 绑定/切换工作区 —— 存储文件随工作区切换。
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SetWorkspaceReq {
    /// 工作区根目录（存储文件 = `<dir>/.balabala.missive.db`）。
    pub workspace_dir: PathBuf,
}

// ---------- 视图快照与事件 ----------

/// 书信视图行（服务 → GUI / debug 的读取出口与事件载荷）。
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct MissiveInfo {
    /// 单调 id。
    pub id: i64,
    /// 标题。
    pub title: String,
    /// 正文。
    pub content: String,
    /// 体裁（旧数据 = `common`）。
    pub missive_type: MissiveType,
    /// 发起方。
    pub from: Actor,
    /// 接收方。
    pub to: Actor,
    /// 来源会话标识（仅记录）。
    pub from_session: Option<String>,
    /// 目标会话标识（仅记录）。
    pub to_session: Option<String>,
    /// 当前状态。
    pub status: Status,
    /// 所属 solution 节点 id（仅记录）。
    pub solution: Option<String>,
    /// 所属 project 节点 id（仅记录）。
    pub project: Option<String>,
    /// 因果前驱 id。
    pub prev: Option<i64>,
    /// 创建时间（epoch ms）。
    pub created_at: i64,
    /// 最近更新时间（epoch ms）。
    pub updated_at: i64,
    /// 行右键菜单动作描述符（spec: menu items come from the descriptors
    /// the service attached to that row in the published view）——
    /// 随快照下传，菜单构建零往返；按行构造（[`missive_actions`]）：
    /// 恒含 `打开`，`handoff_to_implement` / `common` 且 `new` 的行另含
    /// `转发`，`common` 且 `new` 的行再含 `完成`。
    pub actions: Arc<[ActionDesc]>,
}

/// 发布快照：活跃书信 + 已完成书信 + 视图代数。
///
/// 两个集合**分开**：`missives` 是行动面（`new` / `processing`），
/// `finished` 是历史面（`PhaseDone` / `Done`）。书信面板默认只显示行动面，
/// 打开"显示已完成"后追加历史面 —— 发布语义因此不需要按视图开关变化。
#[derive(Clone, Debug, PartialEq, Eq, Default)]
pub struct MissiveSnapshot {
    /// 活跃书信（`new` / `processing`，按 id 升序）。
    pub missives: Vec<MissiveInfo>,
    /// 已完成书信（`PhaseDone` / `Done`，按 id 升序）。
    pub finished: Vec<MissiveInfo>,
    /// 视图代数：每次落地 +1 —— 面板以相等比对做 O(1) 失效检测。
    pub generation: u64,
}

/// 视图变更事件（tell 自带快照；载荷粒度 = 整视图）。
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct MissivesChanged(pub MissiveSnapshot);

// ---------- 回执 ----------

/// 结构化回执错误（对齐 `asset_subsystem::OpError` 的归因思路）。
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum OpError {
    /// 工作区尚未绑定（注册从未到达）。
    NoWorkspace,
    /// 目标书信不存在。
    NotFound(i64),
    /// 前驱不存在。
    PredecessorMissing(i64),
    /// 前驱状态不是 `PhaseDone`。
    PredecessorNotPhaseDone { id: i64, status: Status },
    /// 前驱已有后继（链条必须保持线性）。
    PredecessorHasSuccessor(i64),
    /// 前向状态转移非法（当前状态 / 目标状态）。
    IllegalTransition { id: i64, from: Status, to: Status },
    /// 收口目标有后继（只能收口尾节点）。
    NotTail(i64),
    /// 删除目标不是 `Done`（只允许从 Done 级联删除）。
    NotDone(i64),
    /// 存储层失败（I/O / SQL）。
    Store(String),
    /// content 不符合体裁 schema（点名违规处；不落库 / 不改记录）。
    InvalidContent(String),
}

impl fmt::Display for OpError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            OpError::NoWorkspace => write!(f, "no workspace bound"),
            OpError::NotFound(id) => write!(f, "missive {id} not found"),
            OpError::PredecessorMissing(id) => write!(f, "predecessor {id} not found"),
            OpError::PredecessorNotPhaseDone { id, status } => {
                write!(f, "predecessor {id} is {status}, not PhaseDone")
            }
            OpError::PredecessorHasSuccessor(id) => {
                write!(f, "predecessor {id} already has a successor")
            }
            OpError::IllegalTransition { id, from, to } => {
                write!(f, "missive {id} cannot move {from} -> {to}")
            }
            OpError::NotTail(id) => write!(f, "missive {id} is not the tail of its chain"),
            OpError::NotDone(id) => write!(f, "missive {id} is not Done"),
            OpError::Store(message) => write!(f, "store failure: {message}"),
            OpError::InvalidContent(message) => write!(f, "invalid content: {message}"),
        }
    }
}

/// 写操作回执：成功时携带**操作后的发布快照**（订阅者与调用方同一份）。
pub type OpResult = Result<MissiveSnapshot, OpError>;

// ---------- VM 推口（依赖方向钉死：service 不认识 vm） ----------

/// 视图推送口（asset `PushPort` 同款）：服务侧只依赖本 trait，
/// 不认识 VM actor 类型。
pub trait PushPort: Send + Sync + 'static {
    /// 推一帧视图变更（tell 语义，无回执）。
    fn push(&self, event: MissivesChanged);
}

/// 订阅者句柄（`WatchReq` 携带；不透明推口）。
#[derive(Clone)]
pub struct VmHandle(pub std::sync::Arc<dyn PushPort>);

/// 通用实现：VM actor 侧直接以 `ActorRef<Vm>` 包进来（Vm 实现
/// `Message<MissivesChanged, Reply = ()>`）。
impl<Vm> PushPort for kameo::actor::ActorRef<Vm>
where
    Vm: kameo::Actor + kameo::message::Message<MissivesChanged, Reply = ()> + Send + Sync + 'static,
{
    fn push(&self, event: MissivesChanged) {
        // fail-fast: try_send 满即弃（快照单调，下一条必达 ⇒ 无旧态残留）
        let _ = self.tell(event).try_send();
    }
}

// ---------- 契约面测试（change add-missive-chain-detail task 1.1） ----------

#[cfg(test)]
mod tests {
    use super::*;

    /// 链回执保持调用方给定的 head→tail 顺序与全字段记录。
    #[test]
    fn chain_receipt_preserves_order_and_fields() {
        let head = MissiveInfo {
            id: 1,
            title: "head".into(),
            content: "c1".into(),
            missive_type: MissiveType::AskQuestions,
            from: Actor {
                kind: ActorType::Agent,
                id: "a".into(),
            },
            to: Actor {
                kind: ActorType::User,
                id: "u".into(),
            },
            from_session: Some("project:///p\x1fmain".into()),
            to_session: Some("project:///p\x1fmain".into()),
            status: Status::PhaseDone,
            solution: None,
            project: None,
            prev: None,
            created_at: 0,
            updated_at: 0,
            actions: missive_actions(MissiveType::AskQuestions, Status::New),
        };
        let tail = MissiveInfo {
            id: 2,
            title: "tail".into(),
            status: Status::New,
            prev: Some(1),
            ..head.clone()
        };
        let chain: ChainResult = Ok(vec![head.clone(), tail]);
        let chain = chain.expect("chain ok");
        assert_eq!(chain.len(), 2);
        assert_eq!(chain[0].id, 1, "head first");
        assert_eq!(chain[1].id, 2, "tail last");
        assert_eq!(chain[0].title, "head", "成员保留全字段");
        assert_eq!(chain[1].prev, Some(1), "成员保留全字段");
        assert_eq!(
            chain[0].missive_type,
            MissiveType::AskQuestions,
            "体裁随回执保留"
        );
        assert_eq!(
            chain[0].from_session.as_deref(),
            Some("project:///p\x1fmain"),
            "会话对随回执保留"
        );
    }

    /// CreateReq 的体裁 wire 名 = `type`（serde rename），且旧调用方载荷
    /// （无 type / 会话对）仍可解析为缺省值。
    #[test]
    fn create_req_type_wire_name_and_legacy_common() {
        let req = CreateReq {
            title: "t".into(),
            content: "c".into(),
            missive_type: MissiveType::AskQuestions,
            from: Actor {
                kind: ActorType::Agent,
                id: "a".into(),
            },
            to: Actor {
                kind: ActorType::User,
                id: "u".into(),
            },
            from_session: Some("s".into()),
            to_session: None,
            solution: None,
            project: None,
            prev: None,
        };
        let value = serde_json::to_value(&req).expect("serialize");
        assert_eq!(
            value.get("type").and_then(|v| v.as_str()),
            Some("ask_questions"),
            "wire 名是 type"
        );
        // schemars 规格沿用同一 rename（debug 视图/工具共享这份规格）。
        let schema = serde_json::to_value(schemars::schema_for!(CreateReq)).expect("schema json");
        assert!(
            schema
                .get("properties")
                .is_some_and(|p| p.get("type").is_some()),
            "schema 属性含 type"
        );
        // 旧调用方载荷：无 type / 会话对 → 缺省 common + None。
        let legacy_value = serde_json::json!({
            "title": "t", "content": "c",
            "from": {"type": "agent", "id": "a"},
            "to": {"type": "user", "id": "u"}
        });
        let legacy: CreateReq = serde_json::from_value(legacy_value).expect("legacy parses");
        assert_eq!(legacy.missive_type, MissiveType::Common);
        assert_eq!(legacy.from_session, None);
        assert_eq!(legacy.to_session, None);
    }

    /// 链读错误族归因文案（spec: fail explicitly —— 点名原因）。
    #[test]
    fn chain_error_attribution_display() {
        assert_eq!(OpError::NotFound(7).to_string(), "missive 7 not found");
        assert_eq!(OpError::NoWorkspace.to_string(), "no workspace bound");
        assert_eq!(
            OpError::Store("disk full".into()).to_string(),
            "store failure: disk full"
        );
    }

    /// `GetChain` 为轻量值消息（Clone/Copy/Debug/PartialEq，ask 链路可搬）。
    #[test]
    fn get_chain_is_a_lightweight_value_message() {
        let a = GetChain { id: 42 };
        let b = a;
        assert_eq!(a, b);
        assert_eq!(format!("{a:?}"), "GetChain { id: 42 }");
    }

    /// change add-handoff-to-implement 1.1（spec: Missive record shape）：
    /// 体裁 wire 名 `handoff_to_implement` round-trip；旧数据（无 type）
    /// 缺省 `common` 不受影响。
    #[test]
    fn handoff_type_round_trips_and_legacy_stays_common() {
        let value = serde_json::to_value(MissiveType::HandoffToImplement).expect("serialize");
        assert_eq!(value, serde_json::json!("handoff_to_implement"));
        let back: MissiveType =
            serde_json::from_value(serde_json::json!("handoff_to_implement")).expect("parse");
        assert_eq!(back, MissiveType::HandoffToImplement);
        assert_eq!(back.to_string(), "handoff_to_implement");
        // 旧调用方载荷无 type → 缺省 common（既有语义不破）。
        let legacy: CreateReq = serde_json::from_value(serde_json::json!({
            "title": "t", "content": "c",
            "from": {"type": "agent", "id": "a"},
            "to": {"type": "user", "id": "u"}
        }))
        .expect("legacy parses");
        assert_eq!(legacy.missive_type, MissiveType::Common);
        // schemars 规格同样携带新词（debug 视图/工具共享这份规格）。
        let schema = serde_json::to_value(schemars::schema_for!(CreateReq)).expect("schema json");
        assert!(
            schema.to_string().contains("handoff_to_implement"),
            "schema 枚举词表须含 handoff_to_implement"
        );
    }

    /// change add-common-missive 1.1（spec: Missive type vocabulary and
    /// legacy fallback）：体裁 wire 名 `common` round-trip；旧值 `default`
    /// 兼容读作 `common`。
    #[test]
    fn common_type_round_trips_and_accepts_legacy_default() {
        let value = serde_json::to_value(MissiveType::Common).expect("serialize");
        assert_eq!(value, serde_json::json!("common"));
        let back: MissiveType =
            serde_json::from_value(serde_json::json!("common")).expect("parse");
        assert_eq!(back, MissiveType::Common);
        assert_eq!(back.to_string(), "common");
        let legacy: MissiveType =
            serde_json::from_value(serde_json::json!("default")).expect("legacy alias parses");
        assert_eq!(legacy, MissiveType::Common);
        assert_eq!(MissiveType::default(), MissiveType::Common);
    }

    /// change add-common-missive 2.1（spec: Published missive rows carry
    /// action descriptors / Forward and complete descriptors follow type and
    /// status）：动作描述符全矩阵 —— 每行恒附 `打开`；`new` 的
    /// `handoff_to_implement` 与 `common` 行附 `转发`；`new` 的 `common`
    /// 行另附 `完成`；其余行只有 `打开`。label 归服务、view-executed。
    #[test]
    fn action_descriptors_follow_type_and_status() {
        let labels = |m: MissiveType, s: Status| -> Vec<String> {
            missive_actions(m, s)
                .iter()
                .map(|d| d.label.clone())
                .collect()
        };
        // common + new → 打开 / 转发 / 完成
        assert_eq!(
            labels(MissiveType::Common, Status::New),
            vec!["打开", "转发", "完成"],
            "common-new 行三项"
        );
        // handoff + new → 打开 / 转发
        assert_eq!(
            labels(MissiveType::HandoffToImplement, Status::New),
            vec!["打开", "转发"],
            "handoff-new 行两项"
        );
        // 其余一切组合 → 只有 打开
        for m in [
            MissiveType::Common,
            MissiveType::HandoffToImplement,
            MissiveType::AskQuestions,
            MissiveType::AckQuestions,
        ] {
            for s in [Status::Processing, Status::PhaseDone, Status::Done] {
                assert_eq!(labels(m, s), vec!["打开"], "{m} / {s} 只有打开");
            }
        }
        for m in [MissiveType::AskQuestions, MissiveType::AckQuestions] {
            assert_eq!(labels(m, Status::New), vec!["打开"], "{m} / new 只有打开");
        }
        // 描述符语义面：id 稳定、label 归服务、全部 view-executed（激活不发 invoke）。
        let common_new = missive_actions(MissiveType::Common, Status::New);
        assert_eq!(common_new[0].id, ACTION_OPEN);
        assert_eq!(common_new[1].id, ACTION_FORWARD);
        assert_eq!(common_new[2].id, ACTION_COMPLETE);
        for m in [
            MissiveType::Common,
            MissiveType::HandoffToImplement,
            MissiveType::AskQuestions,
            MissiveType::AckQuestions,
        ] {
            for s in [
                Status::New,
                Status::Processing,
                Status::PhaseDone,
                Status::Done,
            ] {
                assert!(
                    missive_actions(m, s)
                        .iter()
                        .all(|d| d.execution == ExecutedBy::View && d.checked.is_none()),
                    "{m} / {s} 描述符必须 view-executed"
                );
            }
        }
        // 无附加动作的行共享同一份 Arc（零分配锚）。
        assert!(
            std::ptr::eq(
                Arc::as_ptr(&missive_actions(MissiveType::AskQuestions, Status::New)),
                Arc::as_ptr(&missive_actions(MissiveType::Common, Status::Processing))
            ),
            "无附加动作行共享打开描述符"
        );
        assert!(
            std::ptr::eq(
                Arc::as_ptr(&missive_actions(MissiveType::Common, Status::New)),
                Arc::as_ptr(&missive_actions(MissiveType::Common, Status::New))
            ),
            "common-new 行共享同一份描述符"
        );
    }
}
