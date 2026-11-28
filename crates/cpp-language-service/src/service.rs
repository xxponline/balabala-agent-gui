//! 服务核心 — 实例态状态（design D10: workspace 绑定随 ask 到达）+
//! 进程监督（[`launch`]：解析 → 代际翻转 → 换进程）+ 总线服务面
//! （`CppIndexService`，注册名 `"cpp"`）。
//!
//! **形态对齐 lua-language-service-bus**：状态包在实例自己的
//! `Arc<RwLock<ServiceState>>` 里，读方只拿读锁——UI 线程永不阻塞
//! （spec: Analysis runs off the UI thread）；`handle()` 同步簿记 +
//! 同步回执，重活（进程 IO、握手、清点）全在读线程。
//!
//! **推送纪律（design D7）**：写点 [`push_if_due`]——phase/来源翻转必推，
//! 进度 ≥1s 节流；节流跳过的尾部内容由 [`flush_trailing`] 一次性补推
//! （进度不丢、也不刷屏）。watch 握手即推当前快照（订阅 = 现状 + 更新）。
//!
//! **配置写路径（design D6/D10）**：`cpp.set_clangd_path` → 校验 →
//! [`service_config::save`] 落 `.balabala.clangd.json`（服务是唯一写者）
//! → roots 活跃则立即按新配置重启进程（spec: take effect for subsequent
//! resolution）；拒绝零写入。

use std::collections::{BTreeMap, HashMap};
use std::path::Path;
use std::path::PathBuf;
use std::sync::{Arc, Mutex, RwLock, RwLockReadGuard, RwLockWriteGuard};
use std::time::{Duration, Instant};

use service_core::{
    Envelope, InstanceId, Messaging, Payload, Route, Service, ServiceCtx, ServiceFuture,
};

use crate::backend::{Backend, ClangdBackend, Resolution, Shared, find_clangd_in, resolve_clangd};
use crate::contract::{
    KIND_CPP_INDEX_CHANGED, KIND_CPP_OP_REPLY, KIND_CPP_SEARCH, KIND_CPP_SEARCH_REPLY,
    KIND_CPP_SET_CLANGD_PATH, KIND_CPP_SET_ROOTS, KIND_CPP_WATCH, IndexSnapshot, OpResult,
    SearchHits, SearchReq, SetClangdPathReq, SetRootsReq, WatchReq,
};
use crate::types::{ClangdSource, CppDiagnostic, IndexPhase, IndexStatus};

/// 进度推送间隔（design D7）：翻转必推，进度至多 1/s。
const PUSH_INTERVAL: Duration = Duration::from_secs(1);

// ---------- 实例态状态 ----------

/// 状态核心（实例自持 `Arc<RwLock<…>>`）。
pub(crate) struct ServiceState {
    /// 对外状态快照（查询/推送克隆出去）。
    pub status: IndexStatus,
    /// 诊断按文件累积（同文件全量替换；BTreeMap → 快照路径有序）。
    pub diagnostics: BTreeMap<PathBuf, Vec<CppDiagnostic>>,
    /// 注入代际：每次注入/重启递增；读线程各写点比对，不符即丢
    /// （全量替换 + 陈旧丢弃，spec: discard results from any in-flight
    /// previous injection）。
    pub generation: u64,
    /// 视图订阅者（watch 握手写入；单订阅者）。
    pub watcher: Option<InstanceId>,
    /// 上次推送时钟（节流的可注入字段）。
    pub last_push: Option<Instant>,
    /// 本次注入时刻（Idle 时算 elapsed）。
    pub started: Option<Instant>,
    /// 已绑定的 workspace 根（配置文件定位，design D10）。
    pub ws_dir: Option<PathBuf>,
    /// 尾推已安排标志（节流跳过 → 一次性补推，design D12）。
    pub flush_scheduled: bool,
    /// PATH 覆盖（**测试缝**：None = 用环境变量；让 "无 clangd" 用例
    /// 不碰进程环境、并行测试安全，design D12）。
    pub path_override: Option<String>,
}

impl ServiceState {
    fn new() -> Self {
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
            generation: 0,
            watcher: None,
            last_push: None,
            started: None,
            ws_dir: None,
            flush_scheduled: false,
            path_override: None,
        }
    }
}

/// 搜索请求台账（wire 侧 pending map——corr 配对的另一半在读线程）。
pub(crate) struct Pending {
    /// 下一个 JSON-RPC id（1 起；0 留给 initialize 握手）。
    pub next_id: u64,
    /// id → 在途搜索。
    pub map: HashMap<u64, PendingSearch>,
}

/// 一条在途搜索（原信封供回执、query 供回显、代际供陈旧丢弃）。
pub(crate) struct PendingSearch {
    /// 原始 ask 信封（回执按它配对 corr）。
    pub env: Envelope,
    /// 查询串（回显）。
    pub query: String,
    /// 发出时的代际。
    pub generation: u64,
}

/// 读锁 — 毒锁恢复（读线程 panic 不瘫痪查询面）。
pub(crate) fn read_of(state: &RwLock<ServiceState>) -> RwLockReadGuard<'_, ServiceState> {
    state.read().unwrap_or_else(|p| p.into_inner())
}

pub(crate) fn write_of(state: &RwLock<ServiceState>) -> RwLockWriteGuard<'_, ServiceState> {
    state.write().unwrap_or_else(|p| p.into_inner())
}

// ---------- 推送 ----------

/// 推送到点判定（纯函数便于断言）：翻转必推；进度距上次 ≥1s 才推。
pub(crate) fn push_due(last_push: Option<Instant>, force: bool, now: Instant) -> bool {
    force || last_push.is_none_or(|t| now.duration_since(t) >= PUSH_INTERVAL)
}

/// 状态写点的推送（**持写锁时调用**，快照带内直推 watcher）。
/// 返回是否真的推了（false = 节流跳过 或 未握手）。
pub(crate) fn push_if_due(
    st: &mut ServiceState,
    outbound: &Arc<dyn Messaging>,
    force: bool,
    now: Instant,
) -> bool {
    if !push_due(st.last_push, force, now) {
        return false;
    }
    if st.watcher.is_none() {
        return false; // 未握手 — 不推也不记钟（握手即推补上现状）
    }
    st.last_push = Some(now);
    tell_snapshot(st, outbound);
    true
}

/// 构造并直推当前快照（调用方已判 watcher/时钟）。
fn tell_snapshot(st: &ServiceState, outbound: &Arc<dyn Messaging>) {
    let Some(watcher) = st.watcher else {
        return;
    };
    let snap = IndexSnapshot {
        status: st.status.clone(),
        diagnostics: Arc::from(flatten(&st.diagnostics).as_slice()),
    };
    let _ = outbound.tell(Envelope::new(
        Route::Instance(watcher),
        outbound.self_address(),
        KIND_CPP_INDEX_CHANGED,
        Payload::new(snap),
    ));
}

/// 诊断表 → 全量扁平行（BTreeMap 路径有序 → 快照稳定）。
fn flatten(diags: &BTreeMap<PathBuf, Vec<CppDiagnostic>>) -> Vec<CppDiagnostic> {
    diags.values().flatten().cloned().collect()
}

/// 节流跳过时安排的一次性尾推（design D12：进度 ≥1s 节流但内容必达）。
/// 睡满一个间隔后无条件补推一次——代际已换则只清标志（新代际自己会推）。
pub(crate) fn flush_trailing(shared: Shared, generation: u64) {
    let _ = std::thread::Builder::new()
        .name("cpp-flush".into())
        .spawn(move || {
            std::thread::sleep(PUSH_INTERVAL);
            let mut st = write_of(&shared.state);
            st.flush_scheduled = false;
            if st.generation != generation {
                return; // 陈旧尾推 — 新代际的翻转推已覆盖
            }
            tell_snapshot(&st, &shared.outbound);
        });
}

// ---------- 注入生命周期 ----------

/// 本次注入要走的路（begin 的状态落点）。
#[derive(Clone)]
enum Launch {
    /// 空 roots：清空 workspace、停进程、phase=Empty。
    Clear,
    /// 解析成功：起进程，phase=InProgress（握手后转 Idle）。
    Run(Resolution),
    /// 解析失败：phase=Failed + error（spec: fails visibly）。
    Fail(String),
}

/// 绑定 workspace 并重载配置（write lock 内，µs 级）。
fn bind_workspace(st: &mut ServiceState, ws: &Path) {
    st.ws_dir = Some(ws.to_path_buf());
    st.status.configured_dir =
        service_config::load::<String>(&service_config::path(ws, "clangd")).map(PathBuf::from);
}

/// 全量替换注入的**同步半边**：代际递增 + 状态复位 + 注入即推（force）。
/// 返回新代际；进程侧由调用方按 [`Launch`] 换。
fn begin(
    state: &RwLock<ServiceState>,
    roots: &[PathBuf],
    launch: &Launch,
    outbound: &Arc<dyn Messaging>,
) -> u64 {
    let mut st = write_of(state);
    st.generation += 1;
    let generation = st.generation;
    st.status.roots = roots.to_vec();
    st.status.file_count = 0;
    st.status.elapsed_ms = None;
    st.status.error = None;
    st.diagnostics.clear();
    st.started = (!roots.is_empty()).then(Instant::now);
    st.flush_scheduled = false;
    // 阶落点与错误文案先算后写（避开同语句字段互借）。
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
    st.status.phase = phase;
    st.status.error = error;
    if let Some(source) = source {
        st.status.clangd_source = source;
    }
    st.status.resolution_hint = hint;
    // 注入是用户事件 — 必推（InProgress/Empty/Failed 快照带内）。
    push_if_due(&mut st, outbound, true, Instant::now());
    generation
}

/// 解析失败落 Failed（spawn 失败路径；代际仍当前才落）。
fn fail(state: &RwLock<ServiceState>, outbound: &Arc<dyn Messaging>, generation: u64, error: String) {
    let mut st = write_of(state);
    if st.generation != generation {
        return;
    }
    st.status.phase = IndexPhase::Failed;
    st.status.error = Some(error);
    push_if_due(&mut st, outbound, true, Instant::now());
}

// ---------- 总线实例面 ----------

/// cpp 总线服务实例（状态、进程、订阅者全部随实例走）。
pub struct CppIndexService {
    ctx: ServiceCtx,
    /// 状态核心（实例自持 `Arc`）。
    state: Arc<RwLock<ServiceState>>,
    /// 搜索 pending（读线程共享）。
    pending: Arc<Mutex<Pending>>,
    /// 当前 clangd 后端——`None` = 无 workspace；换代即替换（Drop 杀旧）。
    client: Option<Box<dyn Backend>>,
}

impl CppIndexService {
    pub fn new(ctx: ServiceCtx) -> Self {
        Self {
            ctx,
            state: Arc::new(RwLock::new(ServiceState::new())),
            pending: Arc::new(Mutex::new(Pending {
                next_id: 0,
                map: HashMap::new(),
            })),
            client: None,
        }
    }

    /// 解析 → begin（代际/状态/推送）→ 换进程。`Ok` = 进程已起或已清空；
    /// `Err` = 解析/spawn 失败（状态已落 Failed）。
    fn launch(&mut self, roots: Vec<PathBuf>) -> Result<(), String> {
        let outbound: Arc<dyn Messaging> = Arc::clone(&self.ctx.messaging);
        // 读锁拷出解析输入（配置 + 测试缝 PATH），解析在锁外（fs metadata）。
        let (configured, path_override) = {
            let st = read_of(&self.state);
            (st.status.configured_dir.clone(), st.path_override.clone())
        };
        let path_var = path_override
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
        let generation = begin(&self.state, &roots, &step, &outbound);
        self.client = None; // 旧进程 Drop → kill（旧读线程代际过期, EOF 不落 Failed）
        match step {
            Launch::Clear => Ok(()),
            Launch::Fail(e) => Err(e),
            Launch::Run(res) => {
                let shared = Shared {
                    state: Arc::clone(&self.state),
                    pending: Arc::clone(&self.pending),
                    outbound: Arc::clone(&self.ctx.messaging),
                };
                match ClangdBackend::start(&res, &roots, generation, shared) {
                    Ok(b) => {
                        self.client = Some(Box::new(b));
                        Ok(())
                    }
                    Err(e) => {
                        fail(
                            &self.state,
                            &outbound,
                            generation,
                            format!("spawn clangd: {e}"),
                        );
                        Err(e)
                    }
                }
            }
        }
    }

    /// root 注入（ask）：ws 绑定 + 全量替换 + 换进程，**受理即回执**
    /// （进程后台推进，结果经推送到达；失败回 `Err` → notice 点名）。
    fn on_set_roots(&mut self, env: &Envelope) {
        let Ok(req) = env.downcast::<SetRootsReq>() else {
            let _ = self.ctx.messaging.reject(env);
            return;
        };
        if let Some(ws) = req.workspace_dir.as_deref() {
            bind_workspace(&mut write_of(&self.state), ws);
        }
        let result = self.launch(req.roots.clone());        if env.corr.is_some() {
            let payload = match &result {
                Ok(()) => OpResult::Ok(()),
                Err(e) => OpResult::Err(e.clone()),
            };
            let _ = self
                .ctx
                .messaging
                .reply(env, KIND_CPP_OP_REPLY, Payload::new(payload));
        }
    }

    /// 符号搜索（ask）：**不阻塞**——登记 pending + 直写请求帧，应答由
    /// 读线程按 id 配对回执（query 回显）；无进程 → 立即空回执。
    fn on_search(&mut self, env: &Envelope) {
        let Ok(req) = env.downcast::<SearchReq>() else {
            let _ = self.ctx.messaging.reject(env);
            return;
        };
        let query = req.query.clone();
        if self.client.is_none() {
            // 无 workspace / 进程未起 → 空表（spec: empty list rather
            // than failing）。
            if env.corr.is_some() {
                let _ = self.ctx.messaging.reply(
                    env,
                    KIND_CPP_SEARCH_REPLY,
                    Payload::new(SearchHits {
                        query,
                        hits: Vec::new(),
                    }),
                );
            }
            return;
        }
        let generation = read_of(&self.state).generation;
        let id = {
            let mut p = self.pending.lock().unwrap_or_else(|e| e.into_inner());
            p.next_id += 1;
            let id = p.next_id;
            p.map.insert(
                id,
                PendingSearch {
                    env: env.clone(),
                    query: query.clone(),
                    generation,
                },
            );
            id
        };
        let params = serde_json::json!({ "query": query });
        let request_failed = self
            .client
            .as_ref()
            .is_some_and(|b| b.request(id, "workspace/symbol", &params).is_err());
        if request_failed {
            // 写帧失败 = 进程已死：摘台账立即回空（读线程 EOF 也在摘,
            // 谁先摘到谁回——不双回执）。
            let removed = self
                .pending
                .lock()
                .unwrap_or_else(|e| e.into_inner())
                .map
                .remove(&id);
            if let Some(p) = removed {
                if env.corr.is_some() {
                    let _ = self.ctx.messaging.reply(
                        env,
                        KIND_CPP_SEARCH_REPLY,
                        Payload::new(SearchHits {
                            query: p.query,
                            hits: Vec::new(),
                        }),
                    );
                }
            }
        }
    }

    /// clangd 目录配置（ask）：校验（ws + 目录）→ **服务唯一写点**落盘 →
    /// 推送新配置 → roots 活跃则立即重启进程（design D10）。
    /// 拒绝路径零写入（spec: Rejection ... no file SHALL be written）。
    fn on_set_clangd_path(&mut self, env: &Envelope) {
        let Ok(req) = env.downcast::<SetClangdPathReq>() else {
            let _ = self.ctx.messaging.reject(env);
            return;
        };
        let reply_err = |svc: &Self, reason: String| {
            if env.corr.is_some() {
                let _ = svc
                    .ctx
                    .messaging
                    .reply(env, KIND_CPP_OP_REPLY, Payload::new(OpResult::Err(reason)));
            }
        };
        // 校验 1: workspace（配置文件的落点, design D10）。
        if req.workspace_dir.as_os_str().is_empty() {
            reply_err(self, "no workspace open".into());
            return;
        }
        // 校验 2: 目录须含可执行 clangd — 拒绝在此, 尚未碰文件。
        if find_clangd_in(&req.clangd_dir).is_none() {
            reply_err(
                self,
                format!(
                    "{} does not contain a clangd executable",
                    req.clangd_dir.display()
                ),
            );
            return;
        }
        // 服务侧唯一写点（design D6）。
        let file = service_config::path(&req.workspace_dir, "clangd");
        let value = req.clangd_dir.to_string_lossy().into_owned();
        if let Err(e) = service_config::save(&file, &value) {
            reply_err(self, format!("save config: {e}"));
            return;
        }
        // 生效：绑定 + 重载 + 即推（面板预填/状态行更新）。
        {
            let mut st = write_of(&self.state);
            bind_workspace(&mut st, &req.workspace_dir);
            push_if_due(&mut st, &Arc::clone(&self.ctx.messaging), true, Instant::now());
        }
        // roots 活跃 → 立即按新配置重启（D10 open question 定案）。
        let active = read_of(&self.state).status.roots.clone();
        if !active.is_empty() {
            let _ = self.launch(active); // 重启失败已落 Failed 快照;
                                         // 配置本身已受理 → 仍回 Ok
        }
        if env.corr.is_some() {
            let _ = self
                .ctx
                .messaging
                .reply(env, KIND_CPP_OP_REPLY, Payload::new(OpResult::Ok(())));
        }
    }

    /// 视图订阅握手（tell）：记 watcher + **即推当前快照**（订阅 = 现状 +
    /// 更新）；带 ws 则绑定重载（design D10: 配置面板开面板即预填）。
    fn on_watch(&mut self, env: &Envelope) {
        let Ok(req) = env.downcast::<WatchReq>() else {
            let _ = self.ctx.messaging.reject(env);
            return;
        };
        let outbound: Arc<dyn Messaging> = Arc::clone(&self.ctx.messaging);
        let mut st = write_of(&self.state);
        st.watcher = Some(env.from.instance_id());
        if let Some(ws) = req.workspace_dir.as_deref() {
            bind_workspace(&mut st, ws);
        }
        push_if_due(&mut st, &outbound, true, Instant::now()); // 现状即达
    }
}

impl Service for CppIndexService {
    /// `loading` 期初始化——**不起线程不 spawn**（进程随首个注入惰性起）。
    fn start(&mut self) -> Result<(), String> {
        Ok(())
    }

    /// driver 顺序 dispatch（同步簿记 + 同步回执）；未知 kind / 载荷类型
    /// 不符 → `reject` 落死信（`TypeMismatch`）。
    fn handle(&mut self, env: Envelope) -> ServiceFuture<'_> {
        match env.kind {
            KIND_CPP_SET_ROOTS => self.on_set_roots(&env),
            KIND_CPP_SEARCH => self.on_search(&env),
            KIND_CPP_SET_CLANGD_PATH => self.on_set_clangd_path(&env),
            KIND_CPP_WATCH => self.on_watch(&env),
            _ => {
                let _ = self.ctx.messaging.reject(&env);
            }
        }
        Box::pin(std::future::ready(()))
    }
}

/// 内部服务工厂（design D1: 与 DLL 服务同一契约，仅符号来源不同）。
pub fn cpp_service_factory(ctx: ServiceCtx) -> Box<dyn Service> {
    Box::new(CppIndexService::new(ctx))
}

/// 实例态契约测试（task 3.2/3.3）：不使用全局锁，每测自建实例并行跑。
#[cfg(test)]
#[path = "instance_tests.rs"]
mod instance_tests;
