//! sessions 域 view-model actor（change agent-sessions-kameo-migration
//! D1/D3/D8；自 `view-model-layer::domains/sessions` 搬回域 crate，asset/
//! workspace 模板同款）。
//!
//! ## 三态出口（asset D5 模板）
//! - **快照**：版本化 `Arc<SessionsSnapshot>` + 单调版本号，arc-swap 原子
//!   换；读者无锁，render 不阻塞。
//! - **命令**：一切非只读意图入信箱（try-send fail-fast），单写者处理。
//! - **效果**：`VmEffect` 队列（主线程 watcher 取件）——失败通知，actor
//!   不持 gpui 句柄。
//!
//! ## 三本 corr 台账蒸发（D3）
//! 旧 `pending_ops`/`pending_attach`（corr → 回执配对）与 envelope 控制
//! 通路随 typed ask 退役：GUI 命令 → 本 VM → ask [`AgentService`] →
//! `CtrlOutcome` 自投落态（嵌入式回执，配对结构上成立）；挂载状态
//! （`pending_attach_submit`/`attached`）是**真值状态**，不再由信封边沿
//! 驱动；投影掉行的收缩（旧 `note_live`）折进 [`VmProjection`] 落地臂。

use std::path::PathBuf;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use arc_swap::ArcSwapOption;
use indexmap::{IndexMap, IndexSet};
use kameo::actor::{Actor, ActorRef, Spawn};
use kameo::error::{Infallible, SendError};
use kameo::mailbox;
use kameo::message::{Context, Message};

use crate::contract::{
    Attach, AttachOk, AttachReq, Close, CreateOk, CtrlOp, Create, Select, SessionId, SessionView,
};
use crate::pairing::TerminalSink;
use crate::service::AgentService;

/// actor 信箱容量（asset `VM_MAILBOX_BOUND` 同款：容量即失败边界）。
pub const VM_MAILBOX_BOUND: usize = 64;
/// 控制 ask 死线（对齐旧 `route: request timed out` 语义，workspace
/// `OP_TIMEOUT` 同款）。
pub const OP_TIMEOUT: Duration = Duration::from_secs(5);

// ---- 效果消息（VM → 主线程 watcher）----

/// 域侧需要界面做的动作（asset/workspace `VmEffect` 同款）。
#[derive(Debug, Clone)]
pub enum VmEffect {
    /// 失败提示（(路由键, 文案)）→ bus_health 红条（notice 链路；控制
    /// 失败路由键 = None，与旧 `push_notice(notices, None, …)` 逐字）。
    Notice(Option<String>, String),
}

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
}

/// 单域 actor 通路计数（fail-fast 即败 + ask 截止命中；BusHealth 采样源）。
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
/// 创建会话。
#[derive(Clone)]
pub struct VmCreate {
    pub root: PathBuf,
}
/// 关闭会话。`silent` = B2 清场语义（失败只落日志 —— 旧 fire-and-forget
/// 直发的等价, 不得新增 notice）。
#[derive(Clone)]
pub struct VmClose {
    pub id: SessionId,
    pub silent: bool,
}
/// attach 配对登记（sink 强引用由壳侧 `sinks` 表持有, S2 RAII 同旧）。
#[derive(Clone)]
pub struct VmAttach {
    pub id: SessionId,
    pub sink: ActorRef<TerminalSink>,
}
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
    Attach { id: SessionId, ok: AttachOk },
}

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
        log::info!("[notice] {text}");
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
pub(crate) fn vm_runtime() -> &'static tokio::runtime::Runtime {
    static RT: std::sync::OnceLock<tokio::runtime::Runtime> = std::sync::OnceLock::new();
    RT.get_or_init(|| {
        tokio::runtime::Builder::new_multi_thread()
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
        self.state.pending_attach_submit.retain(|id| live.contains(id));
        self.state.attached.retain(|id, _| live.contains(id));
        self.state.sessions_view = Some(view);
        self.touch();
    }
}

impl Message<VmSelect> for SessionsVM {
    type Reply = ();
    async fn handle(&mut self, msg: VmSelect, _ctx: &mut Context<Self, Self::Reply>) -> Self::Reply {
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
            let result = tokio::time::timeout(OP_TIMEOUT, agent.ask(Select(msg.0))).await;
            let outcome = match result {
                Ok(Ok(_)) => Ok(Outcome::Select),
                Ok(Err(SendError::HandlerError(e))) => Err(e.0),
                Ok(Err(_)) => Err("route: target not available".to_string()),
                Err(_) => Err("route: request timed out".to_string()),
            };
            let _ = me.tell(CtrlOutcome {
                op: CtrlOp::Select,
                outcome,
                silent: false,
            })
            .try_send();
        };
        let _guard = vm_runtime().enter();
        tokio::spawn(fut);
    }
}

impl Message<VmCreate> for SessionsVM {
    type Reply = ();
    async fn handle(&mut self, msg: VmCreate, _ctx: &mut Context<Self, Self::Reply>) -> Self::Reply {
        let Some(agent) = self.agent.clone() else {
            self.shared.notice(
                None,
                "创建会话失败: route: target not available".to_string(),
            );
            return;
        };
        let me = self.me.clone();
        let root = msg.root;
        let fut = async move {
            let result = tokio::time::timeout(
                OP_TIMEOUT,
                agent.ask(Create { root }),
            )
            .await;
            let outcome = match result {
                Ok(Ok(CreateOk(id))) => Ok(Outcome::Create(id)),
                Ok(Err(SendError::HandlerError(e))) => Err(e.0),
                Ok(Err(_)) => Err("route: target not available".to_string()),
                Err(_) => Err("route: request timed out".to_string()),
            };
            let _ = me.tell(CtrlOutcome {
                op: CtrlOp::Create,
                outcome,
                silent: false,
            })
            .try_send();
        };
        let _guard = vm_runtime().enter();
        tokio::spawn(fut);
    }
}

impl Message<VmClose> for SessionsVM {
    type Reply = ();
    async fn handle(&mut self, msg: VmClose, _ctx: &mut Context<Self, Self::Reply>) -> Self::Reply {
        let silent = msg.silent;
        let Some(agent) = self.agent.clone() else {
            if silent {
                log::warn!(
                    "清场 close 丢弃 (agent 缺位): {}",
                    msg.id.0
                );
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
            let result = tokio::time::timeout(OP_TIMEOUT, agent.ask(Close(id))).await;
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
        tokio::spawn(fut);
    }
}

impl Message<VmAttach> for SessionsVM {
    type Reply = ();
    async fn handle(&mut self, msg: VmAttach, _ctx: &mut Context<Self, Self::Reply>) -> Self::Reply {
        let Some(agent) = self.agent.clone() else {
            // attach 失败静默 (log::warn 落日志 —— 过渡期老后端会话
            // attach 必失败, 发 notice 会污染既有测试的 notice 断言)。
            log::warn!("attach 丢弃 (agent 缺位): {}", msg.id.0);
            return;
        };
        let me = self.me.clone();
        let id = msg.id;
        let sink = msg.sink;
        let fut = async move {
            let result = tokio::time::timeout(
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
        tokio::spawn(fut);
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
                // create 成功 → 待提交 attach 集 (对齐臂① 的状态源)
                self.state.pending_attach_submit.insert(id);
                self.state.successes.push(Op::Create);
                self.touch();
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
                log::warn!("清场 close 失败: {e}");
            }
            (Op::Close, Err(e)) => {
                self.shared.notice(None, format!("关闭会话失败: {e}"));
            }
            (Op::Attach, Ok(Outcome::Attach { id, ok })) => {
                self.state.attached.insert(id, ok);
                self.state.successes.push(Op::Attach);
                self.touch();
            }
            (Op::Attach, Err(e)) => {
                // attach 失败静默 (旧 on_event 同款: log::warn 不进 notice)
                log::warn!("attach 失败 (会话无 rpc 三件或已占用): {e}");
            }
            // 成功载荷与 op 不匹配 = 内部 bug, 以红条暴露不静默
            (op, Ok(other)) => {
                log::warn!("ctrl outcome 载荷错位: {op:?} {other:?}");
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
            (agent, shared.clone()),
            mailbox::bounded::<SessionsVM>(VM_MAILBOX_BOUND),
        );
        drop(_guard);
        Self { vm, shared }
    }

    /// 服务句柄换绑（实例重建路径: STATE_CHANGE→Available 臂; 同 id 幂等）。
    pub fn set_agent(&self, agent: Option<ActorRef<AgentService>>) -> bool {
        self.send(VmSetAgent(agent))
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
        std::mem::take(&mut *self.shared.effects.lock().expect("sessions effects poisoned"))
    }

    /// 观测计数快照（BusHealth 采样源）。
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

    /// 创建会话（`false` = 投递即败 —— 调用方点名回显, 旧 submit fail-fast 同位）。
    pub fn create(&self, root: PathBuf) -> bool {
        self.shared.c_op.fetch_add(1, Ordering::Relaxed);
        self.send(VmCreate { root })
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

    /// 取走 Select 在途目标（成功回执后消费）。
    pub fn take_pending_select(&self) -> Option<SessionId> {
        self.ask_sync(VmTakeSelect).flatten()
    }

    // ---- 测试缝 ----

    /// 注入会话投影（无头测试缝; 与 PushPort 直订同消息、同步落态）。
    pub fn set_sessions_for_test(&self, view: SessionView) -> bool {
        self.ask_sync(VmProjection(view)).map(|()| true).unwrap_or(false)
    }

    /// 同步 ask 缝（阻塞等 handler 落态 —— 旧"注入后立即读"的测试形态
    /// 保真; 破坏性读口 `wants_submit` 等生产同用 —— actor 在本域专用
    /// runtime, 调用方须在其外, gpui 主线程/测试线程满足）。
    fn ask_sync<M, R>(&self, msg: M) -> Option<R::Ok>
    where
        SessionsVM: Message<M, Reply = R>,
        M: Send + Clone + 'static,
        R: kameo::Reply + Send + 'static,
    {
        match vm_runtime().block_on(std::future::IntoFuture::into_future(self.vm.ask(msg))) {
            Ok(r) => Some(r),
            Err(_) => {
                self.shared.c_failed.fetch_add(1, Ordering::Relaxed);
                log::warn!("sessions vm ask failed; dropped");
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
                log::warn!("sessions vm mailbox full/stopped; command dropped");
                false
            }
        }
    }
}

#[cfg(test)]
mod tests {
    //! VM actor 用例（change agent-sessions-kameo-migration task 3.3）：
    //! 自 vml `domains/sessions.rs` 随迁的挂载状态机/回执配对断言 ——
    //! 断言期望值零改写; 驱动缝从 envelope 换命令/自投（例外记 tasks 5.1）。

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
                    project_root: PathBuf::from("/p"),
                    status: SessionStatus::Running,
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
        dom.ask_sync(outcome)
            .expect("回执落态 (actor 存活)");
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

    /// attach 失败静默（旧 on_event 同款: log::warn 不进 notice —— 过渡期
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
                dom.take_effects().iter().any(|e| matches!(e,
                    VmEffect::Notice(None, t) if t.contains("切换会话失败")
                        && t.contains("no such")))
            },
            "失败 notice 点名",
        );

        // create 成功 → successes + 提交集; select 成功 → pending_select 可取
        assert!(dom.create(PathBuf::from("/p-flow")));
        poll(
            &|| dom.snapshot().successes.contains(&CtrlOp::Create),
            "create 成功落账",
        );
        let created: Vec<SessionId> = dom.snapshot().pending_attach_submit.iter().copied().collect();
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
}
