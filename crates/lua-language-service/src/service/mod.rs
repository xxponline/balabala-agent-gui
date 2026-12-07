//! `LuaIndexService` — Lua 索引域的 **kameo actor**（change
//! clean-batch-actor-migration design D2 **分块自投**定型；状态机自旧
//! worker 线程版**原样搬壳**，模板对齐 `asset-service::service`）。
//!
//! ## 分块自投（design D2 —— 信箱即 job 队列）
//!
//! 旧形态的 worker 线程 + `mpsc::Job` + `Arc<RwLock<ServiceState>>` 全部
//! 退役：actor 信箱顺序执行流 = 唯一写者，状态即 actor 字段（无锁）。
//! 长任务拆成有界 handler 消息流，每段自带代际检查点：
//!
//! ```text
//! SetRoots ask: 同步半边 (gen_id++ / 清后端 / 即刻推) --> 受理即回执
//!               spawn_blocking(create_backend) --> 回投 BackendBuilt{gen_id}
//! BackendBuilt: gen_id 比对, 装入后端, 自投 IndexChunk{gen_id, files}
//! IndexChunk:   gen_id 比对, 喂 <=32 文件, 节流推, 自投下一块
//!               (喂完 --> elapsed 推 + 自投 DiagChunk)
//! DiagChunk:    gen_id 比对, 逐文件诊断, 自投下一文件
//!               (扫完 --> 落诊断 + Idle 翻转必推)
//! Search ask:   直读 actor 内后端 -- 信箱里插在两块之间
//! ```
//!
//! **部分可见性粒度逐字保留**：今天搜索最坏等一记批写锁；迁后最坏等
//! 一个 chunk handler（spec: 读方看到已索引部分状态、不等待整轮）。
//! 代际守卫逐段原样 —— 新注入使陈旧消息在下一个 handler 入口丢弃，
//! 陈旧诊断收集随消息丢弃（spec: 全量替换 + abort stale run）。
//!
//! ## 单 worker 纪律（不变）
//!
//! 重活（create_backend = init_std_lib + fs 收集）经 `tokio::spawn` →
//! `spawn_blocking` 离载；chunk/diag 内联在 handler 跑（有界 CPU，等价
//! 今天的锁粒度）。自投回环 fail-fast：满即短延时重投、终失败点名落
//! 日志（落地事实不静默丢）。
//!
//! ## 推送（design D4，逐字保留）
//!
//! phase/roots 翻转必推，进度 ≥1s 节流（[`push_due`] 纯函数可注入时钟），
//! 快照带内直推订阅者推口；未握手不推也不记钟。

use std::path::PathBuf;
use std::sync::Arc;
use std::time::{Duration, Instant};

use crate::contract::{
    GetState, IndexChanged, IndexSnapshot, OpResult, SearchHits, SearchReq, SetRootsReq, VmHandle,
    WatchReq,
};
use crate::service::backend::{Backend, SourceFile, create_backend};
use crate::types::{IndexPhase, IndexStatus, LuaDiagnostic};
use kameo::actor::{Actor, ActorRef, PreparedActor};
use kameo::error::{ActorStopReason, Infallible};
use kameo::mailbox;
use kameo::message::{Context, Message};
use service_core::{Envelope, InstanceId, Service, ServiceCtx, ServiceFuture};

/// 索引引擎（service 块专属：换后端缝，公开面不出后端类型）。
pub(crate) mod backend;

/// 分批喂文件的批大小: 每块一个 handler — 读方最坏等一块（design D2，
/// 等价旧"每批一记短写锁"粒度）。
const CHUNK: usize = 32;

/// 进度推送间隔 (design D4): phase/roots 翻转必推, 进度至多 1/s。
const PUSH_INTERVAL: Duration = Duration::from_secs(1);

/// 自投回环满载时的重试延时（asset 同款）。
const SELF_RETRY_DELAY: Duration = Duration::from_millis(5);

/// actor 信箱容量（容量即失败边界，对齐 asset/missive）。
pub const SERVICE_MAILBOX_BOUND: usize = 64;

/// 分块自投消息（信箱即旧 job 队列；每段自带代际）。
pub(crate) enum ReindexMsg {
    /// 建后端完成（offload 回投）。
    BackendBuilt {
        gen_id: u64,
        result: Result<(Box<dyn Backend>, Vec<SourceFile>), String>,
    },
    /// 喂文件块（≤CHUNK 在 handler 内联，剩余随消息流转）。
    IndexChunk { gen_id: u64, files: Vec<SourceFile> },
    /// 诊断扫描块（逐文件，已收集部分随消息流转 —— 中止即丢弃）。
    DiagChunk {
        gen_id: u64,
        targets: Vec<PathBuf>,
        next: usize,
        collected: Vec<LuaDiagnostic>,
    },
}

/// lua 索引域服务 actor（信箱顺序执行流 = 唯一写者；状态机语义逐字
/// 对齐旧 worker 版）。
pub struct LuaIndexService {
    /// 当前后端; `None` = 无 workspace (查询返回空 — spec: no workspace)。
    backend: Option<Box<dyn Backend>>,
    /// 对外状态快照。
    status: IndexStatus,
    /// 最近一次成功落定的诊断 (陈旧 sweep 永不覆盖 — 代际守卫)。
    diagnostics: Vec<LuaDiagnostic>,
    /// 注入代际: 每次注入递增; 各 handler 入口比对, 不符即弃。
    generation: u64,
    /// 视图订阅者推口 (watch 握手写入; 单订阅者)。
    subscriber: Option<VmHandle>,
    /// 上次推送时钟 (节流的**可注入字段**): phase/roots 翻转必推,
    /// 进度距它 ≥ [`PUSH_INTERVAL`] 才推; 未握手不记钟。
    last_push: Option<Instant>,
    /// 本轮索引起点（elapsed 用；代际守卫保护陈旧性）。
    started: Option<Instant>,
    /// 自身强引用（分块自投用）。缺位 = 无 runtime 的纯核驱动（测试）：
    /// 自投消息入内部队列，由 `settle`/`step` 迭代驱动（非递归）。
    self_ref: Option<ActorRef<Self>>,
    /// 纯核驱动的自投队列（仅测试）。
    #[cfg(test)]
    pending: std::collections::VecDeque<ReindexMsg>,
    /// 测试门闩（fail-fast 用例）。
    #[cfg(test)]
    pub(crate) gate_rx: Option<tokio::sync::oneshot::Receiver<()>>,
}

impl LuaIndexService {
    /// 构造（纯核形态；工厂经 `with_self_ref` 接线）。
    pub fn new() -> Self {
        Self {
            backend: None,
            status: IndexStatus {
                roots: Vec::new(),
                file_count: 0,
                elapsed_ms: None,
                phase: IndexPhase::Empty,
                error: None,
            },
            diagnostics: Vec::new(),
            generation: 0,
            subscriber: None,
            last_push: None,
            started: None,
            self_ref: None,
            #[cfg(test)]
            pending: std::collections::VecDeque::new(),
            #[cfg(test)]
            gate_rx: None,
        }
    }

    /// 接线自身引用（工厂/测试装配口）。
    pub(crate) fn with_self_ref(mut self, me: ActorRef<Self>) -> Self {
        self.self_ref = Some(me);
        self
    }

    /// 当前快照（查询与推送共用）。
    pub fn snapshot(&self) -> IndexSnapshot {
        IndexSnapshot {
            status: self.status.clone(),
            diagnostics: Arc::from(self.diagnostics.as_slice()),
        }
    }

    /// 测试缝：直注订阅者。
    #[cfg(test)]
    pub(crate) fn set_subscriber(&mut self, vm: VmHandle) {
        self.subscriber = Some(vm);
    }

    /// 测试门闩注入。
    #[cfg(test)]
    pub(crate) fn with_gate(mut self, rx: tokio::sync::oneshot::Receiver<()>) -> Self {
        self.gate_rx = Some(rx);
        self
    }

    // ---------- 推送 ----------

    /// 推送到点判定 (纯函数便于断言：上次推送时钟可注入)。
    pub(crate) fn push_due(last_push: Option<Instant>, force: bool, now: Instant) -> bool {
        force || last_push.is_none_or(|t| now.duration_since(t) >= PUSH_INTERVAL)
    }

    /// 状态写点的推送：force = phase/roots 翻转 (必推)；否则节流；
    /// 未握手不推也不记钟。
    fn push_if_due(&mut self, force: bool, now: Instant) {
        if !Self::push_due(self.last_push, force, now) {
            return;
        }
        let Some(sub) = &self.subscriber else {
            return; // 未握手
        };
        self.last_push = Some(now);
        sub.0.push(IndexChanged(self.snapshot()));
    }

    // ---------- 分派 ----------

    /// root 注入的**同步半边**：代际递增 + 全量替换状态复位 + 即刻推；
    /// 重活离载（或纯核内联），**受理即回执**（索引后台跑）。
    pub(crate) fn on_set_roots(&mut self, req: SetRootsReq) -> OpResult {
        self.generation += 1;
        let gen_id = self.generation;
        let new_phase = if req.roots.is_empty() {
            IndexPhase::Empty
        } else {
            IndexPhase::InProgress
        };
        let force = self.status.phase != new_phase || self.status.roots != req.roots;
        // 全量替换同步半边: 旧后端立离场 → 查询即刻不见旧 roots。
        self.backend = None;
        self.diagnostics.clear();
        self.status = IndexStatus {
            roots: req.roots.clone(),
            file_count: 0,
            elapsed_ms: None,
            phase: new_phase,
            error: None,
        };
        self.push_if_due(force, Instant::now());
        if !req.roots.is_empty() {
            self.started = Some(Instant::now());
            self.spawn_build(req.roots, gen_id);
        }
        Ok(())
    }

    /// 建后端离载：结果回投 `BackendBuilt`（纯核缝：内联建 + 入队）。
    fn spawn_build(&mut self, roots: Vec<PathBuf>, gen_id: u64) {
        let Some(me) = self.self_ref.clone() else {
            #[cfg(test)]
            {
                let result = create_backend(&roots);
                self.pending.push_back(ReindexMsg::BackendBuilt { gen_id, result });
            }
            #[cfg(not(test))]
            {
                let _ = (roots, gen_id);
                log::error!("lua spawn_build without self_ref in production");
            }
            return;
        };
        tokio::spawn(async move {
            let outcome = tokio::task::spawn_blocking(move || create_backend(&roots)).await;
            let result = match outcome {
                Ok(result) => result,
                Err(join) => Err(format!("index build task failed: {join}")),
            };
            let msg = ReindexMsg::BackendBuilt { gen_id, result };
            Self::post_with_retry(&me, msg).await;
        });
    }

    /// 自投回环（fail-fast 重投留痕；落地事实不静默丢）。
    async fn post_with_retry(me: &ActorRef<Self>, msg: ReindexMsg) {
        let mut pending = Some(msg);
        while let Some(msg) = pending.take() {
            match me.tell(msg).try_send() {
                Ok(()) => break,
                Err(e) => {
                    let msg = e.msg().expect("MailboxFull carries the message back");
                    if me.is_alive() {
                        log::warn!("lua reindex mailbox full; retry in {SELF_RETRY_DELAY:?}");
                        tokio::time::sleep(SELF_RETRY_DELAY).await;
                        pending = Some(msg);
                    } else {
                        log::error!("lua reindex message dropped: service actor stopped");
                    }
                }
            }
        }
    }

    /// 自投一块：actor 通路先同步 try_send，满载才起重投任务；
    /// 纯核缝入内部队列（`settle`/`step` 迭代驱动）。
    fn post(&mut self, msg: ReindexMsg) {
        let Some(me) = self.self_ref.clone() else {
            #[cfg(test)]
            self.pending.push_back(msg);
            #[cfg(not(test))]
            let _ = msg;
            return;
        };
        match me.tell(msg).try_send() {
            Ok(()) => {}
            Err(e) => {
                let msg = e.msg().expect("MailboxFull carries the message back");
                tokio::spawn(async move { Self::post_with_retry(&me, msg).await });
            }
        }
    }

    /// 建后端完成回投：代际守卫 → 装入 + 自投首块（或落 Failed）。
    pub(crate) fn on_backend_built(
        &mut self,
        gen_id: u64,
        result: Result<(Box<dyn Backend>, Vec<SourceFile>), String>,
    ) {
        if gen_id != self.generation {
            return; // 入队即过期 (连续注入)
        }
        match result {
            Ok((backend, files)) => {
                self.backend = Some(backend);
                self.post(ReindexMsg::IndexChunk { gen_id, files });
            }
            Err(e) => self.fail(gen_id, e),
        }
    }

    /// 喂文件块：代际守卫 → 喂 ≤CHUNK → 节流推 → 自投下一块；
    /// 喂完落 elapsed + 起诊断扫描。
    pub(crate) fn on_index_chunk(&mut self, gen_id: u64, mut files: Vec<SourceFile>) {
        if gen_id != self.generation {
            return; // 新注入接管 — 本块中止
        }
        let n = files.len().min(CHUNK);
        let chunk: Vec<_> = files.drain(..n).collect();
        let Some(b) = self.backend.as_mut() else {
            return; // 不可达 (本代装入) — 防御
        };
        b.index_chunk(chunk);
        self.status.file_count += n;
        self.push_if_due(false, Instant::now());
        if !files.is_empty() {
            self.post(ReindexMsg::IndexChunk { gen_id, files });
            return;
        }
        // 阶段 4: 索引完成 — elapsed 落快照 (phase 仍 InProgress)。
        self.status.elapsed_ms = self.started.map(|t| t.elapsed().as_millis() as u64);
        self.push_if_due(false, Instant::now());
        // 阶段 5: 诊断扫描 — 逐文件自投, 每文件前比对代际。
        let targets = match &self.backend {
            Some(b) => b.workspace_files(),
            None => return,
        };
        self.post(ReindexMsg::DiagChunk {
            gen_id,
            targets,
            next: 0,
            collected: Vec::new(),
        });
    }

    /// 诊断扫描块：代际守卫 → 诊一文件 → 自投下一文件；扫完落定 +
    /// Idle 翻转必推（陈旧收集随消息丢弃，spec: abort stale run）。
    pub(crate) fn on_diag_chunk(
        &mut self,
        gen_id: u64,
        targets: Vec<PathBuf>,
        next: usize,
        mut collected: Vec<LuaDiagnostic>,
    ) {
        if gen_id != self.generation {
            return; // 中止: 陈旧 sweep 结果丢弃
        }
        if next >= targets.len() {
            // 阶段 6: 落定 — 诊断 + Idle (一个 job 的完整终点)。
            self.diagnostics = collected;
            self.status.phase = IndexPhase::Idle;
            self.push_if_due(true, Instant::now());
            return;
        }
        let Some(b) = &self.backend else {
            return; // 防御
        };
        collected.extend(b.diagnose(&targets[next]));
        self.post(ReindexMsg::DiagChunk {
            gen_id,
            targets,
            next: next + 1,
            collected,
        });
    }

    /// job 失败 (root 非法等) — 代际仍当前才落 Failed。
    fn fail(&mut self, gen_id: u64, error: String) {
        if gen_id == self.generation {
            self.status.phase = IndexPhase::Failed;
            self.status.error = Some(error);
            self.push_if_due(true, Instant::now());
        }
    }

    /// 符号搜索：直读活后端，**回执回显 query**；无 workspace → 空表。
    pub(crate) fn on_search(&self, req: SearchReq) -> SearchHits {
        let hits = match &self.backend {
            Some(b) => b.search(&req.query),
            None => Vec::new(),
        };
        SearchHits {
            query: req.query,
            hits,
        }
    }

    /// 订阅握手：记推口（单订阅者；旧行为不即时推 —— 首个写点即达）。
    pub(crate) fn on_watch(&mut self, vm: VmHandle) {
        self.subscriber = Some(vm);
    }
}

impl Default for LuaIndexService {
    fn default() -> Self {
        Self::new()
    }
}

impl Actor for LuaIndexService {
    type Args = Self;
    type Error = Infallible;

    async fn on_start(args: Self::Args, _: ActorRef<Self>) -> Result<Self, Self::Error> {
        Ok(args)
    }
}

// ---------- typed 消息处理 ----------

impl Message<SetRootsReq> for LuaIndexService {
    type Reply = OpResult;
    async fn handle(
        &mut self,
        msg: SetRootsReq,
        _ctx: &mut Context<Self, Self::Reply>,
    ) -> Self::Reply {
        self.on_set_roots(msg)
    }
}

impl Message<SearchReq> for LuaIndexService {
    type Reply = Result<SearchHits, Infallible>;
    async fn handle(
        &mut self,
        msg: SearchReq,
        _ctx: &mut Context<Self, Self::Reply>,
    ) -> Self::Reply {
        Ok(self.on_search(msg))
    }
}

impl Message<GetState> for LuaIndexService {
    type Reply = Result<IndexSnapshot, Infallible>;
    async fn handle(
        &mut self,
        _msg: GetState,
        _ctx: &mut Context<Self, Self::Reply>,
    ) -> Self::Reply {
        Ok(self.snapshot())
    }
}

impl Message<WatchReq> for LuaIndexService {
    type Reply = ();
    async fn handle(&mut self, msg: WatchReq, _ctx: &mut Context<Self, Self::Reply>) -> Self::Reply {
        self.on_watch(msg.vm);
    }
}

impl Message<ReindexMsg> for LuaIndexService {
    type Reply = ();
    async fn handle(
        &mut self,
        msg: ReindexMsg,
        _ctx: &mut Context<Self, Self::Reply>,
    ) -> Self::Reply {
        match msg {
            ReindexMsg::BackendBuilt { gen_id, result } => self.on_backend_built(gen_id, result),
            ReindexMsg::IndexChunk { gen_id, files } => self.on_index_chunk(gen_id, files),
            ReindexMsg::DiagChunk {
                gen_id,
                targets,
                next,
                collected,
            } => self.on_diag_chunk(gen_id, targets, next, collected),
        }
    }
}

/// 测试门闩 / 信箱灌满钉（asset 同款）。
#[cfg(test)]
#[derive(Clone)]
pub(crate) struct Gate;

#[cfg(test)]
impl Message<Gate> for LuaIndexService {
    type Reply = ();
    async fn handle(&mut self, _msg: Gate, _ctx: &mut Context<Self, Self::Reply>) -> Self::Reply {
        if let Some(rx) = self.gate_rx.take() {
            let _ = rx.await;
        }
    }
}

#[cfg(test)]
#[derive(Clone)]
#[allow(dead_code)]
pub(crate) struct Fill(pub u32);

#[cfg(test)]
impl Message<Fill> for LuaIndexService {
    type Reply = ();
    async fn handle(&mut self, _msg: Fill, _ctx: &mut Context<Self, Self::Reply>) -> Self::Reply {}
}

// ---------- 纯核测试驱动缝（迭代, 非递归） ----------

#[cfg(test)]
impl LuaIndexService {
    /// 驱动一条自投消息（块间插队用例：search 可在两步之间）。
    pub(crate) fn step(&mut self) -> bool {
        let Some(msg) = self.pending.pop_front() else {
            return false;
        };
        match msg {
            ReindexMsg::BackendBuilt { gen_id, result } => self.on_backend_built(gen_id, result),
            ReindexMsg::IndexChunk { gen_id, files } => self.on_index_chunk(gen_id, files),
            ReindexMsg::DiagChunk {
                gen_id,
                targets,
                next,
                collected,
            } => self.on_diag_chunk(gen_id, targets, next, collected),
        }
        true
    }

    /// 自愈到静默（排干自投队列；上限防挂）。
    pub(crate) fn settle(&mut self) {
        for _ in 0..100_000 {
            if !self.step() {
                return;
            }
        }
        panic!("lua settle 未收敛 (自投队列上限)");
    }

    /// 纯核观测：自投队列长度（"起任务"的等价证据）。
    pub(crate) fn pending_len(&self) -> usize {
        self.pending.len()
    }
}

// ---------- 装载期句柄登记 ----------

static SPAWNED: std::sync::LazyLock<
    std::sync::Mutex<std::collections::HashMap<InstanceId, ActorRef<LuaIndexService>>>,
> = std::sync::LazyLock::new(|| std::sync::Mutex::new(std::collections::HashMap::new()));

/// 查已装载实例的 actor 句柄（未装载/已停用 → `None`）。
pub fn lua_actor_for(instance: InstanceId) -> Option<ActorRef<LuaIndexService>> {
    SPAWNED
        .lock()
        .expect("lua actor registry poisoned")
        .get(&instance)
        .cloned()
}

#[cfg(test)]
impl LuaIndexService {
    /// 裸起一个已接线自身引用的服务 actor（需 ambient tokio 上下文）。
    #[allow(dead_code)]
    pub(crate) fn spawn_bridged() -> ActorRef<Self> {
        let pair = mailbox::bounded::<LuaIndexService>(SERVICE_MAILBOX_BOUND);
        let prepared = PreparedActor::new(pair);
        let me = prepared.actor_ref().clone();
        let svc = LuaIndexService::new().with_self_ref(me.clone());
        let _join = prepared.spawn(svc);
        me
    }

    /// 门闩版直注：首条 `Gate` 后停摆。
    pub(crate) fn spawn_bridged_gated() -> (ActorRef<Self>, tokio::sync::oneshot::Sender<()>) {
        let (tx, rx) = tokio::sync::oneshot::channel();
        let pair = mailbox::bounded::<LuaIndexService>(SERVICE_MAILBOX_BOUND);
        let prepared = PreparedActor::new(pair);
        let me = prepared.actor_ref().clone();
        let svc = LuaIndexService::new().with_self_ref(me.clone()).with_gate(rx);
        let _join = prepared.spawn(svc);
        (me, tx)
    }
}

// ---------- 生命周期适配壳（装载/状态机/事件照旧） ----------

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
/// lua 域**无 envelope 数据面**：残留信封显式丢弃。
pub struct LuaServiceAdapter {
    actor: ActorRef<LuaIndexService>,
    #[allow(dead_code)]
    instance: InstanceId,
}

impl Service for LuaServiceAdapter {
    fn start(&mut self) -> Result<(), String> {
        Ok(())
    }

    fn handle(&mut self, env: Envelope) -> ServiceFuture<'_> {
        let _ = env;
        Box::pin(std::future::ready(()))
    }
}

/// 工厂（`ServiceOrigin::Internal` 编译期函数指针）。装载流程 / Supervisor
/// 状态机 / `StateChange` 事件全部照旧，变的只是数据消息的道。
pub fn lua_service_factory(ctx: ServiceCtx) -> Box<dyn Service> {
    let handle = runtime_handle(&ctx).expect("lua factory requires the host layer runtime");
    let pair = mailbox::bounded::<LuaIndexService>(SERVICE_MAILBOX_BOUND);
    let prepared = PreparedActor::new(pair);
    let actor_ref = prepared.actor_ref().clone();
    let service = LuaIndexService::new().with_self_ref(actor_ref.clone());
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
                panic!("lua actor panicked: {detail}");
            }
        }
    };
    ctx.messaging
        .attach_actor(std::sync::Arc::new(actor_ref.clone()));
    let actor_ref_for_reg = actor_ref.clone();
    ctx.messaging.spawn_task(Box::pin(run));
    SPAWNED
        .lock()
        .expect("lua actor registry poisoned")
        .insert(ctx.instance, actor_ref_for_reg);
    Box::new(LuaServiceAdapter {
        actor: actor_ref,
        instance: ctx.instance,
    })
}

impl Drop for LuaServiceAdapter {
    fn drop(&mut self) {
        SPAWNED
            .lock()
            .expect("lua actor registry poisoned")
            .remove(&self.instance);
        self.actor.kill();
    }
}

#[cfg(test)]
mod tests;
#[cfg(test)]
mod actor_tests;