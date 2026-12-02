//! `MissiveService` — 书信域的进程内总线服务（change add-missive-service
//! design D1/D3/D5）。
//!
//! 状态单份归属服务端：存储（[`MissiveStore`]）是持久真值，`snapshot` 是
//! `new` / `processing` 的发布视图。GUI / debug 视图只持镜像（经
//! `missive.changed` tell 推达），渲染时读镜像。
//!
//! ## 单 worker 纪律（design D5）
//!
//! `handle()` 只做分派与出站；**任何存储触摸**都在
//! `messaging.spawn_task` → `tokio::task::spawn_blocking` 内完成，结果经
//! `missive.store_done` tell 回投自己再落地 —— 单 worker 不会被同步 SQLite
//! 独占（spec: Message handler never blocks on storage）。读操作同样走这条
//! 路：前驱校验需要读库，因此校验也在阻塞池内做。
//!
//! ## 不变量（design D3，服务端唯一执行点）
//!
//! - create 带 `prev`：前驱存在、状态 `PhaseDone`、且尚无后继（线性链）；
//! - finalize：仅尾节点（无后继）且 `PhaseDone → Done`；
//! - delete：仅 `Done`，沿 `prev` 级联删除整条链；
//! - 状态只进不退。
//!
//! debug 视图没有旁路 —— 它和 GUI/agent 走同一条 `validate → ask` 路径。

use std::path::PathBuf;
use std::sync::{Arc, Mutex};

use service_core::{Address, Corr, Envelope, Payload, Route, Service, ServiceCtx, ServiceFuture};

use crate::contract::{
    ClaimReq, CompleteReq, CreateReq, DeleteReq, FinalizeReq, KIND_CHANGED, KIND_CLAIM,
    KIND_COMPLETE, KIND_CREATE, KIND_DELETE, KIND_FINALIZE, KIND_GET_STATE, KIND_OP_REPLY,
    KIND_SET_WORKSPACE, KIND_STORE_DONE, KIND_UPDATE, KIND_WATCH, KIND_WORKSPACE_OPENED,
    MissiveInfo, MissiveSnapshot, MissivesChanged, OpError, OpResult, SetWorkspaceReq, Status,
    UpdateReq, WatchReq,
};
use crate::store::{
    Missive, MissivePatch, MissiveStore, NewMissive, sqlite::SqliteStore, store_path,
};

/// 共享存储句柄：一次只允许一个存储操作（SQLite 单连接）。
type SharedStore = Arc<Mutex<Box<dyn MissiveStore>>>;

/// 存储操作完成的回投载荷（`spawn_blocking` → tell 自己）。
struct StoreDone {
    /// 工作区代数：不匹配 = 该操作属于旧工作区，丢弃。
    seq: u64,
    /// 原始 ask 关联 id（None = tell/tell-only 调用）。
    corr: Option<Corr>,
    /// ask 的回复目标（`req.from.route()`）。
    requester: Option<Route>,
    /// 操作结果（成功时快照仍为 generation 0，由 handler 赋代数）。
    result: OpResult,
}

/// 工作区绑定完成的回投载荷。
struct WorkspaceOpened {
    seq: u64,
    store: Option<SharedStore>,
    missives: Vec<MissiveInfo>,
    finished: Vec<MissiveInfo>,
}

/// 书信域服务。
pub struct MissiveService {
    ctx: ServiceCtx,
    /// 当前绑定的工作区（None = 未绑定，写操作拒绝 `NoWorkspace`）。
    workspace: Option<PathBuf>,
    /// 当前存储句柄（工作区绑定完成前为空）。
    store: Option<SharedStore>,
    /// 发布视图（`new` / `processing`）。
    snapshot: MissiveSnapshot,
    /// 上次真正推送的 (活跃集, 历史集)（相等 = 不推 —— spec: Unchanged
    /// view publishes nothing）。
    last_published: Option<(Vec<MissiveInfo>, Vec<MissiveInfo>)>,
    /// 单订阅者（watch 握手记录，对齐 asset/solution）。
    watcher: Option<service_core::InstanceId>,
    /// 工作区代数：切换即 +1，在途结果按它丢弃。
    seq: u64,
}

impl MissiveService {
    /// 构造（工厂调用）。
    pub fn new(ctx: ServiceCtx) -> Self {
        Self {
            ctx,
            workspace: None,
            store: None,
            snapshot: MissiveSnapshot::default(),
            last_published: None,
            watcher: None,
            seq: 0,
        }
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

    // ---------- 出站 ----------

    /// 直接回执（handler 内、持有原信封时用）。
    fn reply_to(&self, env: &Envelope, result: OpResult) {
        if env.corr.is_some() {
            let _ = self
                .ctx
                .messaging
                .reply(env, KIND_OP_REPLY, Payload::new(result));
        }
    }

    /// 回投后再回执（只持 corr + 目标路由时用；与 `Messaging::reply` 同形：
    /// 带 corr 的信封经 Router 销账）。
    fn reply_after(&self, corr: Option<Corr>, requester: Option<&Route>, result: OpResult) {
        let (Some(corr), Some(requester)) = (corr, requester) else {
            return;
        };
        let env = Envelope {
            to: requester.clone(),
            from: Address::instance(self.ctx.instance),
            corr: Some(corr),
            kind: KIND_OP_REPLY,
            payload: Payload::new(result),
        };
        let _ = self.ctx.messaging.tell(env);
    }

    /// 视图变更事件（推 watcher；事件自带快照）。
    fn emit(&self) {
        let Some(watcher) = self.watcher else { return };
        let _ = self.ctx.messaging.tell(Envelope::new(
            Route::Instance(watcher),
            Address::instance(self.ctx.instance),
            KIND_CHANGED,
            Payload::new(MissivesChanged(self.snapshot.clone())),
        ));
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

    fn dispatch(&mut self, env: Envelope) {
        match env.kind {
            KIND_CREATE => self.on_create(&env),
            KIND_UPDATE => self.on_update(&env),
            KIND_CLAIM => self.on_claim(&env),
            KIND_COMPLETE => self.on_complete(&env),
            KIND_FINALIZE => self.on_finalize(&env),
            KIND_DELETE => self.on_delete(&env),
            KIND_GET_STATE => self.reply_to(&env, Ok(self.snapshot.clone())),
            KIND_WATCH => self.on_watch(&env),
            KIND_SET_WORKSPACE => self.on_set_workspace(&env),
            KIND_STORE_DONE => self.on_store_done(&env),
            KIND_WORKSPACE_OPENED => self.on_workspace_opened(&env),
            _ => {
                let _ = self.ctx.messaging.reject(&env);
            }
        }
    }

    /// 把一次存储操作交给阻塞池；结果 `tell` 回自己。
    fn spawn_op<F>(&mut self, env: &Envelope, work: F)
    where
        F: FnOnce(&mut dyn MissiveStore) -> OpResult + Send + 'static,
    {
        let Some(store) = self.store.clone() else {
            self.reply_to(env, Err(OpError::NoWorkspace));
            return;
        };
        let seq = self.seq;
        let corr = env.corr;
        let requester = env.corr.map(|_| env.from.route().clone());
        let messaging = Arc::clone(&self.ctx.messaging);
        let me = Route::Instance(self.ctx.instance);
        let from = Address::instance(self.ctx.instance);
        self.ctx.messaging.spawn_task(Box::pin(async move {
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
            let _ = messaging.tell(Envelope::new(
                me,
                from,
                KIND_STORE_DONE,
                Payload::new(StoreDone {
                    seq,
                    corr,
                    requester,
                    result,
                }),
            ));
        }));
    }

    fn on_create(&mut self, env: &Envelope) {
        let Ok(req) = env.downcast::<CreateReq>().cloned() else {
            let _ = self.ctx.messaging.reject(env);
            return;
        };
        self.spawn_op(env, move |store| {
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
        });
    }

    fn on_update(&mut self, env: &Envelope) {
        let Ok(req) = env.downcast::<UpdateReq>().cloned() else {
            let _ = self.ctx.messaging.reject(env);
            return;
        };
        self.spawn_op(env, move |store| {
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
        });
    }

    fn on_claim(&mut self, env: &Envelope) {
        let Ok(req) = env.downcast::<ClaimReq>().cloned() else {
            let _ = self.ctx.messaging.reject(env);
            return;
        };
        self.spawn_op(env, move |store| {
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
        });
    }

    fn on_complete(&mut self, env: &Envelope) {
        let Ok(req) = env.downcast::<CompleteReq>().cloned() else {
            let _ = self.ctx.messaging.reject(env);
            return;
        };
        self.spawn_op(env, move |store| {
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
        });
    }

    fn on_finalize(&mut self, env: &Envelope) {
        let Ok(req) = env.downcast::<FinalizeReq>().cloned() else {
            let _ = self.ctx.messaging.reject(env);
            return;
        };
        self.spawn_op(env, move |store| {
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
        });
    }

    fn on_delete(&mut self, env: &Envelope) {
        let Ok(req) = env.downcast::<DeleteReq>().cloned() else {
            let _ = self.ctx.messaging.reject(env);
            return;
        };
        self.spawn_op(env, move |store| {
            let missive = require(store, req.id)?;
            if missive.status != Status::Done {
                return Err(OpError::NotDone(req.id));
            }
            store.delete_chain(req.id).map_err(store_error)?;
            active_snapshot(store)
        });
    }

    fn on_watch(&mut self, env: &Envelope) {
        if env.downcast::<WatchReq>().is_err() {
            let _ = self.ctx.messaging.reject(env);
            return;
        }
        match *env.from.route() {
            Route::Instance(id) => {
                self.watcher = Some(id);
                // 握手先推当前快照（不参与"未变不推"判定）。
                self.emit();
            }
            _ => {
                let _ = self.ctx.messaging.reject(env);
            }
        }
    }

    /// 绑定/切换工作区：立即清场（视图不闪旧书信），阻塞池内开库迁移。
    fn on_set_workspace(&mut self, env: &Envelope) {
        let Ok(req) = env.downcast::<SetWorkspaceReq>().cloned() else {
            let _ = self.ctx.messaging.reject(env);
            return;
        };
        if self.workspace.as_deref() == Some(req.workspace_dir.as_path()) && self.store.is_some() {
            self.reply_to(env, Ok(self.snapshot.clone()));
            return;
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

        let messaging = Arc::clone(&self.ctx.messaging);
        let me = Route::Instance(self.ctx.instance);
        let from = Address::instance(self.ctx.instance);
        let dir = req.workspace_dir;
        self.ctx.messaging.spawn_task(Box::pin(async move {
            let outcome = tokio::task::spawn_blocking(move || {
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
            })
            .await;
            let (store, missives, finished) = match outcome {
                Ok(Ok((store, missives, finished))) => {
                    (Some(Arc::new(Mutex::new(store))), missives, finished)
                }
                // 打开失败：保持空视图（无存储 = 写操作回 NoWorkspace）。
                _ => (None, Vec::new(), Vec::new()),
            };
            let _ = messaging.tell(Envelope::new(
                me,
                from,
                KIND_WORKSPACE_OPENED,
                Payload::new(WorkspaceOpened {
                    seq,
                    store,
                    missives,
                    finished,
                }),
            ));
        }));
        self.reply_to(env, Ok(self.snapshot.clone()));
    }

    fn on_store_done(&mut self, env: &Envelope) {
        let Ok(done) = env.downcast::<StoreDone>() else {
            let _ = self.ctx.messaging.reject(env);
            return;
        };
        if done.seq != self.seq {
            // 旧工作区的在途操作：不落地、不发布；给调用方明确错误而非
            // 让它等 timeout。
            self.reply_after(
                done.corr,
                done.requester.as_ref(),
                Err(OpError::Store(
                    "workspace changed while the operation was in flight".into(),
                )),
            );
            return;
        }
        let corr = done.corr;
        let requester = done.requester.clone();
        match &done.result {
            Ok(snapshot) => {
                self.snapshot.generation += 1;
                self.snapshot.missives = snapshot.missives.clone();
                self.snapshot.finished = snapshot.finished.clone();
                self.publish();
                self.reply_after(corr, requester.as_ref(), Ok(self.snapshot.clone()));
            }
            Err(error) => {
                self.reply_after(corr, requester.as_ref(), Err(error.clone()));
            }
        }
    }

    fn on_workspace_opened(&mut self, env: &Envelope) {
        let Ok(opened) = env.downcast::<WorkspaceOpened>() else {
            let _ = self.ctx.messaging.reject(env);
            return;
        };
        if opened.seq != self.seq {
            return; // 已被更新的工作区 supersede
        }
        self.store = opened.store.clone();
        self.snapshot.generation += 1;
        self.snapshot.missives = opened.missives.clone();
        self.snapshot.finished = opened.finished.clone();
        self.publish();
    }
}

impl Service for MissiveService {
    fn start(&mut self) -> Result<(), String> {
        // 无外部依赖：存储随工作区绑定惰性打开（design D4 migration plan）。
        Ok(())
    }

    fn handle(&mut self, env: Envelope) -> ServiceFuture<'_> {
        self.dispatch(env);
        Box::pin(std::future::ready(()))
    }
}

/// 工厂（`ServiceOrigin::Internal` 编译期函数指针）。
pub fn missive_service_factory(ctx: ServiceCtx) -> Box<dyn Service> {
    Box::new(MissiveService::new(ctx))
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
