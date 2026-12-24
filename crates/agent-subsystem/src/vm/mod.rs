//! sessions 域 view-model actor（change agent-sessions-kameo-migration
//! D1/D3/D8；asset/workspace 模板同款）。
//!
//! ## 三态出口（asset D5 模板）
//! - **快照**：版本化 `Arc<SessionsSnapshot>` + 单调版本号，arc-swap 原子
//!   换；读者无锁，render 不阻塞。
//! - **命令**：一切非只读意图入信箱（try-send fail-fast），单写者处理。
//! - **效果**：`VmEffect` 队列（主线程 watcher 取件）——失败通知，actor
//!   不持 gpui 句柄。
//!
//! ## 命令与回执（D3）
//! GUI 命令 → 本 VM → ask [`AgentService`] → `CtrlOutcome` 自投落态
//! （嵌入式回执，配对结构上成立）；挂载状态（`pending_attach_submit`/
//! `attached`）是**真值状态**；投影掉行由 [`VmProjection`] 落地臂承接。

use std::path::PathBuf;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use app_core::kameo::actor::{Actor, ActorRef, Spawn};
use app_core::kameo::error::{Infallible, SendError};
use app_core::kameo::mailbox;
use app_core::kameo::message::{Context, Message};
use arc_swap::ArcSwapOption;
use indexmap::{IndexMap, IndexSet};

use crate::contract::{
    AgentFilter, AgentInfo, AgentMsg, Attach, AttachOk, AttachReq, BindWorkspace, Close, Create,
    CreateOk, CtrlOp, DeleteTemplate, IsIdle, QueryAgents, QueryTemplates, Quit, SaveTemplate,
    Select, SessionId, SessionLocation, SessionView, TemplateDraft, TemplateId, TemplatesSnapshot,
};
use crate::pairing::TerminalSink;
use crate::service::AgentService;
use crate::session::IDLE_TIMEOUT;

/// actor 信箱容量（asset `VM_MAILBOX_BOUND` 同款：容量即失败边界）。
pub const VM_MAILBOX_BOUND: usize = 64;
/// 控制 ask 死线（对齐旧 `route: request timed out` 语义，workspace
/// `OP_TIMEOUT` 同款）。
pub const OP_TIMEOUT: Duration = Duration::from_secs(5);

/// 关闭链 ask **专用**上界（change `graceful-session-close` design D3）。
///
/// 必须 **严格大于** `session::QUIT_TIMEOUT`（5s）：两者同大时 quit 顶满，
/// 本 ask 会先判 `route: request timed out` 发出**假失败红条** —— 而 close
/// 其实已生效（spec: Session control failure feedback 的"before taking
/// effect"不成立）。其余控制 ask 仍用 [`OP_TIMEOUT`]。
pub const CLOSE_TIMEOUT: Duration = Duration::from_secs(8);

// ---- 效果消息（VM → 主线程 watcher）----

pub use app_core::contract::agent::Effect as VmEffect;

// ---- 版本化快照（无锁读面）----

/// 已发布快照：投影镜像 + 挂载真值 + 成功/焦点在途的**唯一读面**
/// （字段名与旧 `SessionsVM` 逐字保形 —— 读点机械换载体，断言零改写）。
#[derive(Default)]
pub struct SessionsSnapshot {
    /// 发布版本（wake 第一道门比对键; 未发布 = 0）。
    pub version: u64,
    /// `sessions_changed` 投影镜像（workspace-overview/active 渲染源）。
    pub sessions_view: Option<SessionView>,
    /// create 成功、待提交 attach 的会话集（对齐臂可重入, 丢拍不自消）。
    pub pending_attach_submit: IndexSet<SessionId>,
    /// attach 回执状态表: session -> AttachOk（"该挂"的成员集; 组件建成
    /// 经 `finish_mount` 销账, 不再由消费方 `take` 决定）。
    pub attached: IndexMap<SessionId, AttachOk>,
    /// 控制成功回执（app 据此切 console tab —— 成功才切，spec delta）。
    pub successes: Vec<CtrlOp>,
    /// Select 的在途目标 (D10 一步焦点竞态钉; 判决侧状态, 焦点执行归 surface)。
    pub pending_select: Option<SessionId>,
    /// 关闭前 idle 查询回执（`Some((id, idle))` 待消费；`idle = None` =
    /// 不可答 → **保守弹框**）。独立于 `successes` —— 查询是读不是控制操作，
    /// 失败不得触发 `Session control failure feedback`（design D1）。
    pub idle_for_close: Option<(SessionId, Option<bool>)>,
    /// 模板列表镜像（change `add-agent-templates` D6：服务推快照 → 面板读）。
    pub templates: Option<TemplatesSnapshot>,
}

/// 单域 actor 通路计数（fail-fast 即败 + ask 截止命中；metrics 采样源）。
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct SessionsCounters {
    pub op_sends: usize,
    /// close（GUI）+ close_silent（清场）命令口投递计数。
    pub close_sends: usize,
    pub failed_sends: usize,
    pub ask_timeouts: usize,
}

// ---- 入站命令（GUI/shell → VM；tell 由 try_send 同步判定受理）----

/// 投影落地（agent PushPort 直订入口；含旧 `note_live` 的收缩语义）。
#[derive(Clone)]
pub struct VmProjection(pub SessionView);
/// 切换 active（VM 内 ask 服务）。
#[derive(Clone)]
pub struct VmSelect(pub SessionId);
/// 创建会话（change `add-agent-templates` D4：携带模板 id，服务解析配方）。
#[derive(Clone)]
pub struct VmCreate {
    pub root: PathBuf,
    pub template_id: crate::contract::TemplateId,
    /// 会话归属位置（change `iterate-handoff-forward-dialog` 1.3）。
    pub location: SessionLocation,
}
/// 发起模板选择框（change `add-agent-templates` D4：单入口 `agent.create`
/// 后由服务开框；确认后服务直接建会话）。
#[derive(Clone)]
pub struct VmBeginCreate(pub SessionLocation);
/// 绑定工作区目录（加载 `.balabala.agent.json` 并推模板快照）。
#[derive(Clone)]
pub struct VmBindWorkspace(pub PathBuf);
/// 保存模板（服务端校验/落盘；失败经效果队列 notice）。
#[derive(Clone)]
pub struct VmSaveTemplate(pub TemplateDraft);
/// 删除自定义模板。
#[derive(Clone)]
pub struct VmDeleteTemplate(pub TemplateId);
/// 查询模板列表（显式 ask 读口）。
#[derive(Clone)]
pub struct VmQueryTemplates;
/// 模板快照推送落地（服务推口直订入口）。
#[derive(Clone)]
pub struct VmTemplates(pub TemplatesSnapshot);

/// 关闭会话。`silent` = B2 清场语义（失败只落日志 —— 旧 fire-and-forget
/// 直发的等价, 不得新增 notice）。
#[derive(Clone)]
pub struct VmClose {
    pub id: SessionId,
    pub silent: bool,
}
/// 退出会话进程、保留行（change `activity-badge-and-quit-intent` design D5：
/// 与 [`VmClose`] 的分野——不摘行，退出经 liveness 链转 `exited`）。
#[derive(Clone)]
pub struct VmQuit {
    pub id: SessionId,
}
/// 发起会话重命名弹框（change `add-agent-rename` D3/D4）：经本域 tell 转
/// `AgentMsg::BeginRename` —— tell 即可，回执由 dialog 走服务侧 `DialogFb`。
#[derive(Clone)]
pub struct VmRename {
    pub id: SessionId,
}
/// 查询会话是否 idle（关闭前判定是否需征求中断同意；design D5）。
/// 回执经 [`VmIdleForClose`] 自投落态，消费方 `take_idle_for_close` 拉取。
#[derive(Clone)]
pub struct VmIdle {
    pub id: SessionId,
}
/// attach 配对登记（sink 强引用由壳侧 `sinks` 表持有, S2 RAII 同旧）。
#[derive(Clone)]
pub struct VmAttach {
    pub id: SessionId,
    pub sink: ActorRef<TerminalSink>,
}
/// 会话查询（change add-handoff-to-implement design D4：`QueryAgents`
/// typed ask 经域 actor 转问服务 —— registry 直答、零探针、读不扰动）。
#[derive(Clone)]
pub struct VmQueryAgents(pub AgentFilter);
/// 服务句柄换绑（实例重建路径; 同 id 幂等 no-op）。
#[derive(Clone)]
pub struct VmSetAgent(pub Option<ActorRef<AgentService>>);
/// 组件建成销账（挂载确认）。
#[derive(Clone)]
pub struct VmFinishMount(pub SessionId);

// ---- ask（破坏性读：泵拍同步取件, 旧 `mem::take`/`drain` 语义保真）----

/// 取走待 attach 提交集（幂等: 取出即离集, 二次取空）。
#[derive(Clone)]
pub struct VmDrainSubmit;
/// 取走控制成功回执（读到即清, 期间新到的留给下一拍）。
#[derive(Clone)]
pub struct VmDrainSuccesses;
/// 取走 Select 在途目标（成功回执后消费）。
#[derive(Clone)]
pub struct VmTakeSelect;

// ---- actor 自投（ask 回执落地）----

/// 控制 ask 结果（spawn 任务回投；配对 = 结构自带 id，corr 台账蒸发 D3）。
#[derive(Clone)]
pub struct CtrlOutcome {
    pub op: CtrlOp,
    pub outcome: Result<Outcome, String>,
    /// B2 清场 close 的静默位（失败只留痕, 不进 notice）。
    pub silent: bool,
}

/// 成功载荷（按 op 分派落态）。
#[derive(Clone, Debug)]
pub enum Outcome {
    Select,
    Create(SessionId),
    Close,
    /// 退出进程留行（design D5 分野）。
    Quit,
    Attach {
        id: SessionId,
        ok: AttachOk,
    },
}

/// idle 查询回执（spawn 任务自投；**独立于 [`CtrlOutcome`]** —— 查询失败
/// 不得产生红条，design D1）。
#[derive(Clone)]
pub struct VmIdleForClose {
    pub id: SessionId,
    pub idle: Option<bool>,
}

/// 取走 idle 查询回执（读到即清，二次取空）。
#[derive(Clone)]
pub struct VmTakeIdleForClose;

// ---- actor 状态 ----

/// 共享出口载体（字段私有 —— 只经 handle/actor 面取用）。
#[derive(Default)]
pub struct Shared {
    published: ArcSwapOption<SessionsSnapshot>,
    effects: Mutex<Vec<VmEffect>>,
    c_op: AtomicUsize,
    /// close 命令口投递计数（清场"恰一条/会话"钉的观测面 —— 与全命令
    /// `op_sends` 分列, 避免 attach/select 计入）。
    c_close: AtomicUsize,
    c_failed: AtomicUsize,
    c_timeout: AtomicUsize,
}

impl Shared {
    fn notice(&self, action: Option<String>, text: String) {
        self.effects
            .lock()
            .expect("sessions effects poisoned")
            .push(VmEffect::Notice(action, text.clone()));
        // 冒烟可复制: 同步落日志 (asset Shared::notice 同款)
        app_core::log::info!("[notice] {text}");
    }
    fn counters(&self) -> SessionsCounters {
        SessionsCounters {
            op_sends: self.c_op.load(Ordering::Relaxed),
            close_sends: self.c_close.load(Ordering::Relaxed),
            failed_sends: self.c_failed.load(Ordering::Relaxed),
            ask_timeouts: self.c_timeout.load(Ordering::Relaxed),
        }
    }
}

/// sessions 域 view-model actor（信箱顺序执行流 = 唯一写者）。
pub struct SessionsVM {
    /// 服务 actor 句柄（装配期注入; 实例重建经 [`VmSetAgent`] 换新）。
    agent: Option<ActorRef<AgentService>>,
    /// 自身引用（ask 结果回投; on_start 注入）。
    me: ActorRef<Self>,
    /// 出口载体。
    shared: Arc<Shared>,
    /// 状态真值（发布时克隆进快照）。
    state: SessionsSnapshot,
    /// 发布版本（单调, 本执行流私有）。
    version: u64,
    /// 已公告的会话 id（change add-agent-templates D4：选择框在服务侧建会话
    /// 不经 CtrlOutcome，投影首次出现即视为新会话 → 入待挂集 + Create 回执）。
    seen_sessions: IndexSet<SessionId>,
    /// 已绑定工作区目录（同路径重复 bind 去重 —— 50ms 泵拍不反复重载）。
    bound_workspace: Option<PathBuf>,
}

impl SessionsVM {
    /// 发布新版本快照（唯一出口：内容变化才 bump —— 合并语义由 watcher
    /// 的版本比对兑现）。
    fn publish(&mut self) {
        self.version += 1;
        let snap = SessionsSnapshot {
            version: self.version,
            sessions_view: self.state.sessions_view.clone(),
            pending_attach_submit: self.state.pending_attach_submit.clone(),
            attached: self.state.attached.clone(),
            successes: self.state.successes.clone(),
            pending_select: self.state.pending_select,
            idle_for_close: self.state.idle_for_close,
            templates: self.state.templates.clone(),
        };
        self.shared.published.store(Some(Arc::new(snap)));
    }

    fn touch(&mut self) {
        self.publish();
    }
}

// ---- 自己的 runtime（asset `vm_runtime` 同款）----

/// VM actor 落在专用单 worker runtime 上；spawn 调用方无 tokio 上下文时
/// `enter` 兜底。
pub(crate) fn vm_runtime() -> &'static app_core::tokio::runtime::Runtime {
    static RT: std::sync::OnceLock<app_core::tokio::runtime::Runtime> = std::sync::OnceLock::new();
    RT.get_or_init(|| {
        app_core::tokio::runtime::Builder::new_multi_thread()
            .worker_threads(1)
            .enable_all()
            .thread_name("sessions-vm")
            .build()
            .expect("sessions-vm runtime")
    })
}

impl Actor for SessionsVM {
    type Args = (Option<ActorRef<AgentService>>, Arc<Shared>);
    type Error = Infallible;

    async fn on_start(
        (agent, shared): Self::Args,
        me: ActorRef<Self>,
    ) -> Result<Self, Self::Error> {
        let mut vm = Self {
            agent,
            me,
            shared,
            state: SessionsSnapshot::default(),
            version: 0,
            seen_sessions: IndexSet::new(),
            bound_workspace: None,
        };
        // 首版快照即刻可读（读者不等第一帧）
        vm.publish();
        Ok(vm)
    }
}

// ---- 入站消息处理 ----

impl Message<VmProjection> for SessionsVM {
    type Reply = ();
    async fn handle(
        &mut self,
        msg: VmProjection,
        _ctx: &mut Context<Self, Self::Reply>,
    ) -> Self::Reply {
        let view = msg.0;
        // 投影对齐清场 (D7 摘臂的 VM 半边): 不在 live 的会话从提交/待挂
        // 两集摘除 (壳侧 components/sinks 的 retain 是同判据的另一半) ——
        // 旧 app 每拍 `note_live` 的等价折进落地臂。
        let live: Vec<SessionId> = view.sessions.iter().map(|s| s.id).collect();
        // 首次在投影出现的新会话 = 服务侧创建完成（含选择框确认路径）：
        // 入待挂集并记一次 Create 成功回执（切 console）。
        for id in &live {
            if self.seen_sessions.insert(*id) {
                self.state.pending_attach_submit.insert(*id);
                self.state.successes.push(CtrlOp::Create);
            }
        }
        self.state
            .pending_attach_submit
            .retain(|id| live.contains(id));
        self.state.attached.retain(|id, _| live.contains(id));
        self.state.sessions_view = Some(view);
        self.touch();
    }
}

impl Message<VmSelect> for SessionsVM {
    type Reply = ();
    async fn handle(
        &mut self,
        msg: VmSelect,
        _ctx: &mut Context<Self, Self::Reply>,
    ) -> Self::Reply {
        let Some(agent) = self.agent.clone() else {
            self.shared.notice(
                None,
                "切换会话失败: route: target not available".to_string(),
            );
            return;
        };
        // D10 一步焦点: 目标在命令受理时点钉住 (回执与投影两通道无序,
        // 按镜像取目标会把焦点落给上一个会话 —— embed_switch 钉的竞态)。
        self.state.pending_select = Some(msg.0);
        self.touch();
        let me = self.me.clone();
        let fut = async move {
            let result = app_core::tokio::time::timeout(OP_TIMEOUT, agent.ask(Select(msg.0))).await;
            let outcome = match result {
                Ok(Ok(_)) => Ok(Outcome::Select),
                Ok(Err(SendError::HandlerError(e))) => Err(e.0),
                Ok(Err(_)) => Err("route: target not available".to_string()),
                Err(_) => Err("route: request timed out".to_string()),
            };
            let _ = me
                .tell(CtrlOutcome {
                    op: CtrlOp::Select,
                    outcome,
                    silent: false,
                })
                .try_send();
        };
        let _guard = vm_runtime().enter();
        app_core::tokio::spawn(fut);
    }
}

impl Message<VmCreate> for SessionsVM {
    type Reply = ();
    async fn handle(
        &mut self,
        msg: VmCreate,
        _ctx: &mut Context<Self, Self::Reply>,
    ) -> Self::Reply {
        let Some(agent) = self.agent.clone() else {
            self.shared.notice(
                None,
                "创建会话失败: route: target not available".to_string(),
            );
            return;
        };
        let me = self.me.clone();
        let root = msg.root;
        let template_id = msg.template_id;
        let location = msg.location;
        let fut = async move {
            let result = app_core::tokio::time::timeout(
                OP_TIMEOUT,
                agent.ask(Create {
                    root,
                    template_id,
                    location,
                }),
            )
            .await;
            let outcome = match result {
                Ok(Ok(CreateOk(id))) => Ok(Outcome::Create(id)),
                Ok(Err(SendError::HandlerError(e))) => Err(e.0),
                Ok(Err(_)) => Err("route: target not available".to_string()),
                Err(_) => Err("route: request timed out".to_string()),
            };
            let _ = me
                .tell(CtrlOutcome {
                    op: CtrlOp::Create,
                    outcome,
                    silent: false,
                })
                .try_send();
        };
        let _guard = vm_runtime().enter();
        app_core::tokio::spawn(fut);
    }
}

impl Message<VmClose> for SessionsVM {
    type Reply = ();
    async fn handle(&mut self, msg: VmClose, _ctx: &mut Context<Self, Self::Reply>) -> Self::Reply {
        let silent = msg.silent;
        let Some(agent) = self.agent.clone() else {
            if silent {
                app_core::log::warn!("清场 close 丢弃 (agent 缺位): {}", msg.id.0);
            } else {
                self.shared.notice(
                    None,
                    "关闭会话失败: route: target not available".to_string(),
                );
            }
            return;
        };
        let me = self.me.clone();
        let id = msg.id;
        let fut = async move {
            let result = app_core::tokio::time::timeout(CLOSE_TIMEOUT, agent.ask(Close(id))).await;
            let outcome = match result {
                Ok(Ok(_)) => Ok(Outcome::Close),
                Ok(Err(SendError::HandlerError(e))) => Err(e.0),
                Ok(Err(_)) => Err("route: target not available".to_string()),
                Err(_) => Err("route: request timed out".to_string()),
            };
            let _ = me
                .tell(CtrlOutcome {
                    op: CtrlOp::Close,
                    outcome,
                    silent,
                })
                .try_send();
        };
        let _guard = vm_runtime().enter();
        app_core::tokio::spawn(fut);
    }
}

impl Message<VmQuit> for SessionsVM {
    type Reply = ();
    async fn handle(&mut self, msg: VmQuit, _ctx: &mut Context<Self, Self::Reply>) -> Self::Reply {
        let Some(agent) = self.agent.clone() else {
            self.shared.notice(
                None,
                "退出会话失败: route: target not available".to_string(),
            );
            return;
        };
        let me = self.me.clone();
        let id = msg.id;
        let fut = async move {
            // ask 上界：服务侧 io.quit 自持 QUIT_TIMEOUT(5s) + 开销 →
            // 与 close 同用 CLOSE_TIMEOUT(8s) 包裹。
            let result = app_core::tokio::time::timeout(CLOSE_TIMEOUT, agent.ask(Quit(id))).await;
            let outcome = match result {
                Ok(Ok(_)) => Ok(Outcome::Quit),
                Ok(Err(SendError::HandlerError(e))) => Err(e.0),
                Ok(Err(_)) => Err("route: target not available".to_string()),
                Err(_) => Err("route: request timed out".to_string()),
            };
            let _ = me
                .tell(CtrlOutcome {
                    op: CtrlOp::Quit,
                    outcome,
                    silent: false,
                })
                .try_send();
        };
        let _guard = vm_runtime().enter();
        app_core::tokio::spawn(fut);
    }
}

impl Message<VmRename> for SessionsVM {
    type Reply = ();
    async fn handle(
        &mut self,
        msg: VmRename,
        _ctx: &mut Context<Self, Self::Reply>,
    ) -> Self::Reply {
        let Some(agent) = self.agent.clone() else {
            app_core::log::warn!("重命名发起失败: agent 服务未装配");
            return;
        };
        if let Err(err) = agent.tell(AgentMsg::BeginRename(msg.id)).try_send() {
            app_core::log::warn!("重命名发起失败: 服务信箱不可达: {err}");
        }
    }
}

impl Message<VmBeginCreate> for SessionsVM {
    type Reply = ();
    async fn handle(
        &mut self,
        msg: VmBeginCreate,
        _ctx: &mut Context<Self, Self::Reply>,
    ) -> Self::Reply {
        let Some(agent) = self.agent.clone() else {
            self.shared.notice(
                None,
                "创建会话失败: route: target not available".to_string(),
            );
            return;
        };
        if let Err(err) = agent.tell(AgentMsg::BeginCreate(msg.0)).try_send() {
            app_core::log::warn!("模板选择框发起失败: {err}");
            self.shared.notice(
                None,
                "创建会话失败: route: target not available".to_string(),
            );
        }
    }
}

impl Message<VmBindWorkspace> for SessionsVM {
    type Reply = ();
    async fn handle(
        &mut self,
        msg: VmBindWorkspace,
        _ctx: &mut Context<Self, Self::Reply>,
    ) -> Self::Reply {
        if self.bound_workspace.as_ref() == Some(&msg.0) {
            return;
        }
        let Some(agent) = self.agent.clone() else {
            return;
        };
        self.bound_workspace = Some(msg.0.clone());
        let dir = msg.0;
        // inline await：绑定先于后续模板保存/删除消息完成（单写者顺序）。
        let result =
            app_core::tokio::time::timeout(OP_TIMEOUT, agent.ask(BindWorkspace(dir))).await;
        match result {
            Ok(Ok(())) => {}
            Ok(Err(SendError::HandlerError(e))) => {
                app_core::log::warn!("绑定模板工作区失败: {}", e.0);
            }
            Ok(Err(_)) | Err(_) => {
                app_core::log::warn!("绑定模板工作区失败: agent unreachable");
            }
        }
    }
}

impl Message<VmSaveTemplate> for SessionsVM {
    type Reply = ();
    async fn handle(
        &mut self,
        msg: VmSaveTemplate,
        _ctx: &mut Context<Self, Self::Reply>,
    ) -> Self::Reply {
        let Some(agent) = self.agent.clone() else {
            self.shared
                .notice(None, "保存模板失败: agent service unavailable".to_string());
            return;
        };
        let me = self.me.clone();
        let draft = msg.0;
        let fut = async move {
            let result =
                app_core::tokio::time::timeout(OP_TIMEOUT, agent.ask(SaveTemplate(draft))).await;
            let outcome = match result {
                Ok(Ok(_)) => Ok(()),
                Ok(Err(SendError::HandlerError(e))) => Err(e.0),
                Ok(Err(_)) => Err("route: target not available".to_string()),
                Err(_) => Err("route: request timed out".to_string()),
            };
            if let Err(e) = outcome {
                let _ = me
                    .tell(VmTemplateErr {
                        op: "保存模板失败",
                        err: e,
                    })
                    .try_send();
            }
        };
        let _guard = vm_runtime().enter();
        app_core::tokio::spawn(fut);
    }
}

impl Message<VmDeleteTemplate> for SessionsVM {
    type Reply = ();
    async fn handle(
        &mut self,
        msg: VmDeleteTemplate,
        _ctx: &mut Context<Self, Self::Reply>,
    ) -> Self::Reply {
        let Some(agent) = self.agent.clone() else {
            self.shared
                .notice(None, "删除模板失败: agent service unavailable".to_string());
            return;
        };
        let me = self.me.clone();
        let id = msg.0;
        let fut = async move {
            let result =
                app_core::tokio::time::timeout(OP_TIMEOUT, agent.ask(DeleteTemplate(id))).await;
            let outcome = match result {
                Ok(Ok(())) => Ok(()),
                Ok(Err(SendError::HandlerError(e))) => Err(e.0),
                Ok(Err(_)) => Err("route: target not available".to_string()),
                Err(_) => Err("route: request timed out".to_string()),
            };
            if let Err(e) = outcome {
                let _ = me
                    .tell(VmTemplateErr {
                        op: "删除模板失败",
                        err: e,
                    })
                    .try_send();
            }
        };
        let _guard = vm_runtime().enter();
        app_core::tokio::spawn(fut);
    }
}

struct VmTemplateErr {
    op: &'static str,
    err: String,
}
impl Message<VmTemplateErr> for SessionsVM {
    type Reply = ();
    async fn handle(
        &mut self,
        msg: VmTemplateErr,
        _ctx: &mut Context<Self, Self::Reply>,
    ) -> Self::Reply {
        self.shared.notice(None, format!("{}: {}", msg.op, msg.err));
    }
}

impl Message<VmQueryTemplates> for SessionsVM {
    type Reply = Result<TemplatesSnapshot, String>;
    async fn handle(
        &mut self,
        _msg: VmQueryTemplates,
        _ctx: &mut Context<Self, Self::Reply>,
    ) -> Self::Reply {
        let Some(agent) = self.agent.clone() else {
            return Err("agent service unavailable".to_string());
        };
        match agent.ask(QueryTemplates).await {
            Ok(snap) => Ok(snap),
            Err(_) => Err("agent service unreachable".to_string()),
        }
    }
}

impl Message<VmTemplates> for SessionsVM {
    type Reply = ();
    async fn handle(
        &mut self,
        msg: VmTemplates,
        _ctx: &mut Context<Self, Self::Reply>,
    ) -> Self::Reply {
        self.state.templates = Some(msg.0);
        self.touch();
    }
}

impl Message<VmIdle> for SessionsVM {
    type Reply = ();
    async fn handle(&mut self, msg: VmIdle, _ctx: &mut Context<Self, Self::Reply>) -> Self::Reply {
        let id = msg.id;
        // agent 缺位 = 不可答 —— 就地落态回 `None`（调用方保守弹框），
        // 不 spawn、不发回执消息，避免依赖 `me` 的时序。
        let Some(agent) = self.agent.clone() else {
            self.state.idle_for_close = Some((id, None));
            self.touch();
            return;
        };
        let me = self.me.clone();
        let fut = async move {
            // 超时 / 路由失败一律折 `None` —— 与 rpc_io 侧 `idle_from_reply`
            // 的失败折叠同途（design D5 保守口径）。
            let idle =
                match app_core::tokio::time::timeout(IDLE_TIMEOUT, agent.ask(IsIdle(id))).await {
                    Ok(Ok(v)) => v,
                    Ok(Err(_)) | Err(_) => None,
                };
            let _ = me.tell(VmIdleForClose { id, idle }).try_send();
        };
        let _guard = vm_runtime().enter();
        app_core::tokio::spawn(fut);
    }
}

/// 会话查询 handler（change add-handoff-to-implement D4）：转问服务的
/// `QueryAgents` —— registry 直答（内存行、零探针），非 `IsIdle` 那类
/// 秒级探针，与 `Select` 同款 inline 判决。
impl Message<VmQueryAgents> for SessionsVM {
    type Reply = Result<Vec<AgentInfo>, String>;
    async fn handle(
        &mut self,
        msg: VmQueryAgents,
        _ctx: &mut Context<Self, Self::Reply>,
    ) -> Self::Reply {
        let Some(agent) = self.agent.clone() else {
            return Err("agent service unavailable".to_string());
        };
        match agent.ask(QueryAgents(msg.0)).await {
            Ok(list) => Ok(list),
            Err(_) => Err("agent service unreachable".to_string()),
        }
    }
}

impl Message<VmIdleForClose> for SessionsVM {
    type Reply = ();
    async fn handle(
        &mut self,
        msg: VmIdleForClose,
        _ctx: &mut Context<Self, Self::Reply>,
    ) -> Self::Reply {
        self.state.idle_for_close = Some((msg.id, msg.idle));
        self.touch();
    }
}

impl Message<VmTakeIdleForClose> for SessionsVM {
    type Reply = Option<(SessionId, Option<bool>)>;
    async fn handle(
        &mut self,
        _msg: VmTakeIdleForClose,
        _ctx: &mut Context<Self, Self::Reply>,
    ) -> Self::Reply {
        let out = self.state.idle_for_close.take();
        if out.is_some() {
            self.touch();
        }
        out
    }
}

impl Message<VmAttach> for SessionsVM {
    type Reply = ();
    async fn handle(
        &mut self,
        msg: VmAttach,
        _ctx: &mut Context<Self, Self::Reply>,
    ) -> Self::Reply {
        let Some(agent) = self.agent.clone() else {
            // attach 失败静默 (app_core::log::warn 落日志 —— 过渡期老后端会话
            // attach 必失败, 发 notice 会污染既有测试的 notice 断言)。
            app_core::log::warn!("attach 丢弃 (agent 缺位): {}", msg.id.0);
            return;
        };
        let me = self.me.clone();
        let id = msg.id;
        let sink = msg.sink;
        let fut = async move {
            let result = app_core::tokio::time::timeout(
                OP_TIMEOUT,
                agent.ask(Attach(AttachReq { id, sink })),
            )
            .await;
            let outcome = match result {
                Ok(Ok(ok)) => Ok(Outcome::Attach { id, ok }),
                Ok(Err(SendError::HandlerError(e))) => Err(e.0),
                Ok(Err(_)) => Err("route: target not available".to_string()),
                Err(_) => Err("route: request timed out".to_string()),
            };
            let _ = me
                .tell(CtrlOutcome {
                    op: CtrlOp::Attach,
                    outcome,
                    silent: false,
                })
                .try_send();
        };
        let _guard = vm_runtime().enter();
        app_core::tokio::spawn(fut);
    }
}

impl Message<CtrlOutcome> for SessionsVM {
    type Reply = ();
    async fn handle(
        &mut self,
        msg: CtrlOutcome,
        _ctx: &mut Context<Self, Self::Reply>,
    ) -> Self::Reply {
        use crate::contract::CtrlOp as Op;
        match (msg.op, msg.outcome) {
            (Op::Select, Ok(_)) => {
                self.state.successes.push(Op::Select);
                self.touch();
            }
            (Op::Select, Err(e)) => {
                self.shared.notice(None, format!("切换会话失败: {e}"));
            }
            (Op::Create, Ok(Outcome::Create(id))) => {
                // create 成功 → 待提交 attach 集 (对齐臂① 的状态源);
                // 投影先到已公告则幂等跳过（change add-agent-templates D4）。
                if self.seen_sessions.insert(id) {
                    self.state.pending_attach_submit.insert(id);
                    self.state.successes.push(Op::Create);
                    self.touch();
                }
            }
            (Op::Create, Err(e)) => {
                self.shared.notice(None, format!("创建会话失败: {e}"));
            }
            (Op::Close, Ok(_)) => {
                self.state.successes.push(Op::Close);
                self.touch();
            }
            (Op::Close, Err(e)) if msg.silent => {
                // B2 清场 fire-and-forget 等价: 失败只留痕 (旧直发无回执面)
                app_core::log::warn!("清场 close 失败: {e}");
            }
            (Op::Close, Err(e)) => {
                self.shared.notice(None, format!("关闭会话失败: {e}"));
            }
            (Op::Quit, Ok(_)) => {
                // 成功回执不含 Select → 不触发切台（design D5）。
                self.state.successes.push(Op::Quit);
                self.touch();
            }
            (Op::Quit, Err(e)) => {
                self.shared.notice(None, format!("退出会话失败: {e}"));
            }
            (Op::Attach, Ok(Outcome::Attach { id, ok })) => {
                self.state.attached.insert(id, ok);
                self.state.successes.push(Op::Attach);
                self.touch();
            }
            (Op::Attach, Err(e)) => {
                // attach 失败静默 (旧 on_event 同款: app_core::log::warn 不进 notice)
                app_core::log::warn!("attach 失败 (会话无 rpc 三件或已占用): {e}");
            }
            // 成功载荷与 op 不匹配 = 内部 bug, 以红条暴露不静默
            (op, Ok(other)) => {
                app_core::log::warn!("ctrl outcome 载荷错位: {op:?} {other:?}");
            }
        }
    }
}

impl Message<VmSetAgent> for SessionsVM {
    type Reply = ();
    async fn handle(
        &mut self,
        msg: VmSetAgent,
        _ctx: &mut Context<Self, Self::Reply>,
    ) -> Self::Reply {
        // 实例重建（retry 后的新 actor）⇒ 换句柄（同 id 幂等）
        if msg.0.as_ref().map(|r| r.id()) != self.agent.as_ref().map(|r| r.id()) {
            self.agent = msg.0;
        }
    }
}

impl Message<VmFinishMount> for SessionsVM {
    type Reply = ();
    async fn handle(
        &mut self,
        msg: VmFinishMount,
        _ctx: &mut Context<Self, Self::Reply>,
    ) -> Self::Reply {
        self.state.attached.shift_remove(&msg.0);
        self.touch();
    }
}

impl Message<VmDrainSubmit> for SessionsVM {
    type Reply = Vec<SessionId>;
    async fn handle(
        &mut self,
        _msg: VmDrainSubmit,
        _ctx: &mut Context<Self, Self::Reply>,
    ) -> Self::Reply {
        let out: Vec<SessionId> = self.state.pending_attach_submit.iter().copied().collect();
        self.state.pending_attach_submit.clear();
        if !out.is_empty() {
            self.touch();
        }
        out
    }
}

impl Message<VmDrainSuccesses> for SessionsVM {
    type Reply = Vec<CtrlOp>;
    async fn handle(
        &mut self,
        _msg: VmDrainSuccesses,
        _ctx: &mut Context<Self, Self::Reply>,
    ) -> Self::Reply {
        let out = std::mem::take(&mut self.state.successes);
        if !out.is_empty() {
            self.touch();
        }
        out
    }
}

impl Message<VmTakeSelect> for SessionsVM {
    type Reply = Option<SessionId>;
    async fn handle(
        &mut self,
        _msg: VmTakeSelect,
        _ctx: &mut Context<Self, Self::Reply>,
    ) -> Self::Reply {
        let out = self.state.pending_select.take();
        if out.is_some() {
            self.touch();
        }
        out
    }
}

// ---- 域句柄（GUI 侧唯一入口：快照读 / 命令出口 / 效果取件 / 观测计数）----

/// sessions 域 handle（asset `AssetDomain`/`WorkspaceDomain` 同款模板）。
#[derive(Clone)]
pub struct SessionsDomain {
    vm: ActorRef<SessionsVM>,
    shared: Arc<Shared>,
    /// 会话服务 actor（`watch` 订阅经此将命名 trait 端口投给服务推送表）。
    agent: Option<ActorRef<AgentService>>,
}

impl SessionsDomain {
    /// 起域 actor（有界信箱 fail-fast; bootstrap 装载后调用, 服务句柄
    /// 从 manager 实例槽读回后直注）。
    pub fn spawn(agent: Option<ActorRef<AgentService>>) -> Self {
        let rt = vm_runtime();
        let _guard = rt.enter();
        let shared = Arc::new(Shared::default());
        // 首版快照预发布 (on_start 异步跑, 读者不等第一帧 — spawn 即可读)
        shared
            .published
            .store(Some(Arc::new(SessionsSnapshot::default())));
        let vm = SessionsVM::spawn_with_mailbox(
            (agent.clone(), shared.clone()),
            mailbox::bounded::<SessionsVM>(VM_MAILBOX_BOUND),
        );
        drop(_guard);
        Self { vm, shared, agent }
    }

    /// 服务句柄换绑（实例重建路径: STATE_CHANGE→Available 臂; 同 id 幂等）。
    pub fn set_agent(&self, agent: Option<ActorRef<AgentService>>) -> bool {
        self.send(VmSetAgent(agent))
    }

    /// 订阅会话投影推送（命名 trait 端口 `AgentEvents`）：向服务注册
    /// `Watch`（注册即推当前快照）。服务 actor 缺位/不可达 → `false`。
    pub fn watch(&self, subscriber: Arc<dyn app_core::contract::agent::AgentEvents>) -> bool {
        let Some(agent) = &self.agent else {
            return false;
        };
        agent
            .tell(crate::contract::Watch {
                deliver: subscriber,
            })
            .try_send()
            .is_ok()
    }

    // ---- 快照读口（无锁; render 不等域计算）----

    /// 当前版本化快照（spawn 即发布首版, 恒 `Some`）。
    pub fn snapshot(&self) -> Arc<SessionsSnapshot> {
        self.shared
            .published
            .load_full()
            .expect("sessions snapshot published at spawn")
    }

    /// 当前快照版本（wake 第一道门的比对键）。
    pub fn version(&self) -> u64 {
        self.snapshot().version
    }

    /// "该挂"集: 已收 AttachOk 的会话（非破坏, 壳比对 components）。
    pub fn mount_wants(&self) -> Vec<(SessionId, AttachOk)> {
        self.snapshot()
            .attached
            .iter()
            .map(|(id, ok)| (*id, ok.clone()))
            .collect()
    }

    /// 取件效果消息（主线程 watcher 每拍调用; 取空即走）。
    pub fn take_effects(&self) -> Vec<VmEffect> {
        std::mem::take(
            &mut *self
                .shared
                .effects
                .lock()
                .expect("sessions effects poisoned"),
        )
    }

    /// 观测计数快照（metrics 采样源）。
    pub fn counters(&self) -> SessionsCounters {
        self.shared.counters()
    }

    // ---- 命令出口（一切非只读意图入信箱; try_send = fail-fast）----

    /// 投影落地（agent PushPort 直订入口 / 测试注入同路）。
    pub fn push_projection(&self, view: SessionView) -> bool {
        self.send(VmProjection(view))
    }

    /// 切换 active。
    pub fn select(&self, id: SessionId) -> bool {
        self.shared.c_op.fetch_add(1, Ordering::Relaxed);
        self.send(VmSelect(id))
    }

    /// 创建会话（`false` = 投递即败；`template_id` 由服务解析配方）。
    pub fn create(
        &self,
        root: PathBuf,
        template_id: TemplateId,
        location: SessionLocation,
    ) -> bool {
        self.shared.c_op.fetch_add(1, Ordering::Relaxed);
        self.send(VmCreate {
            root,
            template_id,
            location,
        })
    }

    /// 发起模板选择框（change `add-agent-templates` D4：单入口激活 →
    /// 服务开 Select 框）。
    pub fn begin_create(&self, location: SessionLocation) -> bool {
        self.shared.c_op.fetch_add(1, Ordering::Relaxed);
        self.send(VmBeginCreate(location))
    }

    /// 绑定工作区目录（加载 `.balabala.agent.json` 并推模板快照）。
    pub fn bind_workspace(&self, dir: PathBuf) -> bool {
        self.send(VmBindWorkspace(dir))
    }

    /// 保存模板（服务端校验/落盘；失败 → notice）。
    pub fn save_template(&self, draft: TemplateDraft) -> bool {
        self.shared.c_op.fetch_add(1, Ordering::Relaxed);
        self.send(VmSaveTemplate(draft))
    }

    /// 删除自定义模板（失败 → notice）。
    pub fn delete_template(&self, id: TemplateId) -> bool {
        self.shared.c_op.fetch_add(1, Ordering::Relaxed);
        self.send(VmDeleteTemplate(id))
    }

    /// 模板快照推送落地（服务 WatchTemplates 推口直订入口）。
    pub fn push_templates(&self, snap: TemplatesSnapshot) -> bool {
        self.send(VmTemplates(snap))
    }

    /// 模板列表查询（经 VM 转问服务；异步回执）。
    pub async fn query_templates(&self) -> Result<TemplatesSnapshot, String> {
        self.vm
            .ask(VmQueryTemplates)
            .await
            .map_err(|_| "sessions vm unreachable".to_string())
    }

    /// 关闭会话（GUI 用户操作: 失败进 notice）。
    pub fn close(&self, id: SessionId) -> bool {
        self.shared.c_close.fetch_add(1, Ordering::Relaxed);
        self.shared.c_op.fetch_add(1, Ordering::Relaxed);
        self.send(VmClose { id, silent: false })
    }

    /// 关闭会话（B2 清场: fire-and-forget, 失败只留痕 —— 旧直发等价）。
    pub fn close_silent(&self, id: SessionId) -> bool {
        self.shared.c_close.fetch_add(1, Ordering::Relaxed);
        self.shared.c_op.fetch_add(1, Ordering::Relaxed);
        self.send(VmClose { id, silent: true })
    }

    /// 退出会话进程、保留行（change `activity-badge-and-quit-intent`
    /// design D5；失败进 notice，与 `close` 同款回执面）。
    pub fn quit(&self, id: SessionId) -> bool {
        self.shared.c_op.fetch_add(1, Ordering::Relaxed);
        self.send(VmQuit { id })
    }

    /// 发起会话重命名弹框（change `add-agent-rename` D4）：tell 转发
    /// `AgentMsg::BeginRename`；服务缺位只留日志（不产生红条）。
    pub fn rename_prompt(&self, id: SessionId) -> bool {
        self.send(VmRename { id })
    }

    /// 关闭前查 idle（design D5；tell —— 回执经 [`Self::take_idle_for_close`]
    /// 拉取，**不经 notice/成功回执**，避免误触失败红条）。
    pub fn ask_idle(&self, id: SessionId) -> bool {
        self.shared.c_op.fetch_add(1, Ordering::Relaxed);
        self.send(VmIdle { id })
    }

    /// 会话查询（change add-handoff-to-implement design D4）：`QueryAgents`
    /// 经域 actor 转问服务，**异步回执** —— 调用方（面板转发选择栏）在
    /// 自己的 executor 上 await，不阻塞主线程；零探针、读不扰动。
    pub async fn query_agents(&self, filter: AgentFilter) -> Result<Vec<AgentInfo>, String> {
        self.vm
            .ask(VmQueryAgents(filter))
            .await
            .map_err(|_| "sessions vm unreachable".to_string())
    }

    /// attach 配对登记（壳起 sink 后投递; 强引用住壳侧 `sinks` 表, S2 同旧）。
    pub fn attach(&self, id: SessionId, sink: ActorRef<TerminalSink>) -> bool {
        self.shared.c_op.fetch_add(1, Ordering::Relaxed);
        self.send(VmAttach { id, sink })
    }

    /// 组件建成销账（挂载确认）。
    pub fn finish_mount(&self, id: SessionId) -> bool {
        self.send(VmFinishMount(id))
    }

    // ---- 破坏性读（泵拍同步取件; 旧 `mem::take`/`drain` 语义保真）----

    /// 取走待 attach 提交集（幂等: 取出即离集, 二次取空）。
    pub fn wants_submit(&self) -> Vec<SessionId> {
        self.ask_sync(VmDrainSubmit).unwrap_or_default()
    }

    /// 取走控制成功回执（app 据此切 console tab）。
    pub fn take_successes(&self) -> Vec<CtrlOp> {
        self.ask_sync(VmDrainSuccesses).unwrap_or_default()
    }

    /// 取走 idle 查询回执（`Some((id, idle))`；读到即清，二次取空）。
    pub fn take_idle_for_close(&self) -> Option<(SessionId, Option<bool>)> {
        self.ask_sync(VmTakeIdleForClose).flatten()
    }

    /// 取走 Select 在途目标（成功回执后消费）。
    pub fn take_pending_select(&self) -> Option<SessionId> {
        self.ask_sync(VmTakeSelect).flatten()
    }

    // ---- 测试缝 ----

    /// 注入会话投影（无头测试缝; 与 PushPort 直订同消息、同步落态）。
    pub fn set_sessions_for_test(&self, view: SessionView) -> bool {
        self.ask_sync(VmProjection(view))
            .map(|()| true)
            .unwrap_or(false)
    }

    /// 同步 ask 缝（阻塞等 handler 落态 —— 旧"注入后立即读"的测试形态
    /// 保真; 破坏性读口 `wants_submit` 等生产同用 —— actor 在本域专用
    /// runtime, 调用方须在其外, gpui 主线程/测试线程满足）。
    fn ask_sync<M, R>(&self, msg: M) -> Option<R::Ok>
    where
        SessionsVM: Message<M, Reply = R>,
        M: Send + Clone + 'static,
        R: app_core::kameo::Reply + Send + 'static,
    {
        match vm_runtime().block_on(std::future::IntoFuture::into_future(self.vm.ask(msg))) {
            Ok(r) => Some(r),
            Err(_) => {
                self.shared.c_failed.fetch_add(1, Ordering::Relaxed);
                app_core::log::warn!("sessions vm ask failed; dropped");
                None
            }
        }
    }

    fn send<M>(&self, msg: M) -> bool
    where
        SessionsVM: Message<M, Reply = ()>,
        M: Send + Clone + 'static,
    {
        match self.vm.tell(msg).try_send() {
            Ok(()) => true,
            Err(_) => {
                // fail-fast 留痕（满即失败, 不背压等待; D4/D9）
                self.shared.c_failed.fetch_add(1, Ordering::Relaxed);
                app_core::log::warn!("sessions vm mailbox full/stopped; command dropped");
                false
            }
        }
    }
}

#[cfg(test)]
mod tests {
    //! VM actor 用例（change agent-sessions-kameo-migration task 3.3）：
    //! 挂载状态机/回执配对断言（断言期望值零改写）。

    use super::*;
    use crate::contract::SessionStatus;
    use std::time::Duration;

    fn sid(n: u64) -> SessionId {
        SessionId(n)
    }

    fn view_with(ids: &[SessionId]) -> SessionView {
        SessionView {
            sessions: ids
                .iter()
                .map(|id| crate::contract::SessionInfo {
                    id: *id,
                    name: format!("pi-{}", id.0),
                    display_name: None,
                    location: SessionLocation::from_working_dir(PathBuf::from("/p")),
                    status: SessionStatus::Running,
                    busy: false,
                })
                .collect::<Vec<_>>()
                .into(),
            active: ids.first().copied(),
        }
    }

    /// 起域（无服务 —— 控制命令落 "agent 缺位" 失败面, 投影/挂载半边可测）。
    fn rig() -> SessionsDomain {
        SessionsDomain::spawn(None)
    }

    /// 自投一条回执并等落态（ask_sync 同步性 —— 注入后立即读的旧形态保真）。
    fn post(dom: &SessionsDomain, outcome: CtrlOutcome) {
        dom.ask_sync(outcome).expect("回执落态 (actor 存活)");
    }

    /// wants_submit 幂等: 取出即离集, 二次取空 (在途靠回执真值, corr 台账蒸发)。
    #[test]
    fn submit_drain_is_single_pass() {
        let dom = rig();
        post(
            &dom,
            CtrlOutcome {
                op: CtrlOp::Create,
                outcome: Ok(Outcome::Create(sid(1))),
                silent: false,
            },
        );
        post(
            &dom,
            CtrlOutcome {
                op: CtrlOp::Create,
                outcome: Ok(Outcome::Create(sid(2))),
                silent: false,
            },
        );
        assert_eq!(dom.wants_submit(), vec![sid(1), sid(2)]);
        assert!(dom.wants_submit().is_empty(), "二次取空");
    }

    /// 投影落地臂的收缩（旧 `note_live` 折进 VmProjection）: 提交集随
    /// 投影收缩; finish_mount 对无入会话静默。
    #[test]
    fn note_live_prunes_and_finish_is_safe() {
        let dom = rig();
        post(
            &dom,
            CtrlOutcome {
                op: CtrlOp::Create,
                outcome: Ok(Outcome::Create(sid(1))),
                silent: false,
            },
        );
        post(
            &dom,
            CtrlOutcome {
                op: CtrlOp::Create,
                outcome: Ok(Outcome::Create(sid(2))),
                silent: false,
            },
        );
        // 投影只剩 id 1 → 提交集收缩 (不 drain, 直读快照; 同步 ask 缝
        // 保"注入后立即读"的旧形态 —— tell 异步会与快照读竞态)
        assert!(dom.set_sessions_for_test(view_with(&[sid(1)])));
        let snap = dom.snapshot();
        assert_eq!(snap.pending_attach_submit.len(), 1);
        assert!(snap.pending_attach_submit.contains(&sid(1)));
        assert!(dom.finish_mount(sid(9))); // 不存在 = 无副作用
        assert!(dom.mount_wants().is_empty());
    }

    /// 回执配对（D3 结构钉, 旧 on_event 控制臂的等价）: select 成功 →
    /// successes 落账且取出即清; 失败 → notice 点名操作（文案 = 旧
    /// `"{label}失败: {err}"` 逐字）。
    #[test]
    fn control_outcomes_pair_without_corr_ledger() {
        let dom = rig();
        // 成功支
        post(
            &dom,
            CtrlOutcome {
                op: CtrlOp::Select,
                outcome: Ok(Outcome::Select),
                silent: false,
            },
        );
        assert_eq!(dom.take_successes(), vec![CtrlOp::Select]);
        assert!(dom.take_successes().is_empty(), "取出即清");
        // 失败支: notice 点名 "切换会话"
        post(
            &dom,
            CtrlOutcome {
                op: CtrlOp::Select,
                outcome: Err("no such session: 999".to_string()),
                silent: false,
            },
        );
        let effects = dom.take_effects();
        assert!(
            effects.iter().any(|e| matches!(e,
                VmEffect::Notice(None, text) if text.contains("切换会话失败")
                    && text.contains("no such session"))),
            "notice 点名操作与原因: {effects:?}"
        );
    }

    /// create 成功 → 待提交集入账 + successes; 挂载集经投影/finish 半边。
    #[test]
    fn create_outcome_lands_submit_state() {
        let dom = rig();
        post(
            &dom,
            CtrlOutcome {
                op: CtrlOp::Create,
                outcome: Ok(Outcome::Create(sid(3))),
                silent: false,
            },
        );
        assert_eq!(dom.wants_submit(), vec![sid(3)], "create 入提交集");
        assert_eq!(dom.take_successes(), vec![CtrlOp::Create]);
    }

    /// attach 失败静默（旧 on_event 同款: app_core::log::warn 不进 notice —— 过渡期
    /// 老后端会话 attach 必失败, notice 会污染既有断言）。
    #[test]
    fn attach_failure_stays_silent() {
        let dom = rig();
        post(
            &dom,
            CtrlOutcome {
                op: CtrlOp::Attach,
                outcome: Err("not attachable".to_string()),
                silent: false,
            },
        );
        assert!(dom.take_effects().is_empty(), "attach 失败零 notice");
        assert!(dom.take_successes().is_empty(), "失败不入成功队列");
    }

    /// B2 清场 silent close 失败零 notice（旧 fire-and-forget 直发等价）；
    /// GUI close 失败则点名 "关闭会话"。
    #[test]
    fn silent_close_failure_makes_no_notice() {
        let dom = rig();
        post(
            &dom,
            CtrlOutcome {
                op: CtrlOp::Close,
                outcome: Err("no such session: 9".to_string()),
                silent: true,
            },
        );
        assert!(dom.take_effects().is_empty(), "清场失败零 notice");

        post(
            &dom,
            CtrlOutcome {
                op: CtrlOp::Close,
                outcome: Err("no such session: 9".to_string()),
                silent: false,
            },
        );
        let effects = dom.take_effects();
        assert!(
            effects.iter().any(|e| matches!(e,
                VmEffect::Notice(None, t) if t.contains("关闭会话失败"))),
            "GUI close 失败点名: {effects:?}"
        );
    }

    /// 4.1 (change `add-agent-rename`): `rename_prompt` 经 VM 转
    /// `AgentMsg::BeginRename` 到服务 → dialog 落 Input 框 Open 效果
    /// （prefill = 自动展示名）。
    #[app_core::tokio::test(crate = "app_core::tokio", flavor = "multi_thread", worker_threads = 2)]
    async fn rename_prompt_forwards_begin_rename_to_service() {
        let script = Arc::new(Mutex::new(crate::testkit::StubScript::default()));
        let handle = app_core::tokio::runtime::Handle::current();
        let dialog = dialog_subsystem::DialogDomain::spawn(&handle);
        let agent = crate::service::spawn_service_with(
            &handle,
            || {},
            crate::testkit::stub_factory(script),
            Some(Arc::new(dialog.clone())),
            None,
            None,
        )
        .expect("直起 agent");
        let dom = SessionsDomain::spawn(Some(agent.clone()));
        let deadline = std::time::Instant::now() + Duration::from_secs(5);

        // 先经服务建一个会话（拿到服务认识的 SessionId）
        let crate::contract::CreateOk(id) = agent
            .ask(crate::contract::Create {
                root: std::path::PathBuf::from("/repos/rename"),
                template_id: crate::contract::TemplateId::DEFAULT,
                location: SessionLocation::from_working_dir(std::path::PathBuf::from(
                    "/repos/rename",
                )),
            })
            .await
            .expect("create ask");

        assert!(dom.rename_prompt(id), "重命名命令受理");
        loop {
            for e in dialog.take_effects() {
                if let dialog_subsystem::Effect::Open {
                    spec: dialog_subsystem::DialogSpec::Input { title, prefill, .. },
                    ..
                } = e
                {
                    assert_eq!(title, "重命名会话");
                    assert_eq!(prefill, "rename/pi-1", "prefill = 自动展示名");
                    return;
                }
            }
            assert!(
                std::time::Instant::now() < deadline,
                "重命名弹框 Open 效果未达"
            );
            app_core::tokio::time::sleep(Duration::from_millis(3)).await;
        }
    }

    /// 4.1: 服务缺位时 `rename_prompt` 只留日志、不 panic，后续消息照常处理。
    #[test]
    fn rename_prompt_without_agent_is_silent() {
        let dom = SessionsDomain::spawn(None);
        assert!(dom.rename_prompt(sid(1)), "tell 受理");
        // 顺序屏障：后续命令照常被处理（前一条 handler 未 panic）。
        assert!(dom.set_sessions_for_test(SessionView {
            sessions: std::sync::Arc::from([]),
            active: None,
        }));
    }

    /// select 全链（VM ↔ 服务对, D3 集成钉）: 未知 id → 受理钉
    /// pending_select → ask 回执失败 → notice 点名; create/select 成功 →
    /// successes 落账、pending_select 可取（D10 一步焦点载体）。
    /// 驱动 = 快照轮询（非破坏读; ask_sync 的 block_on 不进 runtime 线程）。
    #[test]
    fn select_and_create_flow_through_pair() {
        let script = Arc::new(Mutex::new(crate::testkit::StubScript::default()));
        let _guard = vm_runtime().enter();
        let agent = crate::service::spawn_bridged(crate::testkit::stub_factory(script));
        let dom = SessionsDomain::spawn(Some(agent.clone()));
        drop(_guard);
        let deadline = std::time::Instant::now() + Duration::from_secs(5);
        let poll = |pred: &dyn Fn() -> bool, what: &str| {
            while !pred() {
                assert!(std::time::Instant::now() < deadline, "{what} 未达成");
                std::thread::sleep(Duration::from_millis(5));
            }
        };

        // 未知 id: 受理即钉目标, 回执失败 → notice 点名
        assert!(dom.select(sid(999)));
        poll(
            &|| dom.snapshot().pending_select == Some(sid(999)),
            "pending_select 钉目标",
        );
        poll(
            &|| {
                dom.take_effects().iter().any(|e| {
                    matches!(e,
                    VmEffect::Notice(None, t) if t.contains("切换会话失败")
                        && t.contains("no such"))
                })
            },
            "失败 notice 点名",
        );

        // create 成功 → successes + 提交集; select 成功 → pending_select 可取
        assert!(dom.create(
            PathBuf::from("/p-flow"),
            crate::contract::TemplateId::DEFAULT,
            SessionLocation::from_working_dir(PathBuf::from("/p-flow"))
        ));
        poll(
            &|| dom.snapshot().successes.contains(&CtrlOp::Create),
            "create 成功落账",
        );
        let created: Vec<SessionId> = dom
            .snapshot()
            .pending_attach_submit
            .iter()
            .copied()
            .collect();
        assert_eq!(created.len(), 1, "create 入提交集");
        assert!(dom.select(created[0]));
        poll(
            &|| dom.snapshot().successes.contains(&CtrlOp::Select),
            "select 成功落账",
        );
        poll(
            &|| dom.snapshot().pending_select == Some(created[0]),
            "D10 目标在手",
        );
        assert_eq!(dom.take_pending_select(), Some(created[0]), "D10 目标可取");
        agent.kill();
    }

    /// change `graceful-session-close` design D5/D1：
    /// ① `ask_idle` → `VmIdleForClose` 回执**值正确**（idle / 忙都原样）；
    /// ② 不可答（会话不在表）→ `idle = None`；
    /// ③ **全程不产生 `CtrlOutcome`** —— 成功回执面与 notice 都为空
    /// （查询是读不是控制操作，失败不得误触 `Session control failure
    /// feedback` 红条）。
    /// 驱动 = 快照轮询（非破坏读；`ask_sync` 的 `block_on` 不进 runtime 线程）。
    #[test]
    fn ask_idle_answers_value_and_produces_no_ctrl_outcome() {
        let script = Arc::new(Mutex::new(crate::testkit::StubScript::default()));
        let _guard = vm_runtime().enter();
        let agent =
            crate::service::spawn_bridged(crate::testkit::stub_factory(Arc::clone(&script)));
        let dom = SessionsDomain::spawn(Some(agent.clone()));
        drop(_guard);
        let deadline = std::time::Instant::now() + Duration::from_secs(5);
        let poll = |pred: &dyn Fn() -> bool, what: &str| {
            while !pred() {
                assert!(std::time::Instant::now() < deadline, "{what} 未达成");
                std::thread::sleep(Duration::from_millis(5));
            }
        };

        // 建会话（create 成功会落 `CtrlOp::Create`，先清干净再断言零噪音）
        assert!(dom.create(
            PathBuf::from("/p-idle"),
            crate::contract::TemplateId::DEFAULT,
            SessionLocation::from_working_dir(PathBuf::from("/p-idle"))
        ));
        poll(
            &|| !dom.snapshot().pending_attach_submit.is_empty(),
            "create 落账",
        );
        let id = dom
            .snapshot()
            .pending_attach_submit
            .iter()
            .next()
            .copied()
            .expect("create 出 id");
        let _ = dom.take_successes();

        // ① idle = true
        script.lock().expect("script").idle = Some(true);
        assert!(dom.ask_idle(id), "ask_idle 应受理");
        poll(&|| dom.snapshot().idle_for_close.is_some(), "idle 回执落态");
        assert_eq!(
            dom.take_idle_for_close(),
            Some((id, Some(true))),
            "① idle 值原样回执"
        );

        // ① 忙 = false
        script.lock().expect("script").idle = Some(false);
        assert!(dom.ask_idle(id), "ask_idle 应受理");
        poll(&|| dom.snapshot().idle_for_close.is_some(), "忙回执落态");
        assert_eq!(
            dom.take_idle_for_close(),
            Some((id, Some(false))),
            "① 忙值原样回执"
        );

        // ② 会话不在表 → None
        assert!(dom.ask_idle(sid(999_999)), "ask_idle 应受理");
        poll(
            &|| dom.snapshot().idle_for_close.is_some(),
            "不可答回执落态",
        );
        assert_eq!(
            dom.take_idle_for_close(),
            Some((sid(999_999), None)),
            "② 不在表 → None"
        );

        // ③ 零 CtrlOutcome、零 notice
        assert!(
            dom.take_successes().is_empty(),
            "③ idle 查询不得产生 CtrlOutcome"
        );
        assert!(dom.take_effects().is_empty(), "③ idle 查询不得产生 notice");
        agent.kill();
    }

    /// design D5 保守臂：agent 缺位（路由失败）与真超时同果 —— 都折
    /// `None`，调用方据此弹框而非静默中断。
    #[test]
    fn ask_idle_maps_unreachable_agent_to_none() {
        let dom = SessionsDomain::spawn(None);
        assert!(dom.ask_idle(sid(1)), "ask_idle 应受理");
        let deadline = std::time::Instant::now() + Duration::from_secs(5);
        while dom.snapshot().idle_for_close.is_none() {
            assert!(std::time::Instant::now() < deadline, "不可答回执未落态");
            std::thread::sleep(Duration::from_millis(5));
        }
        assert_eq!(
            dom.take_idle_for_close(),
            Some((sid(1), None)),
            "agent 缺位 / 超时 / 路由失败 → None"
        );
        assert!(dom.take_successes().is_empty(), "不得产生 CtrlOutcome");
        assert!(dom.take_effects().is_empty(), "不得产生 notice");
    }

    /// change `graceful-session-close` task 2.3：服务侧 idle → close **全链贯通**。
    /// `ask_idle` 回执 → 发 `close` → 成功回执落账 → **投影移除该会话** →
    /// 桩记录 `quit(force = false, QUIT_TIMEOUT)`（换底生效，非硬杀）。
    /// 投影经 `Watch` 直订服务 push（与生产装配同路），故"投影变化"是真断言。
    #[test]
    fn idle_then_close_flows_end_to_end() {
        let script = Arc::new(Mutex::new(crate::testkit::StubScript::default()));
        let _guard = vm_runtime().enter();
        let agent =
            crate::service::spawn_bridged(crate::testkit::stub_factory(Arc::clone(&script)));
        let dom = SessionsDomain::spawn(Some(agent.clone()));
        drop(_guard);

        // 投影直订（生产装配同路：服务 push → VmProjection → sessions_view）
        let watcher = dom.clone();
        vm_runtime().block_on(async {
            agent
                .ask(crate::contract::Watch {
                    deliver: app_core::contract::agent::FnAgentEvents::sessions(
                        move |v: SessionView| {
                            let _ = watcher.push_projection(v);
                        },
                    ),
                })
                .await
                .expect("watch 注册");
        });

        let deadline = std::time::Instant::now() + Duration::from_secs(5);
        let poll = |pred: &dyn Fn() -> bool, what: &str| {
            while !pred() {
                assert!(std::time::Instant::now() < deadline, "{what} 未达成");
                std::thread::sleep(Duration::from_millis(5));
            }
        };
        let in_view = |id: SessionId, present: bool| {
            let d = dom.clone();
            move || {
                d.snapshot()
                    .sessions_view
                    .as_ref()
                    .is_some_and(|v| v.sessions.iter().any(|s| s.id == id) == present)
            }
        };

        // 建会话并等投影在场
        assert!(dom.create(
            PathBuf::from("/p-e2e"),
            crate::contract::TemplateId::DEFAULT,
            SessionLocation::from_working_dir(PathBuf::from("/p-e2e"))
        ));
        poll(
            &|| !dom.snapshot().pending_attach_submit.is_empty(),
            "create 落账",
        );
        let id = dom
            .snapshot()
            .pending_attach_submit
            .iter()
            .next()
            .copied()
            .expect("create 出 id");
        let _ = dom.take_successes();
        poll(&in_view(id, true), "投影已含该会话");

        // idle 回执
        script.lock().expect("script").idle = Some(true);
        assert!(dom.ask_idle(id), "ask_idle 应受理");
        poll(&|| dom.snapshot().idle_for_close.is_some(), "idle 回执落态");
        assert_eq!(
            dom.take_idle_for_close(),
            Some((id, Some(true))),
            "idle 值原样回执"
        );

        // close → 成功回执 + 投影移除 + quit 换底
        assert!(dom.close(id), "close 应受理");
        poll(
            &|| dom.snapshot().successes.contains(&CtrlOp::Close),
            "close 成功回执",
        );
        poll(&in_view(id, false), "投影移除该会话");
        {
            let s = script.lock().expect("script");
            assert_eq!(s.shutdowns, 0, "不得硬杀 shutdown");
            assert_eq!(
                s.quits,
                vec![(false, crate::session::QUIT_TIMEOUT.as_millis())],
                "quit(force = false, QUIT_TIMEOUT)"
            );
        }
        agent.kill();
    }

    /// change `add-agent-templates` task 3.1/4.3：入口选定的模板配方经
    /// VM → `Create` → 工厂**原样抵达**（VM 不折算、不丢弃、不自定默认）；
    /// 同 root 两次创建的配方互不泄漏。
    #[test]
    fn create_forwards_template_recipe_to_factory() {
        let script = Arc::new(Mutex::new(crate::testkit::StubScript::default()));
        let _guard = vm_runtime().enter();
        let agent =
            crate::service::spawn_bridged(crate::testkit::stub_factory(Arc::clone(&script)));
        let dom = SessionsDomain::spawn(Some(agent.clone()));
        drop(_guard);

        let deadline = std::time::Instant::now() + Duration::from_secs(5);
        let recorded = |n: usize| {
            loop {
                let got = script.lock().expect("script").launches.clone();
                if got.len() >= n {
                    break got;
                }
                assert!(
                    std::time::Instant::now() < deadline,
                    "工厂未收到 create (n = {n})"
                );
                std::thread::sleep(Duration::from_millis(5));
            }
        };

        let root = PathBuf::from("/p-trust");
        assert!(
            dom.create(
                root.clone(),
                crate::contract::TemplateId::DEFAULT,
                SessionLocation::from_working_dir(root.clone())
            ),
            "Default create 应受理"
        );
        let default_recipe = crate::template::default_template().recipe();
        assert_eq!(recorded(1), vec![default_recipe.clone()], "配方原样下行");
        assert!(
            dom.create(
                root.clone(),
                crate::contract::TemplateId::DEFAULT,
                SessionLocation::from_working_dir(root.clone()),
            ),
            "Default create 应受理"
        );
        let got = recorded(2);
        assert_eq!(
            got,
            vec![default_recipe.clone(), default_recipe],
            "同 root 两次创建配方不泄漏"
        );
        // 口径与命名/计数正交（spec: only the override differs）——两次 create
        // 同 root 顺序入账即见证分叉不存在；命名序列由既有计数用例守护。
        agent.kill();
    }

    /// change `activity-badge-and-quit-intent` task 2.2 (design D5)：
    /// `quit` 全链——成功回执落账**含 Quit 不含 Select**（不触发切台）、
    /// 投影**不移除该行**（与 close 删行对照）、未知 id 失败进 notice 点名
    /// （与关闭路径同款回执面）。
    #[test]
    fn quit_keeps_row_and_receipt_excludes_select() {
        let script = Arc::new(Mutex::new(crate::testkit::StubScript::default()));
        let _guard = vm_runtime().enter();
        let agent =
            crate::service::spawn_bridged(crate::testkit::stub_factory(Arc::clone(&script)));
        let dom = SessionsDomain::spawn(Some(agent.clone()));
        drop(_guard);

        // 投影直订（生产装配同路）
        let watcher = dom.clone();
        vm_runtime().block_on(async {
            agent
                .ask(crate::contract::Watch {
                    deliver: app_core::contract::agent::FnAgentEvents::sessions(
                        move |v: SessionView| {
                            let _ = watcher.push_projection(v);
                        },
                    ),
                })
                .await
                .expect("watch 注册");
        });

        let deadline = std::time::Instant::now() + Duration::from_secs(5);
        let poll = |pred: &dyn Fn() -> bool, what: &str| {
            while !pred() {
                assert!(std::time::Instant::now() < deadline, "{what} 未达成");
                std::thread::sleep(Duration::from_millis(5));
            }
        };
        let in_view = |id: SessionId, present: bool| {
            let d = dom.clone();
            move || {
                d.snapshot()
                    .sessions_view
                    .as_ref()
                    .is_some_and(|v| v.sessions.iter().any(|s| s.id == id) == present)
            }
        };

        // 建会话 → 行在场
        assert!(dom.create(
            PathBuf::from("/p-quit"),
            crate::contract::TemplateId::DEFAULT,
            SessionLocation::from_working_dir(PathBuf::from("/p-quit"))
        ));
        poll(
            &|| !dom.snapshot().pending_attach_submit.is_empty(),
            "create 落账",
        );
        let id = dom
            .snapshot()
            .pending_attach_submit
            .iter()
            .next()
            .copied()
            .expect("create 出 id");
        let _ = dom.take_successes();
        poll(&in_view(id, true), "投影已含该会话");

        // quit → 回执含 Quit、不含 Select；行仍在投影（分野核心）
        assert!(dom.quit(id), "quit 应受理");
        poll(
            &|| dom.snapshot().successes.contains(&CtrlOp::Quit),
            "quit 成功回执",
        );
        let ops = dom.take_successes();
        assert!(ops.contains(&CtrlOp::Quit), "回执含 Quit: {ops:?}");
        assert!(!ops.contains(&CtrlOp::Select), "回执不含 Select → 不切台");
        poll(&in_view(id, true), "quit 后行留投影");
        {
            let s = script.lock().expect("script");
            assert_eq!(s.shutdowns, 0, "不得硬杀 shutdown");
            assert_eq!(
                s.quits,
                vec![(false, crate::session::QUIT_TIMEOUT.as_millis())],
                "quit(force = false, QUIT_TIMEOUT)"
            );
        }

        // 未知 id → 失败 notice 点名（与关闭路径同款回执面）
        assert!(dom.quit(SessionId(999_999)), "投递应成功");
        poll(
            &|| {
                dom.take_effects()
                    .iter()
                    .any(|e| matches!(e, VmEffect::Notice(_, t) if t.contains("退出会话失败")))
            },
            "未知 id 失败 notice",
        );
        agent.kill();
    }

    /// change `graceful-session-close` design D3 超时配平：`CLOSE_TIMEOUT`
    /// 必须**严格大于** `session::QUIT_TIMEOUT` —— 两者同大时 quit 顶满 5s，
    /// close 的 ask 会先判 `route: request timed out` 发出**假失败红条**，
    /// 而 close 其实已生效。本断言钉死这层依赖，防回归撞回去。
    #[test]
    fn close_timeout_strictly_exceeds_quit_timeout() {
        assert!(
            CLOSE_TIMEOUT > crate::session::QUIT_TIMEOUT,
            "CLOSE_TIMEOUT ({CLOSE_TIMEOUT:?}) 必须严格大于 QUIT_TIMEOUT ({:?})",
            crate::session::QUIT_TIMEOUT
        );
    }
    #[test]
    fn bind_workspace_loads_and_publishes_custom_templates() {
        use crate::contract::{AgentTemplate, TemplateKind};
        let dir = std::env::temp_dir().join(format!(
            "agent-bind-it-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        std::fs::create_dir_all(&dir).unwrap();
        let custom = AgentTemplate {
            id: TemplateId(1),
            name: "Explorer".into(),
            kind: TemplateKind::Explorer,
            system_prompt: "look around".into(),
            tools: crate::template::ToolSwitches {
                read: true,
                ..crate::template::ToolSwitches::default()
            },
            trusted: false,
        };
        app_core::config::save(
            &app_core::config::path(&dir, "agent"),
            &vec![custom.clone()],
        )
        .unwrap();

        let script = Arc::new(Mutex::new(crate::testkit::StubScript::default()));
        let _guard = vm_runtime().enter();
        let agent = crate::service::spawn_bridged(crate::testkit::stub_factory(script));
        let dom = SessionsDomain::spawn(Some(agent.clone()));
        let sink = dom.clone();
        agent
            .tell(crate::contract::WatchTemplates {
                deliver: app_core::contract::agent::FnAgentEvents::templates(move |snap| {
                    let _ = sink.push_templates(snap);
                }),
            })
            .try_send()
            .expect("watch templates");
        drop(_guard);

        assert!(dom.bind_workspace(dir.clone()));
        let deadline = std::time::Instant::now() + Duration::from_secs(5);
        loop {
            if dom
                .snapshot()
                .templates
                .as_ref()
                .is_some_and(|s| s.templates.iter().any(|t| t.name == "Explorer"))
            {
                break;
            }
            assert!(
                std::time::Instant::now() < deadline,
                "bind 后模板快照未发布"
            );
            std::thread::sleep(Duration::from_millis(5));
        }
        let snap = dom.snapshot().templates.clone().expect("模板快照在场");
        assert_eq!(snap.templates.len(), 2, "Default + 自定义");
        assert_eq!(snap.templates[0].name, "Default");
        assert_eq!(snap.templates[1].name, "Explorer");
        assert_eq!(snap.templates[1].system_prompt, "look around");
        assert!(!snap.templates[1].trusted);
        let _ = std::fs::remove_dir_all(&dir);
    }
}

impl app_core::contract::agent::SessionsVm for SessionsDomain {
    fn version(&self) -> u64 {
        SessionsDomain::version(self)
    }
    fn sessions_view(&self) -> Option<Arc<app_core::vocab::SessionView>> {
        self.snapshot().sessions_view.clone().map(Arc::new)
    }
    fn templates_snapshot(&self) -> Option<crate::contract::TemplatesSnapshot> {
        SessionsDomain::snapshot(self).templates.clone()
    }

    fn watch(&self, subscriber: Arc<dyn app_core::contract::agent::AgentEvents>) -> bool {
        SessionsDomain::watch(self, subscriber)
    }
    fn take_effects(&self) -> Vec<app_core::contract::agent::Effect> {
        SessionsDomain::take_effects(self)
    }
    fn select(&self, id: SessionId) -> bool {
        SessionsDomain::select(self, id)
    }
    fn begin_create(&self, location: app_core::vocab::SessionLocation) -> bool {
        SessionsDomain::begin_create(self, location)
    }
    fn bind_workspace(&self, dir: PathBuf) -> bool {
        SessionsDomain::bind_workspace(self, dir)
    }
    fn save_template(&self, draft: app_core::contract::agent::TemplateDraft) -> bool {
        SessionsDomain::save_template(self, draft)
    }
    fn delete_template(&self, id: app_core::contract::agent::TemplateId) -> bool {
        SessionsDomain::delete_template(self, id)
    }
    fn close(&self, id: SessionId) -> bool {
        SessionsDomain::close(self, id)
    }
    fn close_silent(&self, id: SessionId) -> bool {
        SessionsDomain::close_silent(self, id)
    }
    fn quit(&self, id: SessionId) -> bool {
        SessionsDomain::quit(self, id)
    }
    fn rename_prompt(&self, id: SessionId) -> bool {
        SessionsDomain::rename_prompt(self, id)
    }
    fn ask_idle(&self, id: SessionId) -> bool {
        SessionsDomain::ask_idle(self, id)
    }
    fn finish_mount(&self, id: SessionId) -> bool {
        SessionsDomain::finish_mount(self, id)
    }
    fn wants_submit(&self) -> Vec<SessionId> {
        SessionsDomain::wants_submit(self)
    }
    fn take_successes(&self) -> Vec<app_core::contract::agent::CtrlOp> {
        SessionsDomain::take_successes(self)
    }
    fn take_idle_for_close(&self) -> Option<(SessionId, Option<bool>)> {
        SessionsDomain::take_idle_for_close(self)
    }
    fn take_pending_select(&self) -> Option<SessionId> {
        SessionsDomain::take_pending_select(self)
    }
}
