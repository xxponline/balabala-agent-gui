//! `CppIndexService` — C++ 索引域的 **kameo actor**（change
//! clean-batch-actor-migration design D3 **嵌入式回执** + D4 **读线程留任**；
//! 状态机/进程监督自旧 RwLock 版**原样搬壳**）。
//!
//! ## 形态（clean-batch design D3/D4）
//!
//! - 状态（status/diagnostics/pending/订阅者/时钟）全部 actor 字段，
//!   旧 `Arc<RwLock<ServiceState>>` + `Arc<Mutex<Pending>>` 蒸发；
//! - **读线程留任**（进程 IO 本职）：独占 clangd stdout，应答/诊断/握手/
//!   EOF 经 [`backend::ReaderPort`] 投 `ReaderEvent` typed 消息回 actor；
//!   代际原子与首推门集合（wire 级协调）仍与 opener 线程共享；
//! - **搜索 = 嵌入式回执通道**（D3）：`SearchCall{query, reply: oneshot}`
//!   tell 进信箱，handler 登记 pending + 写请求帧即返回（信箱不阻塞）；
//!   读线程应答 → actor 按 id 配对 → oneshot 直答（调用方自持截止）；
//! - **注入/配置 = ask**：handler 内解析（fs metadata，µs 级）+ begin
//!   （状态复位/推送）同步，起进程经 `spawn_blocking` 离载并 await（等价
//!   旧 driver 阻塞语义，保留 ask 失败直答合同）；
//! - 写侧（握手/请求/didOpen/didClose）经子进程句柄串行化；**停止 = Drop**。
//!
//! ## 推送纪律（design D7/D12，逐字保留）
//!
//! phase/来源翻转必推，进度 ≥1s 节流；节流跳过的尾部内容由自投
//! `FlushTrailing`（`send_after` 一个间隔）一次性补推 —— 旧 cpp-flush
//! 线程退役。watch 握手即推当前快照。

use std::collections::{BTreeMap, HashMap};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{Duration, Instant};

use crate::contract::{
    CppEvents, GetState, IndexChanged, IndexSnapshot, OpResult, SearchCall, SearchHits,
    SetClangdPathReq, SetRootsReq, WatchReq,
};
use crate::service::backend::{
    Backend, ClangdBackend, ReaderEvent, ReaderPort, Resolution, find_clangd_in, map_symbols,
    resolve_clangd,
};
use crate::types::{ClangdSource, CppDiagnostic, IndexPhase, IndexStatus};
use app_core::kameo::actor::{Actor, ActorRef, PreparedActor};
use app_core::kameo::error::{ActorStopReason, Infallible};
use app_core::kameo::mailbox;
use app_core::kameo::message::{Context, Message};
use app_core::tokio::sync::oneshot;

/// 后端缝（service 块专属：LSP 客户端 + 进程监督）。
pub(crate) mod backend;

/// 进度推送间隔（design D7）：翻转必推，进度至多 1/s。
const PUSH_INTERVAL: Duration = Duration::from_secs(1);

/// actor 信箱容量（容量即失败边界）。
pub const SERVICE_MAILBOX_BOUND: usize = 64;

/// 搜索请求台账（wire 侧 pending —— 嵌入式回执通道取代旧 corr 配对）。
pub(crate) struct Pending {
    /// 下一个 JSON-RPC id（1 起；0 留给 initialize 握手）。
    pub next_id: u64,
    /// id → 在途搜索。
    pub map: HashMap<u64, PendingSearch>,
}

/// 一条在途搜索（oneshot 回执 + query 回显 + 代际陈旧丢弃）。
pub(crate) struct PendingSearch {
    pub reply: oneshot::Sender<SearchHits>,
    pub query: String,
    pub generation: u64,
}

/// 本次注入要走的路（begin 的状态落点）。
#[derive(Clone)]
enum Launch {
    Clear,
    Run(Resolution),
    Fail(String),
}

/// cpp 索引域服务 actor（信箱顺序执行流 = 唯一写者）。
pub struct CppIndexService {
    status: IndexStatus,
    diagnostics: BTreeMap<PathBuf, Vec<CppDiagnostic>>,
    /// 代际原子（与读/opener 线程共享 —— 陈旧早退；actor 权威递增）。
    generation: Arc<AtomicU64>,
    subscriber: Option<Arc<dyn CppEvents>>,
    last_push: Option<Instant>,
    started: Option<Instant>,
    ws_dir: Option<PathBuf>,
    flush_scheduled: bool,
    /// PATH 覆盖（**测试缝**：None = 用环境变量；并行测试安全）。
    path_override: Option<String>,
    pending: Pending,
    client: Option<Box<dyn Backend>>,
    self_ref: Option<ActorRef<Self>>,
    #[cfg(test)]
    pub(crate) gate_rx: Option<oneshot::Receiver<()>>,
}

impl CppIndexService {
    pub fn new() -> Self {
        Self {
            status: IndexStatus {
                roots: Vec::new(),
                file_count: 0,
                elapsed_ms: None,
                phase: IndexPhase::Empty,
                error: None,
                clangd_source: ClangdSource::Unresolved,
                resolution_hint: None,
                configured_dir: None,
            },
            diagnostics: BTreeMap::new(),
            generation: Arc::new(AtomicU64::new(0)),
            subscriber: None,
            last_push: None,
            started: None,
            ws_dir: None,
            flush_scheduled: false,
            path_override: None,
            pending: Pending {
                next_id: 0,
                map: HashMap::new(),
            },
            client: None,
            self_ref: None,
            #[cfg(test)]
            gate_rx: None,
        }
    }

    pub(crate) fn with_self_ref(mut self, me: ActorRef<Self>) -> Self {
        self.self_ref = Some(me);
        self
    }

    #[cfg(test)]
    pub(crate) fn with_gate(mut self, rx: oneshot::Receiver<()>) -> Self {
        self.gate_rx = Some(rx);
        self
    }

    pub fn snapshot(&self) -> IndexSnapshot {
        IndexSnapshot {
            status: self.status.clone(),
            diagnostics: Arc::from(flatten(&self.diagnostics).as_slice()),
        }
    }

    fn current_gen(&self) -> u64 {
        self.generation.load(Ordering::SeqCst)
    }

    // ---------- 推送 ----------

    pub(crate) fn push_due(last_push: Option<Instant>, force: bool, now: Instant) -> bool {
        force || last_push.is_none_or(|t| now.duration_since(t) >= PUSH_INTERVAL)
    }

    fn push_if_due(&mut self, force: bool, now: Instant) -> bool {
        if !Self::push_due(self.last_push, force, now) {
            return false;
        }
        if self.subscriber.is_none() {
            return false;
        }
        self.last_push = Some(now);
        self.tell_snapshot();
        true
    }

    fn tell_snapshot(&self) {
        if let Some(sub) = &self.subscriber {
            sub.on_index_changed(IndexChanged(self.snapshot()));
        }
    }

    /// 节流跳过的一次性尾推（自投 `FlushTrailing`，旧 cpp-flush 线程退役）。
    fn schedule_flush(&mut self, gen_id: u64) {
        if let Some(me) = &self.self_ref {
            let _ = me.tell(FlushTrailing { gen_id }).send_after(PUSH_INTERVAL);
        }
    }

    // ---------- 注入生命周期 ----------

    fn bind_workspace(&mut self, ws: &Path) {
        self.ws_dir = Some(ws.to_path_buf());
        self.status.configured_dir =
            app_core::config::load::<String>(&app_core::config::path(ws, "clangd"))
                .map(PathBuf::from);
    }

    /// 全量替换同步半边：代际递增 + 状态复位 + 注入即推。返回新代际。
    fn begin(&mut self, roots: &[PathBuf], launch: &Launch) -> u64 {
        let gen_id = self.generation.fetch_add(1, Ordering::SeqCst) + 1;
        self.status.roots = roots.to_vec();
        self.status.file_count = 0;
        self.status.elapsed_ms = None;
        self.status.error = None;
        self.diagnostics.clear();
        self.started = (!roots.is_empty()).then(Instant::now);
        self.flush_scheduled = false;
        let (phase, error, source, hint) = match launch {
            Launch::Clear => (IndexPhase::Empty, None, None, None),
            Launch::Run(res) => (
                IndexPhase::InProgress,
                None,
                Some(res.source),
                res.hint.clone(),
            ),
            Launch::Fail(e) => (
                IndexPhase::Failed,
                Some(e.clone()),
                Some(ClangdSource::NotFound),
                None,
            ),
        };
        self.status.phase = phase;
        self.status.error = error;
        if let Some(source) = source {
            self.status.clangd_source = source;
        }
        self.status.resolution_hint = hint;
        self.push_if_due(true, Instant::now());
        gen_id
    }

    fn fail(&mut self, gen_id: u64, error: String) {
        if self.current_gen() != gen_id {
            return;
        }
        self.status.phase = IndexPhase::Failed;
        self.status.error = Some(error);
        self.push_if_due(true, Instant::now());
    }

    /// 解析 → begin → 换进程。起进程经 `spawn_blocking` 离载并 await
    /// （等价旧 driver 阻塞；保留 ask 失败直答）。`Ok` = 已起/已清空。
    async fn launch(&mut self, roots: Vec<PathBuf>) -> Result<(), String> {
        let configured = self.status.configured_dir.clone();
        let path_var = self
            .path_override
            .clone()
            .or_else(|| std::env::var("PATH").ok())
            .unwrap_or_default();
        let step = if roots.is_empty() {
            Launch::Clear
        } else {
            match resolve_clangd(configured.as_deref(), &path_var) {
                Ok(res) => Launch::Run(res),
                Err(e) => Launch::Fail(e),
            }
        };
        let gen_id = self.begin(&roots, &step);
        self.client = None; // 旧进程 Drop → kill
        match step {
            Launch::Clear => Ok(()),
            Launch::Fail(e) => Err(e),
            Launch::Run(res) => {
                let port: Arc<dyn ReaderPort> = match &self.self_ref {
                    Some(me) => Arc::new(me.clone()),
                    None => {
                        // 纯核驱动（测试无 runtime）：不起进程，落 Failed。
                        self.fail(gen_id, "no runtime for process launch".into());
                        return Err("no runtime".into());
                    }
                };
                let generation = Arc::clone(&self.generation);
                let roots2 = roots.clone();
                let outcome = app_core::tokio::task::spawn_blocking(move || {
                    ClangdBackend::start(&res, &roots2, generation, port)
                })
                .await;
                match outcome {
                    Ok(Ok(b)) => {
                        self.client = Some(Box::new(b));
                        Ok(())
                    }
                    Ok(Err(e)) => {
                        self.fail(gen_id, format!("spawn clangd: {e}"));
                        Err(e)
                    }
                    Err(join) => {
                        let e = format!("launch task failed: {join}");
                        self.fail(gen_id, e.clone());
                        Err(e)
                    }
                }
            }
        }
    }

    /// root 注入（ask）：ws 绑定 + 全量替换 + 换进程，受理/失败直答。
    pub(crate) async fn on_set_roots(&mut self, req: SetRootsReq) -> OpResult {
        if let Some(ws) = req.workspace_dir.as_deref() {
            self.bind_workspace(ws);
        }
        self.launch(req.roots).await
    }

    /// 符号搜索（嵌入式回执）：登记 pending + 写帧即返回；无进程 → 立即空。
    pub(crate) fn on_search(&mut self, call: SearchCall) {
        let SearchCall { query, reply } = call;
        if self.client.is_none() {
            let _ = reply.send(SearchHits {
                query,
                hits: Vec::new(),
            });
            return;
        }
        let gen_id = self.current_gen();
        self.pending.next_id += 1;
        let id = self.pending.next_id;
        self.pending.map.insert(
            id,
            PendingSearch {
                reply,
                query: query.clone(),
                generation: gen_id,
            },
        );
        let params = app_core::serde_json::json!({ "query": query });
        let failed = self
            .client
            .as_ref()
            .is_some_and(|b| b.request(id, "workspace/symbol", &params).is_err());
        if failed {
            // 写帧失败 = 进程已死：摘台账立即回空（读线程 EOF 也在摘,
            // 谁先摘到谁回 —— 不双回执）。
            if let Some(p) = self.pending.map.remove(&id) {
                let _ = p.reply.send(SearchHits {
                    query: p.query,
                    hits: Vec::new(),
                });
            }
        }
    }

    /// clangd 目录配置（ask）：校验 → 服务唯一写点落盘 → 推送 → roots
    /// 活跃则重启进程。拒绝零写入。
    pub(crate) async fn on_set_clangd_path(&mut self, req: SetClangdPathReq) -> OpResult {
        if req.workspace_dir.as_os_str().is_empty() {
            return Err("no workspace open".into());
        }
        if find_clangd_in(&req.clangd_dir).is_none() {
            return Err(format!(
                "{} does not contain a clangd executable",
                req.clangd_dir.display()
            ));
        }
        let file = app_core::config::path(&req.workspace_dir, "clangd");
        let value = req.clangd_dir.to_string_lossy().into_owned();
        // 服务侧唯一写点（离载小写盘，单一写者纪律不变）。
        let save =
            app_core::tokio::task::spawn_blocking(move || app_core::config::save(&file, &value))
                .await;
        match save {
            Ok(Ok(())) => {}
            Ok(Err(e)) => return Err(format!("save config: {e}")),
            Err(join) => return Err(format!("save config task failed: {join}")),
        }
        self.bind_workspace(&req.workspace_dir);
        self.push_if_due(true, Instant::now());
        let active = self.status.roots.clone();
        if !active.is_empty() {
            let _ = self.launch(active).await; // 重启失败已落 Failed; 配置已受理 → 仍 Ok
        }
        Ok(())
    }

    /// 订阅握手：记推口 + 即推当前快照；带 ws 则绑定重载。
    pub(crate) fn on_watch(&mut self, req: WatchReq) {
        self.subscriber = Some(req.vm);
        if let Some(ws) = req.workspace_dir.as_deref() {
            self.bind_workspace(ws);
        }
        self.push_if_due(true, Instant::now());
    }

    // ---------- 读线程事件 ----------

    fn on_handshake_done(&mut self, gen_id: u64, file_count: usize) {
        if self.current_gen() != gen_id {
            return;
        }
        self.status.file_count = file_count;
        self.status.elapsed_ms = self.started.map(|t| t.elapsed().as_millis() as u64);
        self.status.phase = IndexPhase::Idle;
        self.status.error = None;
        self.push_if_due(true, Instant::now());
    }

    fn on_diagnostics(&mut self, gen_id: u64, file: PathBuf, diags: Vec<CppDiagnostic>) {
        if self.current_gen() != gen_id {
            return;
        }
        self.diagnostics.insert(file, diags);
        if !self.push_if_due(false, Instant::now()) && !self.flush_scheduled {
            self.flush_scheduled = true;
            self.schedule_flush(gen_id);
        }
    }

    fn on_search_response(
        &mut self,
        gen_id: u64,
        id: u64,
        result: Result<app_core::serde_json::Value, String>,
    ) {
        let Some(p) = self.pending.map.remove(&id) else {
            return; // 未知应答丢弃
        };
        if p.generation != gen_id || self.current_gen() != gen_id {
            return; // 陈旧丢弃（回执不越新代际）
        }
        let hits = match result {
            Err(_) => Vec::new(), // 服务端拒绝 → 空表降级
            Ok(v) => map_symbols(Some(&v), &p.query),
        };
        let _ = p.reply.send(SearchHits {
            query: p.query,
            hits,
        });
    }

    fn on_exit(&mut self, gen_id: u64, reason: String) {
        // 只摘本代 pending（map 里可能已有新代际在途）。
        let ids: Vec<u64> = self
            .pending
            .map
            .iter()
            .filter(|(_, ps)| ps.generation == gen_id)
            .map(|(k, _)| *k)
            .collect();
        let current = self.current_gen() == gen_id;
        for id in ids {
            if let Some(p) = self.pending.map.remove(&id) {
                if current {
                    let _ = p.reply.send(SearchHits {
                        query: p.query,
                        hits: Vec::new(),
                    });
                }
            }
        }
        if !current {
            return; // 陈旧线程退出（换代杀的）— 不是失败
        }
        if self.current_gen() != gen_id || self.status.phase == IndexPhase::Empty {
            return;
        }
        self.status.phase = IndexPhase::Failed;
        self.status.error = Some(reason);
        self.push_if_due(true, Instant::now());
    }

    fn on_flush_trailing(&mut self, gen_id: u64) {
        self.flush_scheduled = false;
        if self.current_gen() != gen_id {
            return;
        }
        self.tell_snapshot();
    }
}

impl Default for CppIndexService {
    fn default() -> Self {
        Self::new()
    }
}

impl Actor for CppIndexService {
    type Args = Self;
    type Error = Infallible;

    async fn on_start(args: Self::Args, _: ActorRef<Self>) -> Result<Self, Self::Error> {
        Ok(args)
    }
}

// ---------- typed 消息处理 ----------

impl Message<SetRootsReq> for CppIndexService {
    type Reply = OpResult;
    async fn handle(
        &mut self,
        msg: SetRootsReq,
        _ctx: &mut Context<Self, Self::Reply>,
    ) -> Self::Reply {
        self.on_set_roots(msg).await
    }
}

impl Message<SetClangdPathReq> for CppIndexService {
    type Reply = OpResult;
    async fn handle(
        &mut self,
        msg: SetClangdPathReq,
        _ctx: &mut Context<Self, Self::Reply>,
    ) -> Self::Reply {
        self.on_set_clangd_path(msg).await
    }
}

impl Message<SearchCall> for CppIndexService {
    type Reply = ();
    async fn handle(
        &mut self,
        msg: SearchCall,
        _ctx: &mut Context<Self, Self::Reply>,
    ) -> Self::Reply {
        self.on_search(msg);
    }
}

impl Message<GetState> for CppIndexService {
    type Reply = Result<IndexSnapshot, Infallible>;
    async fn handle(
        &mut self,
        _msg: GetState,
        _ctx: &mut Context<Self, Self::Reply>,
    ) -> Self::Reply {
        Ok(self.snapshot())
    }
}

impl Message<WatchReq> for CppIndexService {
    type Reply = ();
    async fn handle(
        &mut self,
        msg: WatchReq,
        _ctx: &mut Context<Self, Self::Reply>,
    ) -> Self::Reply {
        self.on_watch(msg);
    }
}

impl Message<ReaderEvent> for CppIndexService {
    type Reply = ();
    async fn handle(
        &mut self,
        msg: ReaderEvent,
        _ctx: &mut Context<Self, Self::Reply>,
    ) -> Self::Reply {
        match msg {
            ReaderEvent::HandshakeDone { gen_id, file_count } => {
                self.on_handshake_done(gen_id, file_count)
            }
            ReaderEvent::Diagnostics {
                gen_id,
                file,
                diags,
            } => self.on_diagnostics(gen_id, file, diags),
            ReaderEvent::SearchResponse { gen_id, id, result } => {
                self.on_search_response(gen_id, id, result)
            }
            ReaderEvent::Exit { gen_id, reason } => self.on_exit(gen_id, reason),
        }
    }
}

/// 自投尾推（节流跳过的一次性补推）。
pub(crate) struct FlushTrailing {
    gen_id: u64,
}

impl Message<FlushTrailing> for CppIndexService {
    type Reply = ();
    async fn handle(
        &mut self,
        msg: FlushTrailing,
        _ctx: &mut Context<Self, Self::Reply>,
    ) -> Self::Reply {
        self.on_flush_trailing(msg.gen_id);
    }
}

#[cfg(test)]
#[derive(Clone)]
pub(crate) struct Gate;

#[cfg(test)]
impl Message<Gate> for CppIndexService {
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
impl Message<Fill> for CppIndexService {
    type Reply = ();
    async fn handle(&mut self, _msg: Fill, _ctx: &mut Context<Self, Self::Reply>) -> Self::Reply {}
}

// ---------- 装载期句柄登记 ----------

#[cfg(test)]
impl CppIndexService {
    /// 裸起一个已接线自身引用的服务 actor（可注 PATH 覆盖；需 tokio 上下文）。
    pub(crate) fn spawn_bridged(path_override: Option<String>) -> ActorRef<Self> {
        let pair = mailbox::bounded::<CppIndexService>(SERVICE_MAILBOX_BOUND);
        let prepared = PreparedActor::new(pair);
        let me = prepared.actor_ref().clone();
        let mut svc = CppIndexService::new().with_self_ref(me.clone());
        svc.path_override = path_override;
        let _join = prepared.spawn(svc);
        me
    }

    pub(crate) fn spawn_bridged_gated() -> (ActorRef<Self>, oneshot::Sender<()>) {
        let (tx, rx) = oneshot::channel();
        let pair = mailbox::bounded::<CppIndexService>(SERVICE_MAILBOX_BOUND);
        let prepared = PreparedActor::new(pair);
        let me = prepared.actor_ref().clone();
        let svc = CppIndexService::new()
            .with_self_ref(me.clone())
            .with_gate(rx);
        let _join = prepared.spawn(svc);
        (me, tx)
    }
}

// ---------- 生命周期适配壳 ----------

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
) -> Result<ActorRef<CppIndexService>, String> {
    let pair = mailbox::bounded::<CppIndexService>(SERVICE_MAILBOX_BOUND);
    let prepared = PreparedActor::new(pair);
    let actor_ref = prepared.actor_ref().clone();
    let actor = CppIndexService::new().with_self_ref(actor_ref.clone());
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
            app_core::log::error!("cpp actor 异常终止: {detail}"); // 日志留痕 (spec: Crash)
            on_crash(); // 登记件落 error —— 只上报不拉起 (D4)
        }
    });
    Ok(actor_ref)
}

/// 诊断表 → 全量扁平行（BTreeMap 路径有序 → 快照稳定）。
fn flatten(diags: &BTreeMap<PathBuf, Vec<CppDiagnostic>>) -> Vec<CppDiagnostic> {
    diags.values().flatten().cloned().collect()
}

#[cfg(test)]
mod actor_tests;
#[cfg(test)]
mod tests;
/// `CppServicePort` 适配器（core 端口 trait ← kameo actor 句柄）。
#[derive(Clone)]
pub struct CppServiceAdapter(pub ActorRef<CppIndexService>);

impl app_core::contract::cpp::CppServicePort for CppServiceAdapter {
    fn set_roots(
        &self,
        roots: Vec<PathBuf>,
        workspace_dir: Option<PathBuf>,
    ) -> app_core::contract::PortFuture<app_core::contract::cpp::OpResult> {
        let svc = self.0.clone();
        Box::pin(async move {
            match svc
                .ask(SetRootsReq {
                    roots,
                    workspace_dir,
                })
                .await
            {
                Ok(()) => Ok(()),
                Err(err) => Err(format!("cpp service ask failed: {err}")),
            }
        })
    }
    fn search(
        &self,
        query: String,
    ) -> app_core::contract::PortFuture<app_core::contract::cpp::SearchHits> {
        let svc = self.0.clone();
        Box::pin(async move {
            let (tx, rx) = app_core::tokio::sync::oneshot::channel();
            if svc
                .tell(SearchCall {
                    query: query.clone(),
                    reply: tx,
                })
                .try_send()
                .is_err()
            {
                return app_core::contract::cpp::SearchHits {
                    query,
                    hits: Vec::new(),
                };
            }
            rx.await
                .unwrap_or_else(|_| app_core::contract::cpp::SearchHits {
                    query,
                    hits: Vec::new(),
                })
        })
    }
    fn set_clangd_path(
        &self,
        workspace_dir: PathBuf,
        clangd_dir: PathBuf,
    ) -> app_core::contract::PortFuture<app_core::contract::cpp::OpResult> {
        let svc = self.0.clone();
        Box::pin(async move {
            match svc
                .ask(SetClangdPathReq {
                    workspace_dir,
                    clangd_dir,
                })
                .await
            {
                Ok(()) => Ok(()),
                Err(err) => Err(format!("cpp service ask failed: {err}")),
            }
        })
    }
}
