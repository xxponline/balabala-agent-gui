//! 消息契约（design D3）：typed 消息载荷——GUI 与 `AgentService` actor
//! 之间唯一的共享词汇。change agent-sessions-kameo-migration：kameo
//! `Message<M>` 由接收方 actor 实现（handler/Reply 同处 `service`）。
//! 除跨域共享件（会话投影，change workspace-kameo-migration D7 迁
//! `shared-vocab`，下方 re-export 保路径）外，全部类型宿主同二进制
//! （非 dylib 边界，不进 `shared-vocab`）。

use kameo::actor::ActorRef;
use pi_shell_rs::gpui_agent::actor::RpcActor;
use pi_shell_rs::rpc::client::CommandSender;
use serde::{Deserialize, Serialize};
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
//
// 七件跨域共享词汇迁 `shared-vocab`（change workspace-kameo-migration
// D7，ActionDesc 先例）：workspace 域 VM 双订阅/清场消费它们，共享类型
// 不住单一服务。原路径 re-export，全仓既有 use 零改写。
pub use app_core::vocab::{SessionId, SessionInfo, SessionLocation, SessionStatus, SessionView};
// change add-agent-templates D1: 模板模型词汇经契约面再导出（与既有
// `LaunchTrust` 同址直觉）。
pub use app_core::contract::agent::{AgentTemplate, LaunchRecipe, TemplateId, TemplateKind, ToolSwitches};

// ---------- 控制（GUI → 服务，typed ask，D3） ----------
//
// change agent-sessions-kameo-migration：控制消息 [`Select`]/[`Create`]/
// [`Close`]/[`Attach`] 直载字段；回执 = handler 返回 `ControlResult<_>`。

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct SelectOk;
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct CloseOk;
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct QuitOk;
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct CreateOk(pub SessionId);

/// 控制失败载荷（spec delta: notice 点名失败操作的文案来源）。
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ControlErr(pub String);

/// 控制回执：`Result<Ok, ControlErr>`（typed ask 的 handler 返回面）。
pub type ControlResult<T> = Result<T, ControlErr>;

/// 控制操作类别（change agent-sessions-kameo-migration D3：控制面词汇
/// 归服务域）。
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum CtrlOp {
    Select,
    Create,
    Close,
    /// 退出进程留行（change `activity-badge-and-quit-intent` design D5）：
    /// 成功回执**不含** Select → 不触发切台。
    Quit,
    Attach,
}

// ---------- 观察/订阅（服务 → GUI） ----------

/// 投影推口（change agent-sessions-kameo-migration D5）：closure 形态 ——
/// shell 装配期注册，**中立不点名任何 VM 类型**（P1：各 VM 各自订源，
/// 不经第三方 VM 转手；依赖方向由 closure 捕获点在壳层解决）。
pub type SessionsPush = Arc<dyn Fn(SessionView) + Send + Sync>;

// ---------- typed 通路（change agent-sessions-kameo-migration D3/D4/D5）----------
//
// kameo 0.22 的 `Message<M>` 由**接收方 actor** 实现（handler + Reply 同处
// 定义）—— 实现落 [`crate::service`]；本模块只留载荷。控制面回执 =
// handler 返回 `ControlResult<_>`（嵌入式回执，corr 台账蒸发）。

/// 订阅投影（tell；注册即推当前快照 —— 冷启动零回程，替代旧 watch 信封）。
pub struct Watch {
    pub deliver: SessionsPush,
}

/// 状态轮询自投（25ms 节奏原样保留，D4：自寻址信封 → typed 自投）。
pub struct StatusTick;

/// 切换 active（ask → `ControlResult<SelectOk>`）。
pub struct Select(pub SessionId);

/// 创建会话（ask → `ControlResult<CreateOk>`；名额/命名在服务侧，D8；
/// `template_id` = 模板引用（change `add-agent-templates` D4：服务在
/// actor 信箱内解析模板并构建启动配方；未知/已删模板 → Err）；
/// `location` = 会话归属位置，change `iterate-handoff-forward-dialog` D1：
/// `location.working_dir` 与 `root` 同值，归属 project/worktree/solution
/// 由拥有工作区树的调用方在创建时确定，服务只负责保存与投影）。
pub struct Create {
    pub root: PathBuf,
    pub template_id: TemplateId,
    pub location: SessionLocation,
}

// ---------- 模板查询 / 绑定 / CRUD（change add-agent-templates D2/D3/D6） ----------

/// 模板只读视图（Default 带 `read_only = true`）。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct TemplateView {
    pub id: TemplateId,
    pub name: String,
    pub kind: TemplateKind,
    pub system_prompt: String,
    pub tools: ToolSwitches,
    pub trusted: bool,
    pub read_only: bool,
}

impl TemplateView {
    pub fn from_template(t: &AgentTemplate, read_only: bool) -> Self {
        Self {
            id: t.id,
            name: t.name.clone(),
            kind: t.kind,
            system_prompt: t.system_prompt.clone(),
            tools: t.tools,
            trusted: t.trusted,
            read_only,
        }
    }
}

/// 模板列表快照（服务推口载荷；Default 居首，自定义按存储序）。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct TemplatesSnapshot {
    pub templates: Arc<[TemplateView]>,
}

impl Default for TemplatesSnapshot {
    fn default() -> Self {
        Self {
            templates: Arc::from(vec![TemplateView::from_template(
                &crate::template::default_template(),
                true,
            )]),
        }
    }
}

/// 模板列表推口（WatchTemplates 注册即推当前快照）。
pub type TemplatesPush = Arc<dyn Fn(TemplatesSnapshot) + Send + Sync>;

/// 查询模板列表（ask → `TemplatesSnapshot`）。
pub struct QueryTemplates;

/// 订阅模板列表（tell；注册即推当前快照）。
pub struct WatchTemplates {
    pub deliver: TemplatesPush,
}

/// 绑定工作区目录（ask → `ControlResult<()>`；加载该目录模板并推快照）。
pub struct BindWorkspace(pub PathBuf);

/// 模板保存请求（`id = None` 创建，`Some` 更新并保留 id）。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct TemplateDraft {
    pub id: Option<TemplateId>,
    pub name: String,
    pub kind: TemplateKind,
    pub system_prompt: String,
    pub tools: ToolSwitches,
    pub trusted: bool,
}

impl TemplateDraft {
    pub fn new(
        name: impl Into<String>,
        kind: TemplateKind,
        system_prompt: impl Into<String>,
        tools: ToolSwitches,
        trusted: bool,
    ) -> Self {
        Self {
            id: None,
            name: name.into(),
            kind,
            system_prompt: system_prompt.into(),
            tools,
            trusted,
        }
    }

    pub fn with_id(mut self, id: Option<TemplateId>) -> Self {
        self.id = id;
        self
    }
}

/// 保存模板（ask → `ControlResult<TemplateView>`）。
pub struct SaveTemplate(pub TemplateDraft);

/// 删除自定义模板（ask → `ControlResult<()>`）。
pub struct DeleteTemplate(pub TemplateId);

/// 关闭会话（ask → `ControlResult<CloseOk>`；清场 typed 化 D6 的载具）。
pub struct Close(pub SessionId);

/// 退出会话进程、**保留注册表行**（ask → `ControlResult<QuitOk>`）。
///
/// change `activity-badge-and-quit-intent` design D5 的动词分野：
/// `Close` = 退进程 + 摘行；`Quit` = 只退进程——不动 registry / active /
/// 配对表，退出经 liveness 链下一拍转 `exited`（红点留行，与 `/exit`
/// 自退同下游）。宿主退出意图（`/quit` 等）的执行体。
pub struct Quit(pub SessionId);

/// 会话 idle 查询（ask → `Option<bool>`；`None` = **不可答**）。
///
/// 关闭前判定是否需征求中断同意（change `graceful-session-close`
/// design D5）。它是**读**不是控制操作：失败/超时一律折 `None`，
/// **不得**走 `CtrlOutcome`/notice（否则误触 `Session control
/// failure feedback` 红条）。
pub struct IsIdle(pub SessionId);

// ---------- 会话查询（change add-handoff-to-implement design D4） ----------

/// 会话查询过滤：形态可携带、**当前只消费 project + idle**（后续维度
/// 零破坏地加进来）。两个条件都是「重建比较」：project 比会话记录的
/// 归属 project（change `iterate-handoff-forward-dialog` D1：不再需要调用
/// 方传 worktree 路径，worktree 会话创建时就记属主 project）、idle 比
/// `Running && !busy`。
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
pub struct AgentFilter {
    /// project 节点 id（`project://<path>`）；`None` = 不按 project 过滤。
    pub project: Option<String>,
    /// idle 位：`Some(true)` = 只要 idle、`Some(false)` = 只要非 idle；
    /// `None` = 不过滤。
    pub idle: Option<bool>,
}

/// 查询会话（typed ask → `Vec<AgentInfo>`；registry **直答**：读内存行，
/// 零 RPC 零探针，读不扰动 —— spec: The query is read-only）。
pub struct QueryAgents(pub AgentFilter);

/// 查询载荷：复合标识（与书信 `from.id` **同串** —— 选中即可注入）+
/// 展示名（转发选择栏按它列出）。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct AgentInfo {
    /// 复合身份（`composite_id(root, name)`；路由/outbox 词汇）。
    pub id: String,
    /// 展示名（`SessionInfo::name`）。
    pub name: String,
}

/// attach 配对登记（ask → `ControlResult<AttachOk>`）。
pub struct Attach(pub AttachReq);

// ---------- attach 配对（embed-gpui-agent-terminal task 2.3, design D4） ----------

/// attach 请求：GUI 登记组件侧身份（控制面，typed ask）。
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

impl AttachOk {
    /// 从 core 的 [`app_core::contract::agent::SessionAttach`]（不透明句柄）
    /// 还原 typed 三件；类型不符 → `None`（视为不可 attach）。
    pub fn from_session_attach(
        att: app_core::contract::agent::SessionAttach,
    ) -> Option<AttachOk> {
        let rpc_actor = att
            .rpc_actor
            .downcast::<ActorRef<RpcActor>>()
            .ok()
            .map(|a| (*a).clone())?;
        let commander = att
            .commander
            .downcast::<CommandSender>()
            .ok()
            .map(|c| (*c).clone())?;
        Some(AttachOk {
            rpc_actor,
            commander,
            probe: att.probe,
        })
    }
}

// ---------- dialog 回执通路（change add-dialog-module task 4.2） ----------

/// agent 侧统一消息臂（design D1 形态 1）：回执由 DialogVM 经回执口
/// `tell` 回**本 actor 的 mailbox** —— [`AgentMsg::DialogFb`] 就是
/// `DialogClient::new(vm, me, AgentMsg::DialogFb)` 里的消息构造器
/// `wrap: fn(Feedback) -> AgentMsg`。
///
/// 同臂携带发起入口 [`AgentMsg::BeginCloseConfirm`]（示例落点：GUI 侧
/// 关闭确认仍走原生 `host::dialogs`，本 change 不迁移既有路径）与
/// [`AgentMsg::BeginRename`]（change `add-agent-rename`：会话重命名输入框）。
pub enum AgentMsg {
    /// dialog 回执（脚手架 `received` 对账后执行业务）。
    DialogFb(dialog_subsystem::contract::Feedback),
    /// 发起「关闭会话」确认框（首个使用方示例落点）。
    BeginCloseConfirm(SessionId),
    /// 发起「重命名会话」输入框（change `add-agent-rename` D3：预填当前
    /// 有效展示名，回执经 [`AgentMsg::DialogFb`] 对账）。
    BeginRename(SessionId),
    /// 发起模板选择框（change `add-agent-templates` D4：单入口 `agent.create`
    /// 激活后由服务开 Select 框；确认后经 [`AgentMsg::DialogFb`] 建会话）。
    BeginCreate(SessionLocation),
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn template_contract_payloads_round_trip_and_error_payload_shape() {
        let mut tools = ToolSwitches::default();
        tools.read = true;
        tools.ask_user = true;
        let draft = TemplateDraft::new("Reader", TemplateKind::Reviewer, "prompt", tools, true);
        let value = serde_json::to_value(&draft).expect("serialize draft");
        assert_eq!(value["id"], serde_json::Value::Null, "id: None 形态");
        assert_eq!(value["name"], "Reader");
        assert_eq!(value["kind"], "reviewer");
        assert_eq!(value["tools"]["read"], true);
        assert_eq!(value["tools"]["ask_user"], true);
        let back: TemplateDraft = serde_json::from_value(value).expect("draft roundtrip");
        assert_eq!(back, draft);

        let mut t = crate::template::default_template();
        t.id = TemplateId(3);
        t.name = "Reader".into();
        let view = TemplateView::from_template(&t, false);
        let snap = TemplatesSnapshot {
            templates: vec![view].into(),
        };
        let text = serde_json::to_string(&snap).expect("snapshot");
        let back: TemplatesSnapshot = serde_json::from_str(&text).expect("snapshot back");
        assert_eq!(back, snap);
        assert_eq!(back.templates[0].id, TemplateId(3));
        assert!(!back.templates[0].read_only);

        let default = TemplatesSnapshot::default();
        assert_eq!(default.templates.len(), 1);
        assert!(default.templates[0].read_only);
        assert_eq!(default.templates[0].id, TemplateId::DEFAULT);

        let err = ControlErr("no workspace bound".to_string());
        assert_eq!(err.0, "no workspace bound");
        let res: ControlResult<()> = Err(err.clone());
        assert_eq!(res, Err(err));
    }
}
