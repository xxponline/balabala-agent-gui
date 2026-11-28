//! 服务核心 — 实例态状态 (change lua-language-service-bus design D1) +
//! 单 worker 线程 (design D5) + 总线服务面 (`LuaIndexService`)。
//!
//! **状态随实例走**: [`ServiceState`] 包在实例自己的
//! `Arc<RwLock<…>>` 里 (backend/status/diagnostics/generation/watcher/
//! last_push); `handle()` 的注入分支做全量替换同步半边
//! ([`begin_reindex`]), worker 线程惰性起、实例 drop 即退。
//! 公开面只剩 [`crate::contract`] (注入/搜索 ask、状态推送 tell)——
//! 自由函数已随单例退役 (spec: reachable only through the bus)。
//!
//! **worker 纪律 (design D5)**:
//! - 重活 (建后端 = init_std_lib + fs 收集) 在**锁外**做;
//! - 装入/分批喂文件/落诊断各持**短写锁**, 批间释放 — 读方 (search/
//!   diagnostics) 只等当前一批, 看到"已索引的部分状态" (spec: 不等待整轮);
//! - 代际 `generation` 每阶段在锁内比对 — 新注入使陈旧 job 在下一个
//!   检查点中止, 陈旧结果永不落地 (spec: 全量替换 + abort)。
//!
//! **推送 (design D4)**: 状态写点 [`push_if_due`] — phase/roots 翻转必推,
//! 进度 ≥1s 节流, 快照 (`IndexSnapshot`) 带内直推 watcher。

use std::path::PathBuf;
use std::sync::{Arc, mpsc, RwLock, RwLockReadGuard, RwLockWriteGuard};
use std::time::{Duration, Instant};

use crate::backend::{Backend, create_backend};
use crate::contract::{
    KIND_LUA_INDEX_CHANGED, KIND_LUA_OP_REPLY, KIND_LUA_SEARCH, KIND_LUA_SEARCH_REPLY,
    KIND_LUA_SET_ROOTS, KIND_LUA_WATCH, IndexSnapshot, OpResult, SearchHits, SearchReq,
    SetRootsReq, WatchReq,
};
use crate::types::{IndexPhase, IndexStatus, LuaDiagnostic};
use service_core::{
    Envelope, InstanceId, Messaging, Payload, Route, Service, ServiceCtx, ServiceFuture,
};

/// 分批喂文件的批大小: 每批一记短写锁 — 读方最坏等一批 (design D5)。
const CHUNK: usize = 32;

/// 后台任务: 按代际全量重建索引 (唯一任务类型, 单 worker 串行消费);
/// 由 `handle()` 的注入分支投递给惰性 worker。
pub(crate) enum Job {
    Reindex {
        roots: Vec<PathBuf>,
        generation: u64,
    },
}

/// 状态核心 (change lua-language-service-bus design D1: 实例自持
/// `Arc<RwLock<…>>`, 单例已退役)。
pub(crate) struct ServiceState {
    /// 当前后端; `None` = 无 workspace (查询返回空 — spec: no workspace)。
    /// 注入同步半边置 None → 旧 roots 立即不可见 (全量替换)。
    backend: Option<Box<dyn Backend>>,
    /// 对外状态快照 (查询克隆出去)。
    status: IndexStatus,
    /// 最近一次成功落定的诊断 (陈旧 sweep 永不覆盖 — 代际守卫)。
    diagnostics: Vec<LuaDiagnostic>,
    /// 注入代际: 每次注入递增; worker 各阶段在锁内比对,
    /// 不符即中止 — design D5 的 abort flag (代际即旗标)。
    generation: u64,
    /// 视图订阅者 (watch 握手写入; 单订阅者, 对齐 asset/solution/agent
    /// 形态)。
    watcher: Option<InstanceId>,
    /// 上次推送时钟 (design D4 节流的**可注入字段**): phase/roots 翻转
    /// 必推, 进度距它 ≥ [`PUSH_INTERVAL`] 才推; 未握手不记钟。
    last_push: Option<Instant>,
}

impl ServiceState {
    pub(crate) fn new() -> Self {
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
            watcher: None,
            last_push: None,
        }
    }
}

/// 读锁 — 毒锁恢复 (worker 若持锁 panic, 查询面不随之瘫痪)。
fn read_of(state: &RwLock<ServiceState>) -> RwLockReadGuard<'_, ServiceState> {
    state.read().unwrap_or_else(|p| p.into_inner())
}

fn write_of(state: &RwLock<ServiceState>) -> RwLockWriteGuard<'_, ServiceState> {
    state.write().unwrap_or_else(|p| p.into_inner())
}

/// 起一条索引 worker 线程, 线程持有 `state` 的 `Arc` 克隆。
///
/// **channel 关闭即退**: 全部 `Sender` drop 后 `recv` 出错、循环退出
/// (实例面 unload = 实例 drop = Sender drop ⇒ worker 自然停, 无泄漏形状)。
pub(crate) fn spawn_worker(state: Arc<RwLock<ServiceState>>, outbound: Outbound) -> mpsc::Sender<Job> {
    let (tx, rx) = mpsc::channel();
    std::thread::Builder::new()
        .name("lua-index-worker".into())
        .spawn(move || worker_loop(rx, state, outbound))
        .expect("spawn lua-index-worker");
    tx
}

fn worker_loop(rx: mpsc::Receiver<Job>, state: Arc<RwLock<ServiceState>>, outbound: Outbound) {
    while let Ok(job) = rx.recv() {
        match job {
            Job::Reindex { roots, generation } => run_reindex(&state, &outbound, generation, &roots),
        }
    }
}

// ---------- 共享核心 (实例态; 逻辑以 &RwLock 为入参便于测试直驱) ----------

/// 出站推送能力 (`ctx.messaging`;快照带内直推 watcher)。
type Outbound = Arc<dyn Messaging>;

/// 进度推送间隔 (design D4): phase/roots 翻转必推, 进度至多 1/s
/// (spec: progress updates at most one per second)。
const PUSH_INTERVAL: Duration = Duration::from_secs(1);

/// 推送到点判定 (task 1.5: 上次推送时钟作可注入字段——纯函数便于断言)。
fn push_due(last_push: Option<Instant>, force: bool, now: Instant) -> bool {
    force || last_push.is_none_or(|t| now.duration_since(t) >= PUSH_INTERVAL)
}

/// 状态写点的推送 (design D4): **持写锁时调用**, 快照带内直推 watcher。
/// - `force` = phase/roots 翻转 (必推); 否则受 [`PUSH_INTERVAL`] 节流;
/// - 单例面 outbound 恒 `None` → 零推送;
/// - 未握手 (watcher=None) 不推也不记钟 — 握手后首个写点即达。
fn push_if_due(st: &mut ServiceState, outbound: &Outbound, force: bool, now: Instant) {
    if !push_due(st.last_push, force, now) {
        return;
    }
    let Some(watcher) = st.watcher else {
        return; // 未握手
    };
    st.last_push = Some(now);
    let snap = IndexSnapshot {
        status: st.status.clone(),
        diagnostics: Arc::from(st.diagnostics.as_slice()),
    };
    let _ = outbound.tell(Envelope::new(
        Route::Instance(watcher),
        outbound.self_address(),
        KIND_LUA_INDEX_CHANGED,
        Payload::new(snap),
    ));
}

/// 全量替换注入的**同步半边** (change lua-language-service-bus design D1):
/// 代际递增 + 丢弃旧后端 + 状态复位 — µs 级, 索引本身由调用方投递
/// [`Job::Reindex`] 给自己的惰性 worker。
///
/// 返回新代际。`roots` 为空 = 清空 workspace (phase → Empty, 不投任务)。
pub(crate) fn begin_reindex(
    state: &RwLock<ServiceState>,
    roots: &[PathBuf],
    outbound: &Outbound,
) -> u64 {
    let mut st = write_of(state);
    st.generation += 1;
    let generation = st.generation;
    // 翻转判定先于改写: phase 或 roots 变了即必推 (spec: 注入即刻可见)。
    let new_phase = if roots.is_empty() {
        IndexPhase::Empty
    } else {
        IndexPhase::InProgress
    };
    let force = st.status.phase != new_phase || st.status.roots != roots;
    // 全量替换的同步半边: 旧后端立离场 → 查询即刻不见旧 roots。
    st.backend = None;
    st.diagnostics.clear();
    st.status = IndexStatus {
        roots: roots.to_vec(),
        file_count: 0,
        elapsed_ms: None,
        phase: new_phase,
        error: None,
    };
    // 注入即推 (InProgress/Empty 快照带内 — spec: in-progress promptly)。
    push_if_due(&mut st, outbound, force, Instant::now());
    generation
}

/// 代际仍当前? (调用方须持锁 — 状态与代际原子比对)。
fn is_current(st: &ServiceState, generation: u64) -> bool {
    st.generation == generation
}

fn run_reindex(
    state: &RwLock<ServiceState>,
    outbound: &Outbound,
    generation: u64,
    roots: &[PathBuf],
) {
    // 阶段 0: 入队即过期 (连续注入) → 直接跳过。
    if read_of(state).generation != generation {
        return;
    }
    let started = Instant::now();

    // 阶段 1: 锁外重活 — 建后端 (init_std_lib + fs 收集全部内容)。
    let (backend, files) = match create_backend(roots) {
        Ok(x) => x,
        Err(e) => {
            fail(state, outbound, generation, e);
            return;
        }
    };
    if read_of(state).generation != generation {
        return;
    }

    // 阶段 2: 装入 (短写锁) — 从此查询可见该后端 (尚无 workspace 文件)。
    {
        let mut st = write_of(state);
        if !is_current(&st, generation) {
            return;
        }
        st.backend = Some(backend);
    }

    // 阶段 3: 分批喂文件 — 每批一记短写锁, 批间读方插队,
    // 查询看到"已索引的部分状态" (spec: 不等待整轮分析)。
    let mut remaining = files;
    while !remaining.is_empty() {
        if read_of(state).generation != generation {
            return; // 新注入接管 — 本 job 中止
        }
        let n = remaining.len().min(CHUNK);
        let chunk: Vec<_> = remaining.drain(..n).collect();
        let mut st = write_of(state);
        if !is_current(&st, generation) {
            return;
        }
        let Some(b) = st.backend.as_mut() else {
            return; // 不可达 (本 job 装入) — 防御
        };
        b.index_chunk(chunk);
        st.status.file_count += n;
        // 进度推送 (非翻转 → 受 1/s 节流; design D4)。
        push_if_due(&mut st, outbound, false, Instant::now());
    }

    // 阶段 4: 索引完成 — elapsed 落快照 (phase 仍 InProgress, 诊断随后)。
    {
        let mut st = write_of(state);
        if !is_current(&st, generation) {
            return;
        }
        st.status.elapsed_ms = Some(started.elapsed().as_millis() as u64);
        push_if_due(&mut st, outbound, false, Instant::now());
    }

    // 阶段 5: 诊断扫描 — 逐文件短读锁; 每文件前比对代际,
    // 新注入即中止且**已收集部分不落地** (spec: abort stale run)。
    let targets = {
        let st = read_of(state);
        if !is_current(&st, generation) {
            return;
        }
        match &st.backend {
            Some(b) => b.workspace_files(),
            None => return,
        }
    };
    let mut collected = Vec::new();
    for path in &targets {
        let batch = {
            let st = read_of(state);
            if !is_current(&st, generation) {
                return; // 中止: 陈旧 sweep 结果丢弃
            }
            match &st.backend {
                Some(b) => b.diagnose(path),
                None => return,
            }
        };
        collected.extend(batch);
    }

    // 阶段 6: 落定 — 诊断 + Idle (一个 job 的完整终点)。
    {
        let mut st = write_of(state);
        if !is_current(&st, generation) {
            return;
        }
        st.diagnostics = collected;
        st.status.phase = IndexPhase::Idle;
        // Idle 翻转必推: status + 诊断一并带内 (spec: lands together)。
        push_if_due(&mut st, outbound, true, Instant::now());
    }
}

/// job 失败 (root 非法等) — 代际仍当前才落 Failed。
fn fail(state: &RwLock<ServiceState>, outbound: &Outbound, generation: u64, error: String) {
    let mut st = write_of(state);
    if is_current(&st, generation) {
        st.status.phase = IndexPhase::Failed;
        st.status.error = Some(error);
        push_if_due(&mut st, outbound, true, Instant::now());
    }
}

// ---------- 总线实例面 (change lua-language-service-bus design D1/D5) ----------

/// lua 总线服务实例 (change lua-language-service-bus design D1):
/// 状态、worker 生命周期、订阅者全部随实例走 (unload 即释放),
/// 核心逻辑以 [`ServiceState`] + `&RwLock` 为入参便于测试直驱。
pub struct LuaIndexService {
    ctx: ServiceCtx,
    /// 状态核心 (实例自持 `Arc`; 单例已退役)。
    state: Arc<RwLock<ServiceState>>,
    /// 索引 worker——**惰性**: 首个 `set_roots` 才起 (design D5: 不注入
    /// 不起索引; release idle 实例零线程)。实例 drop ⇒ Sender drop ⇒
    /// channel 关闭 ⇒ worker 循环退出 (unload 自然停线程)。
    worker: Option<mpsc::Sender<Job>>,
}

impl LuaIndexService {
    pub fn new(ctx: ServiceCtx) -> Self {
        Self {
            ctx,
            state: Arc::new(RwLock::new(ServiceState::new())),
            worker: None,
        }
    }

    /// root 注入 (ask): 同步半边 µs 级 + 惰性起 worker 投递重建任务,
    /// **受理即回执** (索引后台跑, 结果经推送到达)。
    fn on_set_roots(&mut self, env: &Envelope) {
        let Ok(req) = env.downcast::<SetRootsReq>() else {
            let _ = self.ctx.messaging.reject(env);
            return;
        };
        // 共享核心: 代际递增 + 全量替换状态复位 + 注入即推。
        let outbound: Outbound = Arc::clone(&self.ctx.messaging);
        let generation = begin_reindex(&self.state, &req.roots, &outbound);
        if !req.roots.is_empty() {
            let state = Arc::clone(&self.state);
            let worker = self
                .worker
                .get_or_insert_with(|| spawn_worker(state, outbound.clone()));
            let _ = worker.send(Job::Reindex {
                roots: req.roots.clone(),
                generation,
            });
        }
        if env.corr.is_some() {
            let _ = self.ctx.messaging.reply(
                env,
                KIND_LUA_OP_REPLY,
                Payload::new(OpResult::Ok(())),
            );
        }
    }

    /// 符号搜索 (ask): 读锁 + 线性扫描同步答, **回执回显 query**
    /// (design D3: 宿主按它丢陈旧回执); 无 workspace → 空表。
    fn on_search(&mut self, env: &Envelope) {
        let Ok(req) = env.downcast::<SearchReq>() else {
            let _ = self.ctx.messaging.reject(env);
            return;
        };
        let query = req.query.clone();
        let hits = {
            let st = read_of(&self.state);
            match &st.backend {
                Some(b) => b.search(&query),
                None => Vec::new(),
            }
        };
        if env.corr.is_some() {
            let _ = self.ctx.messaging.reply(
                env,
                KIND_LUA_SEARCH_REPLY,
                Payload::new(SearchHits { query, hits }),
            );
        }
    }

    /// 视图订阅握手 (tell): 记 watcher——单订阅者, 对齐 asset/solution。
    fn on_watch(&mut self, env: &Envelope) {
        if env.downcast::<WatchReq>().is_err() {
            let _ = self.ctx.messaging.reject(env);
            return;
        }
        let mut st = write_of(&self.state);
        st.watcher = Some(env.from.instance_id());
    }
}

impl Service for LuaIndexService {
    /// `loading` 期初始化——**不起线程** (design D5: worker 惰性)。
    fn start(&mut self) -> Result<(), String> {
        Ok(())
    }

    /// driver 顺序 dispatch (同步簿记 + 同步回执, 对齐 asset 形态);
    /// 未知 kind / 载荷类型不符 → `reject` 落死信 (`TypeMismatch`)。
    fn handle(&mut self, env: Envelope) -> ServiceFuture<'_> {
        match env.kind {
            KIND_LUA_SET_ROOTS => self.on_set_roots(&env),
            KIND_LUA_SEARCH => self.on_search(&env),
            KIND_LUA_WATCH => self.on_watch(&env),
            _ => {
                let _ = self.ctx.messaging.reject(&env);
            }
        }
        Box::pin(std::future::ready(()))
    }
}

/// 内部服务工厂 (design D1: 与 DLL 服务同一契约, 仅符号来源不同)。
pub fn lua_service_factory(ctx: ServiceCtx) -> Box<dyn Service> {
    Box::new(LuaIndexService::new(ctx))
}

/// 实例态契约测试 (task 1.4/4.1): 不用 TEST_LOCK, 每测自建实例并行跑。
#[cfg(test)]
#[path = "instance_tests.rs"]
mod instance_tests;
