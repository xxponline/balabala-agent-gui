//! `MissiveService` — 书信域的 **kameo actor**（change
//! clean-batch-actor-migration design D5；状态机自旧 Envelope 驱动版
//! **原样搬壳**，模板对齐 `asset-service::service`）。
//!
//! 状态单份归属服务端：存储（[`MissiveStore`]）是持久真值，`snapshot` 是
//! `new` / `processing` 的发布视图。GUI / debug 视图只持镜像（经
//! `MissivesChanged` typed tell 推达 VM actor），渲染时读版本化快照。
//!
//! ## actor 通路形态（clean-batch design D3/D5）
//!
//! - **写只在自身信箱顺序执行流**（kameo actor = 单写者逻辑执行流，无锁）；
//! - 入站 = typed 消息：`OpCall`（六操作 + **嵌入式回执通道** oneshot）/
//!   `GetState` ask / `WatchReq`、`SetWorkspaceReq` tell / `StoreDone`、
//!   `WorkspaceOpened` 自投；
//! - 出站 = oneshot 直答（**corr/requester 台账对本域退役**）+
//!   `MissivesChanged` tell（订阅者经 [`crate::contract::VmHandle`] 推口）；
//! - **有界信箱 fail-fast**：入口/自投一律 try-send，满即失败、不背压
//!   等待；唯一例外是自投回环（存储结果）——它是落地事实：短延时重投，
//!   终失败点名落日志（不留暗账）。
//!
//! ## 单 worker 纪律（design D5，spec 逐字保留）
//!
//! handler **只做分派与出站**；任何存储触摸都在 `tokio::spawn` →
//! `tokio::task::spawn_blocking` 内完成，结果经 `StoreDone` tell **回投
//! 自己**再落地 —— 信箱不会被同步 SQLite 独占（spec: Message handler
//! never blocks on storage / Slow storage does not stall other requests）。
//! 操作回执经 `OpCall.reply` oneshot 在落地时直答（嵌入式回执通道，
//! clean-batch design D3 —— missive 与 cpp 共用同一模式件）。
//!
//! ## 不变量（design D3，服务端唯一执行点）
//!
//! - create 带 `prev`：前驱存在、状态 `PhaseDone`、且尚无后继（线性链）；
//! - finalize：仅尾节点（无后继）且 `PhaseDone → Done`；
//! - delete：仅 `Done`，沿 `prev` 级联删除整条链；
//! - 状态只进不退。
//!
//! debug 视图没有旁路 —— 它和 GUI/agent 走同一条 `validate → OpCall` 路径。
//!
//! ## 监督分工（对齐试点 D3/D11）
//!
//! [`missive_service_factory`] 产出**生命周期适配壳**：装载期把真实 actor
//! 交宿主 runtime **裸 spawn**（无链接/无 supervision 链 ⇒ kameo 自动
//! restart 结构上不存在）；handler panic 被 kameo 收敛为
//! `ActorStopReason::Panicked` —— 适配壳据此在 driver 任务内显式 panic，
//! 走既有 monitor 的 JoinErr 上报（`available → error`，**只上报不拉起**）。
//! 生命周期状态机与 `StateChange` 事件仍走既有通路。

use std::path::PathBuf;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use crate::contract::{
    ClaimReq, CompleteReq, CreateReq, DeleteReq, FinalizeReq, GetState, MissiveInfo,
    MissiveSnapshot, MissivesChanged, OpCall, OpError, OpResult, SetWorkspaceReq, Status,
    UpdateReq, VmHandle, WatchReq,
};
use crate::ops::ParsedRequest;
use crate::store::{
    Missive, MissivePatch, MissiveStore, NewMissive, sqlite::SqliteStore, store_path,
};
use kameo::actor::{Actor, ActorRef, PreparedActor};
use kameo::error::{ActorStopReason, Infallible};
use kameo::mailbox;
use kameo::message::{Context, Message};
use service_core::{Envelope, InstanceId, Service, ServiceCtx, ServiceFuture};
use tokio::sync::oneshot;

/// 自投回环满载时的重试延时（asset 同款；仅故障注入路径能走到 ——
/// 信箱 64 深，回环消息每操作至多一条在途）。
const SELF_RETRY_DELAY: Duration = Duration::from_millis(5);

/// actor 信箱容量（容量即失败边界，对齐 asset / 旧 outlet）。
pub const SERVICE_MAILBOX_BOUND: usize = 64;

/// 共享存储句柄：一次只允许一个存储操作（SQLite 单连接）。
type SharedStore = Arc<Mutex<Box<dyn MissiveStore>>>;

/// 操作回执通道（嵌入式回执通道，clean-batch design D3）。
type Reply = Option<oneshot::Sender<OpResult>>;

/// 存储操作完成的回投载荷（`spawn_blocking` → tell 自己）。
pub(crate) struct StoreDone {
    /// 工作区代数：不匹配 = 该操作属于旧工作区，丢弃。
    seq: u64,
    /// 操作结果（成功时快照仍为 generation 0，由 handler 赋代数）。
    result: OpResult,
    /// 原始调用方的回执通道（None = 无调用方等待）。
    reply: Reply,
}

/// 工作区绑定完成的回投载荷。
pub(crate) struct WorkspaceOpened {
    seq: u64,
    store: Option<SharedStore>,
    missives: Vec<MissiveInfo>,
    finished: Vec<MissiveInfo>,
}

/// 书信域服务 actor（信箱顺序执行流 = 唯一写者；同步簿记 + 异步回执，
/// 状态机语义逐字对齐旧 envelope 版）。
pub struct MissiveService {
    /// 当前绑定的工作区（None = 未绑定，写操作拒绝 `NoWorkspace`）。
    workspace: Option<PathBuf>,
    /// 当前存储句柄（工作区绑定完成前为空）。
    store: Option<SharedStore>,
    /// 发布视图（`new` / `processing`）。
    snapshot: MissiveSnapshot,
    /// 上次真正推送的 (活跃集, 历史集)（相等 = 不推 —— spec: Unchanged
    /// view publishes nothing）。
    last_published: Option<(Vec<MissiveInfo>, Vec<MissiveInfo>)>,
    /// 单订阅者（watch 握手记录的推口，对齐 asset）。
    subscriber: Option<VmHandle>,
    /// 工作区代数：切换即 +1，在途结果按它丢弃。
    seq: u64,
    /// 自身强引用（存储结果 fail-fast 回投自己信箱用）。缺位 = 无 runtime
    /// 的纯核驱动（状态机测试）：存储工作内联跑、结果直接落地。
    self_ref: Option<ActorRef<Self>>,
    /// 测试门闩（fail-fast 用例：首条 `Gate` 后停摆）。
    #[cfg(test)]
    pub(crate) gate_rx: Option<oneshot::Receiver<()>>,
}

impl MissiveService {
    /// 构造（纯核形态；工厂经 `with_self_ref` 接线）。
    pub fn new() -> Self {
        Self {
            workspace: None,
            store: None,
            snapshot: MissiveSnapshot::default(),
            last_published: None,
            subscriber: None,
            seq: 0,
            self_ref: None,
            #[cfg(test)]
            gate_rx: None,
        }
    }

    /// 接线自身引用（工厂/测试装配口）。
    pub(crate) fn with_self_ref(mut self, me: ActorRef<Self>) -> Self {
        self.self_ref = Some(me);
        self
    }

    /// 当前快照（回执与事件共用）。
    pub fn snapshot(&self) -> MissiveSnapshot {
        self.snapshot.clone()
    }

    /// 测试缝：直接安装存储（跳过工作区绑定）。
    #[cfg(test)]
    pub(crate) fn install_store(&mut self, store: Box<dyn MissiveStore>) {
        self.store = Some(Arc::new(Mutex::new(store)));
        self.workspace = Some(PathBuf::from("/test-workspace"));
        self.snapshot = MissiveSnapshot::default();
        self.last_published = None;
        self.seq += 1;
    }

    /// 测试缝：直注订阅者（跳过握手消息）。
    #[cfg(test)]
    #[allow(dead_code)]
    pub(crate) fn set_subscriber(&mut self, vm: VmHandle) {
        self.subscriber = Some(vm);
    }

    /// 测试门闩注入（fail-fast 用例）。
    #[cfg(test)]
    pub(crate) fn with_gate(mut self, rx: oneshot::Receiver<()>) -> Self {
        self.gate_rx = Some(rx);
        self
    }

    // ---------- 出站 ----------

    /// 回执直答（嵌入式通道；接收端已走 = 静默弃）。
    fn answer(reply: Reply, result: OpResult) {
        if let Some(tx) = reply {
            let _ = tx.send(result);
        }
    }

    /// 视图变更事件（推订阅者；事件自带快照；无订阅者不发）。
    fn emit(&self) {
        let Some(sub) = &self.subscriber else { return };
        sub.0.push(MissivesChanged(self.snapshot.clone()));
    }

    /// 发布（两个集合都相等则零消息）。
    fn publish(&mut self) {
        let current = (
            self.snapshot.missives.clone(),
            self.snapshot.finished.clone(),
        );
        if self.last_published.as_ref() == Some(&current) {
            return;
        }
        self.last_published = Some(current);
        self.emit();
    }

    // ---------- 分派 ----------

    /// 结构化操作入口（`OpCall` handler 的直驱口；测试同用）。
    pub(crate) fn on_op(&mut self, op: ParsedRequest, reply: Reply) {
        match op {
            ParsedRequest::Create(req) => self.on_create(req, reply),
            ParsedRequest::Update(req) => self.on_update(req, reply),
            ParsedRequest::Claim(req) => self.on_claim(req, reply),
            ParsedRequest::Complete(req) => self.on_complete(req, reply),
            ParsedRequest::Finalize(req) => self.on_finalize(req, reply),
            ParsedRequest::Delete(req) => self.on_delete(req, reply),
        }
    }

    /// 把一次存储操作交给阻塞池；结果 `tell` 回自己（fail-fast 重投留痕）。
    ///
    /// `self_ref` 缺位 = 无 runtime 的纯核驱动（测试）：存储工作内联跑、
    /// 结果直接落地 —— 状态机语义与 actor 通路逐字一致，offload 只是
    /// 运输层差异（慢存储不阻塞信箱的钉在 `actor_tests` 真 actor 上验）。
    fn spawn_op<F>(&mut self, work: F, reply: Reply)
    where
        F: FnOnce(&mut dyn MissiveStore) -> OpResult + Send + 'static,
    {
        let Some(store) = self.store.clone() else {
            Self::answer(reply, Err(OpError::NoWorkspace));
            return;
        };
        let seq = self.seq;
        let Some(me) = self.self_ref.clone() else {
            #[cfg(test)]
            {
                let result = match store.lock() {
                    Ok(mut guard) => work(&mut **guard),
                    Err(_) => Err(OpError::Store("store lock poisoned".into())),
                };
                self.on_store_done(StoreDone { seq, result, reply });
            }
            #[cfg(not(test))]
            {
                let _ = (store, work, reply);
                log::error!("missive spawn_op without self_ref in production");
            }
            return;
        };
        tokio::spawn(async move {
            let outcome = tokio::task::spawn_blocking(move || {
                let mut guard = match store.lock() {
                    Ok(guard) => guard,
                    Err(_) => return Err(OpError::Store("store lock poisoned".into())),
                };
                work(&mut **guard)
            })
            .await;
            let result = match outcome {
                Ok(result) => result,
                Err(join) => Err(OpError::Store(format!("store task failed: {join}"))),
            };
            // 回投 = 对自己的 typed tell（fail-fast 入口）。满载 ≠ 丢弃：
            // 这是落地事实 —— 短延时重投, 终失败点名落日志。
            let mut pending = Some(StoreDone { seq, result, reply });
            while let Some(msg) = pending.take() {
                match me.tell(msg).try_send() {
                    Ok(()) => break,
                    Err(e) => {
                        let msg = e.msg().expect("MailboxFull carries the message back");
                        if me.is_alive() {
                            log::warn!(
                                "missive store_done mailbox full; retry in {SELF_RETRY_DELAY:?}"
                            );
                            tokio::time::sleep(SELF_RETRY_DELAY).await;
                            pending = Some(msg);
                        } else {
                            // actor 已停（disable/重建间隙）：旧事实随实例消亡,
                            // 调用方截止时限会点名 —— 留痕, 不静默。
                            log::error!("missive store_done dropped: service actor stopped");
                        }
                    }
                }
            }
        });
    }

    fn on_create(&mut self, req: CreateReq, reply: Reply) {
        self.spawn_op(
            move |store| {
                if let Some(prev) = req.prev {
                    let Some(predecessor) = store.get(prev).map_err(store_error)? else {
                        return Err(OpError::PredecessorMissing(prev));
                    };
                    if predecessor.status != Status::PhaseDone {
                        return Err(OpError::PredecessorNotPhaseDone {
                            id: prev,
                            status: predecessor.status,
                        });
                    }
                    if store.successor_of(prev).map_err(store_error)?.is_some() {
                        return Err(OpError::PredecessorHasSuccessor(prev));
                    }
                }
                store
                    .create(NewMissive {
                        title: req.title,
                        content: req.content,
                        from: req.from,
                        to: req.to,
                        solution: req.solution,
                        project: req.project,
                        prev: req.prev,
                    })
                    .map_err(store_error)?;
                active_snapshot(store)
            },
            reply,
        );
    }

    fn on_update(&mut self, req: UpdateReq, reply: Reply) {
        self.spawn_op(
            move |store| {
                let patch = MissivePatch {
                    title: req.title,
                    content: req.content,
                    from: req.from,
                    to: req.to,
                    solution: req.solution,
                    project: req.project,
                };
                let updated = store.update(req.id, patch).map_err(store_error)?;
                if updated.is_none() {
                    return Err(OpError::NotFound(req.id));
                }
                active_snapshot(store)
            },
            reply,
        );
    }

    fn on_claim(&mut self, req: ClaimReq, reply: Reply) {
        self.spawn_op(
            move |store| {
                let missive = require(store, req.id)?;
                if missive.status != Status::New {
                    return Err(OpError::IllegalTransition {
                        id: req.id,
                        from: missive.status,
                        to: Status::Processing,
                    });
                }
                store
                    .set_status(req.id, Status::Processing)
                    .map_err(store_error)?;
                active_snapshot(store)
            },
            reply,
        );
    }

    fn on_complete(&mut self, req: CompleteReq, reply: Reply) {
        self.spawn_op(
            move |store| {
                let missive = require(store, req.id)?;
                if !missive.status.can_move_to(Status::PhaseDone) {
                    return Err(OpError::IllegalTransition {
                        id: req.id,
                        from: missive.status,
                        to: Status::PhaseDone,
                    });
                }
                store
                    .set_status(req.id, Status::PhaseDone)
                    .map_err(store_error)?;
                active_snapshot(store)
            },
            reply,
        );
    }

    fn on_finalize(&mut self, req: FinalizeReq, reply: Reply) {
        self.spawn_op(
            move |store| {
                let missive = require(store, req.id)?;
                if missive.status != Status::PhaseDone {
                    return Err(OpError::IllegalTransition {
                        id: req.id,
                        from: missive.status,
                        to: Status::Done,
                    });
                }
                if store.successor_of(req.id).map_err(store_error)?.is_some() {
                    return Err(OpError::NotTail(req.id));
                }
                store
                    .set_status(req.id, Status::Done)
                    .map_err(store_error)?;
                active_snapshot(store)
            },
            reply,
        );
    }

    fn on_delete(&mut self, req: DeleteReq, reply: Reply) {
        self.spawn_op(
            move |store| {
                let missive = require(store, req.id)?;
                if missive.status != Status::Done {
                    return Err(OpError::NotDone(req.id));
                }
                store.delete_chain(req.id).map_err(store_error)?;
                active_snapshot(store)
            },
            reply,
        );
    }

    /// 订阅握手：记推口 + 先推当前快照（不参与"未变不推"判定）。
    pub(crate) fn on_watch(&mut self, vm: VmHandle) {
        self.subscriber = Some(vm);
        self.emit();
    }

    /// 绑定/切换工作区：立即清场（视图不闪旧书信），阻塞池内开库迁移。
    pub(crate) fn on_set_workspace(&mut self, req: SetWorkspaceReq) {
        if self.workspace.as_deref() == Some(req.workspace_dir.as_path()) && self.store.is_some() {
            return; // 同值零动作（服务侧去重，VM 侧另有一道）
        }
        self.seq += 1;
        let seq = self.seq;
        self.workspace = Some(req.workspace_dir.clone());
        self.store = None;
        self.snapshot.generation += 1;
        self.snapshot.missives.clear();
        self.snapshot.finished.clear();
        self.last_published = None;
        self.emit();

        let dir = req.workspace_dir;
        let open = move || {
            let path = store_path(&dir);
            let mut store = SqliteStore::open(&path)?;
            let missives: Vec<MissiveInfo> = store
                .list_active()?
                .into_iter()
                .map(MissiveInfo::from)
                .collect();
            let finished: Vec<MissiveInfo> = store
                .list_finished()?
                .into_iter()
                .map(MissiveInfo::from)
                .collect();
            let boxed: Box<dyn MissiveStore> = Box::new(store);
            Ok::<_, crate::store::StoreError>((boxed, missives, finished))
        };
        let Some(me) = self.self_ref.clone() else {
            // 纯核驱动（测试）：内联开库、直接落地。
            #[cfg(test)]
            {
                let (store, missives, finished) = match open() {
                    Ok((store, missives, finished)) => {
                        (Some(Arc::new(Mutex::new(store))), missives, finished)
                    }
                    _ => (None, Vec::new(), Vec::new()),
                };
                self.on_workspace_opened(WorkspaceOpened {
                    seq,
                    store,
                    missives,
                    finished,
                });
            }
            #[cfg(not(test))]
            {
                let _ = open;
                log::error!("missive set_workspace without self_ref in production");
            }
            return;
        };
        tokio::spawn(async move {
            let outcome = tokio::task::spawn_blocking(open).await;
            let (store, missives, finished) = match outcome {
                Ok(Ok((store, missives, finished))) => {
                    (Some(Arc::new(Mutex::new(store))), missives, finished)
                }
                // 打开失败：保持空视图（无存储 = 写操作回 NoWorkspace）。
                _ => (None, Vec::new(), Vec::new()),
            };
            let mut pending = Some(WorkspaceOpened {
                seq,
                store,
                missives,
                finished,
            });
            while let Some(msg) = pending.take() {
                match me.tell(msg).try_send() {
                    Ok(()) => break,
                    Err(e) => {
                        let msg = e.msg().expect("MailboxFull carries the message back");
                        if me.is_alive() {
                            log::warn!(
                                "missive workspace_opened mailbox full; retry in {SELF_RETRY_DELAY:?}"
                            );
                            tokio::time::sleep(SELF_RETRY_DELAY).await;
                            pending = Some(msg);
                        } else {
                            log::error!(
                                "missive workspace_opened dropped: service actor stopped"
                            );
                        }
                    }
                }
            }
        });
    }

    /// 存储操作完成回投：seq 守卫 → 落地/拒绝 → 回执直答。
    pub(crate) fn on_store_done(&mut self, done: StoreDone) {
        if done.seq != self.seq {
            // 旧工作区的在途操作：不落地、不发布；给调用方明确错误而非
            // 让它等 timeout。
            Self::answer(
                done.reply,
                Err(OpError::Store(
                    "workspace changed while the operation was in flight".into(),
                )),
            );
            return;
        }
        match done.result {
            Ok(snapshot) => {
                self.snapshot.generation += 1;
                self.snapshot.missives = snapshot.missives;
                self.snapshot.finished = snapshot.finished;
                self.publish();
                Self::answer(done.reply, Ok(self.snapshot.clone()));
            }
            Err(error) => {
                Self::answer(done.reply, Err(error));
            }
        }
    }

    /// 工作区绑定完成回投：seq 守卫 → 装存储 + 落地 + 发布。
    pub(crate) fn on_workspace_opened(&mut self, opened: WorkspaceOpened) {
        if opened.seq != self.seq {
            return; // 已被更新的工作区 supersede
        }
        self.store = opened.store;
        self.snapshot.generation += 1;
        self.snapshot.missives = opened.missives;
        self.snapshot.finished = opened.finished;
        self.publish();
    }
}

impl Default for MissiveService {
    fn default() -> Self {
        Self::new()
    }
}

impl Actor for MissiveService {
    type Args = Self;
    type Error = Infallible;

    // 无外部依赖要拉起（存储随工作区绑定惰性打开）; 裸 on_start 直通。
    async fn on_start(args: Self::Args, _: ActorRef<Self>) -> Result<Self, Self::Error> {
        Ok(args)
    }
}

// ---------- typed 消息处理 ----------

impl Message<OpCall> for MissiveService {
    type Reply = ();
    async fn handle(&mut self, msg: OpCall, _ctx: &mut Context<Self, Self::Reply>) -> Self::Reply {
        self.on_op(msg.op, Some(msg.reply));
    }
}

impl Message<GetState> for MissiveService {
    type Reply = Result<MissiveSnapshot, Infallible>;
    async fn handle(
        &mut self,
        _msg: GetState,
        _ctx: &mut Context<Self, Self::Reply>,
    ) -> Self::Reply {
        Ok(self.snapshot())
    }
}

impl Message<WatchReq> for MissiveService {
    type Reply = ();
    async fn handle(&mut self, msg: WatchReq, _ctx: &mut Context<Self, Self::Reply>) -> Self::Reply {
        self.on_watch(msg.vm);
    }
}

impl Message<SetWorkspaceReq> for MissiveService {
    type Reply = ();
    async fn handle(
        &mut self,
        msg: SetWorkspaceReq,
        _ctx: &mut Context<Self, Self::Reply>,
    ) -> Self::Reply {
        self.on_set_workspace(msg);
    }
}

impl Message<StoreDone> for MissiveService {
    type Reply = ();
    async fn handle(
        &mut self,
        msg: StoreDone,
        _ctx: &mut Context<Self, Self::Reply>,
    ) -> Self::Reply {
        self.on_store_done(msg);
    }
}

impl Message<WorkspaceOpened> for MissiveService {
    type Reply = ();
    async fn handle(
        &mut self,
        msg: WorkspaceOpened,
        _ctx: &mut Context<Self, Self::Reply>,
    ) -> Self::Reply {
        self.on_workspace_opened(msg);
    }
}

/// 测试门闩：首条 `Gate` 后 park 执行流（发送端 drop 才放行）——
/// fail-fast / ask 超时用例的确定性挂起源（asset 同款）。
#[cfg(test)]
#[derive(Clone)]
pub(crate) struct Gate;

#[cfg(test)]
impl Message<Gate> for MissiveService {
    type Reply = ();
    async fn handle(&mut self, _msg: Gate, _ctx: &mut Context<Self, Self::Reply>) -> Self::Reply {
        if let Some(rx) = self.gate_rx.take() {
            let _ = rx.await; // park 住执行流, 制造真实积压
        }
    }
}

/// 信箱灌满钉：无副作用 tell, 只占容量。
#[cfg(test)]
#[derive(Clone)]
#[allow(dead_code)]
pub(crate) struct Fill(pub u32);

#[cfg(test)]
impl Message<Fill> for MissiveService {
    type Reply = ();
    async fn handle(&mut self, _msg: Fill, _ctx: &mut Context<Self, Self::Reply>) -> Self::Reply {}
}

// ---------- 装载期句柄登记（VM 转口取用 / 测试查句柄） ----------

/// 工厂起出的 actor 句柄（按 InstanceId）：适配壳 drop 即摘。
static SPAWNED: std::sync::LazyLock<
    std::sync::Mutex<std::collections::HashMap<InstanceId, ActorRef<MissiveService>>>,
> = std::sync::LazyLock::new(|| std::sync::Mutex::new(std::collections::HashMap::new()));

/// 查已装载实例的 actor 句柄（未装载/已停用 → `None`）。
pub fn missive_actor_for(instance: InstanceId) -> Option<ActorRef<MissiveService>> {
    SPAWNED
        .lock()
        .expect("missive actor registry poisoned")
        .get(&instance)
        .cloned()
}

#[cfg(test)]
impl MissiveService {
    /// 裸起一个已接线自身引用的服务 actor（有界信箱, 工厂同款；
    /// 需 ambient tokio 上下文）。
    #[allow(dead_code)]
    pub(crate) fn spawn_bridged() -> ActorRef<Self> {
        let pair = mailbox::bounded::<MissiveService>(SERVICE_MAILBOX_BOUND);
        let prepared = PreparedActor::new(pair);
        let me = prepared.actor_ref().clone();
        let svc = MissiveService::new().with_self_ref(me.clone());
        let _join = prepared.spawn(svc);
        me
    }

    /// 门闩版直注：首条 `Gate` 后停摆（发送端交调用方）。
    pub(crate) fn spawn_bridged_gated() -> (ActorRef<Self>, oneshot::Sender<()>) {
        let (tx, rx) = oneshot::channel();
        let pair = mailbox::bounded::<MissiveService>(SERVICE_MAILBOX_BOUND);
        let prepared = PreparedActor::new(pair);
        let me = prepared.actor_ref().clone();
        let svc = MissiveService::new().with_self_ref(me.clone()).with_gate(rx);
        let _join = prepared.spawn(svc);
        (me, tx)
    }
}

// ---------- 生命周期适配壳（装载/状态机/事件照旧） ----------

/// 从 `ServiceCtx::runtime_token` 取宿主运行时句柄（asset 同款路线甲纪律）。
fn runtime_handle(ctx: &ServiceCtx) -> Option<tokio::runtime::Handle> {
    let ptr = ctx.runtime_token.handle_ptr();
    if ptr.is_null() {
        return None;
    }
    // SAFETY: 宿主保证指针指向存活的 `tokio::runtime::Handle`；两侧同
    // rustc / 同 tokio 版本 / 同 target（"一起编译"前提）。
    let handle: &tokio::runtime::Handle = unsafe { &*(ptr as *const tokio::runtime::Handle) };
    Some(handle.clone())
}

/// 适配壳：Supervisor 装载流程 ↔ kameo actor 的接缝（asset 同款）。
/// missive 域**无 envelope 数据面**：残留信封显式丢弃, 绝不静默转发。
pub struct MissiveServiceAdapter {
    actor: ActorRef<MissiveService>,
    #[allow(dead_code)]
    instance: InstanceId,
}

impl Service for MissiveServiceAdapter {
    fn start(&mut self) -> Result<(), String> {
        // 无外部依赖要拉起 — 存储随工作区绑定惰性打开。
        Ok(())
    }

    fn handle(&mut self, env: Envelope) -> ServiceFuture<'_> {
        let _ = env;
        Box::pin(std::future::ready(()))
    }
}

/// 工厂（`ServiceOrigin::Internal` 编译期函数指针）。装载流程 / Supervisor
/// 状态机 / `StateChange` 事件全部照旧，变的只是数据消息的道。
pub fn missive_service_factory(ctx: ServiceCtx) -> Box<dyn Service> {
    let handle = runtime_handle(&ctx).expect("missive factory requires the host layer runtime");
    // 有界信箱 = fail-fast 边界；裸 prepare = 无 supervision 链。
    let pair = mailbox::bounded::<MissiveService>(SERVICE_MAILBOX_BOUND);
    let prepared = PreparedActor::new(pair);
    let actor_ref = prepared.actor_ref().clone();
    let service = MissiveService::new().with_self_ref(actor_ref.clone());
    // actor 生命周期交 `Messaging::spawn_task`（自带 crash 监视）：
    // handler panic 被 kameo 收敛为 `Panicked` 终态（不重启）—— 本 future
    // **重放**为任务 panic → monitor 的 JoinErr → supervisor 落 `error`
    // （唯一恢复权威, 只上报不拉起）。
    let run = async move {
        let _ = &handle;
        let replay = match prepared.run(service).await {
            Ok((_, ActorStopReason::Panicked(err))) => Some(err),
            Err(err) => Some(err),
            _ => None,
        };
        if let Some(err) = replay {
            if err.is_panic() {
                let detail = err
                    .with_str(str::to_string)
                    .unwrap_or_else(|| format!("actor stopped: {:?}", err.reason()));
                panic!("missive actor panicked: {detail}");
            }
        }
    };
    // 句柄入本实例槽（manager.actor_handle::<MissiveService> 读回）——
    // VM 侧拿 typed 句柄的正路（无全局表, 并行 manager 互不串扰）。
    ctx.messaging
        .attach_actor(std::sync::Arc::new(actor_ref.clone()));
    let actor_ref_for_reg = actor_ref.clone();
    ctx.messaging.spawn_task(Box::pin(run));
    SPAWNED
        .lock()
        .expect("missive actor registry poisoned")
        .insert(ctx.instance, actor_ref_for_reg);
    Box::new(MissiveServiceAdapter {
        actor: actor_ref,
        instance: ctx.instance,
    })
}

impl Drop for MissiveServiceAdapter {
    fn drop(&mut self) {
        // retry 重建 = 新工厂调用重登；旧壳离场前摘句柄, 不留悬引用。
        SPAWNED
            .lock()
            .expect("missive actor registry poisoned")
            .remove(&self.instance);
        // 适配壳离场即停 actor（kill：立即中止, 无 supervision ⇒ 不会复活）。
        self.actor.kill();
    }
}

// ---------- 纯操作辅助（阻塞池内执行；测试可直接调用） ----------

fn store_error(error: crate::store::StoreError) -> OpError {
    OpError::Store(error.0)
}

fn require(store: &mut dyn MissiveStore, id: i64) -> Result<Missive, OpError> {
    store
        .get(id)
        .map_err(store_error)?
        .ok_or(OpError::NotFound(id))
}

/// 读取两个面（活跃 / 历史）并构造快照（generation = 0，由 handler 赋值）。
fn active_snapshot(store: &mut dyn MissiveStore) -> OpResult {
    let missives = store.list_active().map_err(store_error)?;
    let finished = store.list_finished().map_err(store_error)?;
    Ok(MissiveSnapshot {
        missives: missives.into_iter().map(MissiveInfo::from).collect(),
        finished: finished.into_iter().map(MissiveInfo::from).collect(),
        generation: 0,
    })
}

impl From<Missive> for MissiveInfo {
    fn from(missive: Missive) -> Self {
        MissiveInfo {
            id: missive.id,
            title: missive.title,
            content: missive.content,
            from: missive.from,
            to: missive.to,
            status: missive.status,
            solution: missive.solution,
            project: missive.project,
            prev: missive.prev,
            created_at: missive.created_at,
            updated_at: missive.updated_at,
        }
    }
}

#[cfg(test)]
mod tests;
#[cfg(test)]
mod actor_tests;