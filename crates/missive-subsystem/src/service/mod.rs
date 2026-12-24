//! `MissiveService` — 书信域的 **kameo actor**（change
//! clean-batch-actor-migration design D5，模板对齐 `asset-subsystem::service`）。
//!
//! 状态单份归属服务端：存储（[`MissiveStore`]）是持久真值，`snapshot` 是
//! `new` / `processing` 的发布视图。GUI / debug 视图只持镜像（经
//! `MissivesChanged` typed tell 推达 VM actor），渲染时读版本化快照。
//!
//! ## actor 通路形态（clean-batch design D3/D5）
//!
//! - **写只在自身信箱顺序执行流**（kameo actor = 单写者逻辑执行流，无锁）；
//! - 入站 = typed 消息：`OpCall`（六操作 + **嵌入式回执通道** oneshot）/
//!   `GetState`、`GetChain` ask（链读 = `ctx.spawn` 延迟直答，走链在
//!   `spawn_blocking` 内）/ `WatchReq`、`SetWorkspaceReq` tell / `StoreDone`、
//!   `WorkspaceOpened` 自投；
//! - 出站 = oneshot 直答（**corr/requester 台账对本域退役**）+
//!   `MissivesChanged` tell（订阅者经 [`crate::contract::VmHandle`] 推口）；
//! - **有界信箱 fail-fast**：入口/自投一律 try-send，满即失败、不背压
//!   等待；唯一例外是自投回环（存储结果）——它是落地事实：短延时重投，
//!   终失败点名落日志（不留暗账）。
//!
//! ## 单 worker 纪律（design D5，spec 逐字保留）
//!
//! handler **只做分派与出站**；任何存储触摸都在 `app_core::tokio::spawn` →
//! `app_core::tokio::task::spawn_blocking` 内完成，结果经 `StoreDone` tell **回投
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
//! [`spawn_service`] 直起真实 actor（有界信箱 + **裸 spawn**，无链接/
//! 无 supervision 链 ⇒ kameo 自动 restart 结构上不存在）；handler panic
//! 被 kameo 收敛为 `ActorStopReason::Panicked` → crash 监视 `app_core::log::error`
//! 留痕 + `on_crash` 回调（登记件 `available → error`，**只上报不拉起**；
//! change `retire-router-vml` D2/D4）。

use std::path::PathBuf;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use crate::content;
use crate::contract::{
    ChainResult, ClaimReq, CompleteReq, CreateReq, DeleteReq, FinalizeReq, GetChain, GetState,
    MissiveEvents, MissiveInfo, MissiveSnapshot, MissivesChanged, OpCall, OpError, OpResult,
    ParsedRequest, SetWorkspaceReq, Status, UpdateReq, WatchReq, missive_actions,
};
use crate::store::{
    Missive, MissivePatch, MissiveStore, NewMissive, sqlite::SqliteStore, store_path,
};
use app_core::kameo::actor::{Actor, ActorRef, PreparedActor};
use app_core::kameo::error::{ActorStopReason, Infallible};
use app_core::kameo::mailbox;
use app_core::kameo::message::{Context, Message};
use app_core::kameo::reply::DelegatedReply;
use app_core::tokio::sync::oneshot;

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

/// 书信域服务 actor（信箱顺序执行流 = 唯一写者；同步簿记 + 异步回执）。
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
    subscriber: Option<Arc<dyn MissiveEvents>>,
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
    pub(crate) fn set_subscriber(&mut self, vm: Arc<dyn MissiveEvents>) {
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
        sub.push_missives(MissivesChanged(self.snapshot.clone()));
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
                app_core::log::error!("missive spawn_op without self_ref in production");
            }
            return;
        };
        app_core::tokio::spawn(async move {
            let outcome = app_core::tokio::task::spawn_blocking(move || {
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
                            app_core::log::warn!(
                                "missive store_done mailbox full; retry in {SELF_RETRY_DELAY:?}"
                            );
                            app_core::tokio::time::sleep(SELF_RETRY_DELAY).await;
                            pending = Some(msg);
                        } else {
                            // actor 已停（disable/重建间隙）：旧事实随实例消亡,
                            // 调用方截止时限会点名 —— 留痕, 不静默。
                            app_core::log::error!(
                                "missive store_done dropped: service actor stopped"
                            );
                        }
                    }
                }
            }
        });
    }

    fn on_create(&mut self, req: CreateReq, reply: Reply) {
        self.spawn_op(
            move |store| {
                // type 与 content 同构（1.4 收口）：先校验，失败不触库。
                content::validate(req.missive_type, &req.content).map_err(content_errors)?;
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
                        missive_type: req.missive_type,
                        from: req.from,
                        to: req.to,
                        from_session: req.from_session,
                        to_session: req.to_session,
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
                // content 改写按**现记录体裁**校验同构（1.4）：先取记录再落
                // 补丁，失败时记录不变。
                if let Some(new_content) = req.content.as_deref() {
                    let current = require(store, req.id)?;
                    content::validate(current.missive_type, new_content).map_err(content_errors)?;
                }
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
    pub(crate) fn on_watch(&mut self, vm: Arc<dyn MissiveEvents>) {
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
                app_core::log::error!("missive set_workspace without self_ref in production");
            }
            return;
        };
        app_core::tokio::spawn(async move {
            let outcome = app_core::tokio::task::spawn_blocking(open).await;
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
                            app_core::log::warn!(
                                "missive workspace_opened mailbox full; retry in {SELF_RETRY_DELAY:?}"
                            );
                            app_core::tokio::time::sleep(SELF_RETRY_DELAY).await;
                            pending = Some(msg);
                        } else {
                            app_core::log::error!(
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

impl Message<GetChain> for MissiveService {
    // kameo 0.22：链读走 `ctx.spawn` 延迟直答（change add-missive-chain-detail
    // D1）—— handler 立即返回，走链在 `spawn_blocking` 内完成（spec:
    // Message handler never blocks on storage），回执随 future 结算直答
    // ask 调用方；调用方自持截止时限（D7）。
    type Reply = DelegatedReply<Result<ChainResult, Infallible>>;
    async fn handle(&mut self, msg: GetChain, ctx: &mut Context<Self, Self::Reply>) -> Self::Reply {
        let Some(store) = self.store.clone() else {
            // 未绑定工作区（注册从未到达 / 开库失败）—— 显式错误，不空显
            return ctx.reply(Ok(Err(OpError::NoWorkspace)));
        };
        // 句柄在受理时克隆：读不改状态、无落地面 —— 回执反映受理时刻的
        // 存储（工作区在途切换不产生旧态残留，只影响本次回执的新鲜度）。
        let id = msg.id;
        ctx.spawn(async move {
            let outcome = app_core::tokio::task::spawn_blocking(move || {
                let mut guard = match store.lock() {
                    Ok(guard) => guard,
                    Err(_) => return Err(OpError::Store("store lock poisoned".into())),
                };
                walk_chain(&mut **guard, id)
            })
            .await;
            let result = match outcome {
                Ok(result) => result,
                Err(join) => Err(OpError::Store(format!("store task failed: {join}"))),
            };
            Ok(result)
        })
    }
}

impl Message<WatchReq> for MissiveService {
    type Reply = ();
    async fn handle(
        &mut self,
        msg: WatchReq,
        _ctx: &mut Context<Self, Self::Reply>,
    ) -> Self::Reply {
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
        let svc = MissiveService::new()
            .with_self_ref(me.clone())
            .with_gate(rx);
        let _join = prepared.spawn(svc);
        (me, tx)
    }
}

// ---------- 生命周期适配壳（装载/状态机/事件照旧） ----------

/// 直起（change `retire-router-vml` design D2）：唯一起动面。
///
/// - 有界信箱 `PreparedActor` + 裸 `handle.spawn`（无 supervision 链 ⇒
///   自动 restart 结构上不存在 —— 与工厂同款纪律, D3）；
/// - **crash 监视随 spawn 走**：`Panicked`/任务级 panic → `app_core::log::error`
///   留痕 + `on_crash()` 回调（登记件落 `error` —— **只上报不拉起**, D4）；
///   正常停止（kill/stop）与运行时取消（关窗）零动作；
/// - 装载期句柄登记（`messaging.attach_actor` + SPAWNED）随装配换代退役（D5）——
///   调用方（bootstrap）直持返回的 `ActorRef` 注入 VM。
pub fn spawn_service(
    handle: &app_core::tokio::runtime::Handle,
    on_crash: impl FnOnce() + Send + 'static,
) -> Result<ActorRef<MissiveService>, String> {
    let pair = mailbox::bounded::<MissiveService>(SERVICE_MAILBOX_BOUND);
    let prepared = PreparedActor::new(pair);
    let actor_ref = prepared.actor_ref().clone();
    let actor = MissiveService::new().with_self_ref(actor_ref.clone());
    handle.spawn(async move {
        let outcome = match prepared.run(actor).await {
            Ok((_, ActorStopReason::Panicked(err))) => Some(err),
            Err(err) if err.is_panic() => Some(err),
            _ => None, // 正常停 (kill/stop) / 运行时取消 (关窗) —— 零动作
        };
        if let Some(err) = outcome {
            let detail = err
                .with_str(str::to_string)
                .unwrap_or_else(|| format!("actor stopped: {:?}", err.reason()));
            app_core::log::error!("missive actor 异常终止: {detail}"); // 日志留痕 (spec: Crash)
            on_crash(); // 登记件落 error —— 只上报不拉起 (D4)
        }
    });
    Ok(actor_ref)
}

// ---------- 纯操作辅助（阻塞池内执行；测试可直接调用） ----------

fn store_error(error: crate::store::StoreError) -> OpError {
    OpError::Store(error.0)
}

/// content 校验失败 → 点名错误（全部字段错误拼一条，不丢后续违规处）。
fn content_errors(errors: Vec<app_core::schema::FieldError>) -> OpError {
    OpError::InvalidContent(
        errors
            .iter()
            .map(ToString::to_string)
            .collect::<Vec<_>>()
            .join("; "),
    )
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

/// 两头走链（add-missive-chain-detail design D1）：从任意成员沿 `prev`
/// 回溯到链头，再沿后继顺序走到链尾（线性链：每节点至多一个后继，
/// `PredecessorHasSuccessor` 写时守卫）。只在 `spawn_blocking` 内、持锁
/// 执行 —— handler 不碰存储。
///
/// 终止论证：插入时恒 `prev < id`（rowid 单调 + 前驱先存在）⇒ 回溯
/// 严格递减；后继唯一 ⇒ 前向严格递增 —— 双向必达端点。单调校验兜底
/// 外部篡改的存储（违例 = `Store` 显式错误，不死循环持锁）。
fn walk_chain(store: &mut dyn MissiveStore, id: i64) -> ChainResult {
    // 回溯收集到链头（自身缺失 = NotFound；祖先缺失 = PredecessorMissing）
    let mut chain: Vec<MissiveInfo> = Vec::new();
    let mut cursor = Some(id);
    while let Some(cid) = cursor {
        let Some(node) = store.get(cid).map_err(store_error)? else {
            return Err(if chain.is_empty() {
                OpError::NotFound(cid)
            } else {
                OpError::PredecessorMissing(cid)
            });
        };
        if let Some(prev) = node.prev
            && prev >= node.id
        {
            return Err(OpError::Store(format!(
                "chain predecessor {prev} of {cid} is not monotonic"
            )));
        }
        cursor = node.prev;
        chain.push(MissiveInfo::from(node));
    }
    chain.reverse(); // 链头在前（head → tail）

    // 从链头沿后继补齐到尾（线性链：至多一个后继）
    let mut tail = chain.last().expect("chain never empty").id;
    while let Some(next) = store.successor_of(tail).map_err(store_error)? {
        if next <= tail {
            return Err(OpError::Store(format!(
                "chain successor {next} of {tail} is not monotonic"
            )));
        }
        let node = store
            .get(next)
            .map_err(store_error)?
            .ok_or(OpError::NotFound(next))?;
        chain.push(MissiveInfo::from(node));
        tail = next;
    }
    Ok(chain)
}

impl From<Missive> for MissiveInfo {
    fn from(missive: Missive) -> Self {
        MissiveInfo {
            id: missive.id,
            title: missive.title,
            content: missive.content,
            missive_type: missive.missive_type,
            from: missive.from,
            to: missive.to,
            from_session: missive.from_session,
            to_session: missive.to_session,
            status: missive.status,
            solution: missive.solution,
            project: missive.project,
            prev: missive.prev,
            created_at: missive.created_at,
            updated_at: missive.updated_at,
            // 发布快照与链读回执的单一收口（D2）：两面同源携带按行
            // 构造的描述符（change add-handoff-to-implement 1.2）。
            actions: missive_actions(missive.missive_type, missive.status),
        }
    }
}

#[cfg(test)]
mod actor_tests;
#[cfg(test)]
mod tests;

/// `MissiveServicePort` 适配器（core 端口 trait ← kameo actor 句柄）。
#[derive(Clone)]
pub struct MissiveServiceAdapter(pub ActorRef<MissiveService>);

impl app_core::contract::missive::MissiveServicePort for MissiveServiceAdapter {
    fn ops(
        &self,
        op: app_core::contract::missive::ParsedRequest,
    ) -> app_core::contract::PortFuture<app_core::contract::missive::OpResult> {
        let svc = self.0.clone();
        Box::pin(async move {
            let (tx, rx) = app_core::tokio::sync::oneshot::channel();
            if svc.tell(OpCall { op, reply: tx }).try_send().is_err() {
                return Err(app_core::contract::missive::OpError::Store(
                    "missive service unreachable".into(),
                ));
            }
            rx.await.unwrap_or_else(|_| {
                Err(app_core::contract::missive::OpError::Store(
                    "op reply channel closed".into(),
                ))
            })
        })
    }
    fn get_state(
        &self,
    ) -> app_core::contract::PortFuture<
        Result<app_core::contract::missive::MissiveSnapshot, app_core::contract::missive::OpError>,
    > {
        let svc = self.0.clone();
        Box::pin(async move {
            match svc.ask(GetState).await {
                Ok(snap) => Ok(snap),
                Err(e) => Err(app_core::contract::missive::OpError::Store(format!(
                    "ask failed: {e}"
                ))),
            }
        })
    }
    fn get_chain(
        &self,
        id: i64,
    ) -> app_core::contract::PortFuture<app_core::contract::missive::ChainResult> {
        let svc = self.0.clone();
        Box::pin(async move {
            match svc.ask(GetChain { id }).await {
                Ok(chain) => chain,
                Err(e) => Err(app_core::contract::missive::OpError::Store(format!(
                    "ask failed: {e}"
                ))),
            }
        })
    }
    fn set_workspace(&self, workspace_dir: std::path::PathBuf) -> bool {
        self.0
            .tell(SetWorkspaceReq { workspace_dir })
            .try_send()
            .is_ok()
    }
}
