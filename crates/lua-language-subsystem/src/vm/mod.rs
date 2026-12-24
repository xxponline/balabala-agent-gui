//! lua 域（Lua 索引）：**域 actor** —— change clean-batch-actor-migration
//! design D2/D6（模板对齐 `asset-subsystem::vm`）。
//!
//! 旧实体壳（`Entity<LuaVM>` + `on_event` 镜像 + corr 台账）整对退役。
//! 三态出口:
//!
//! - **快照** — 版本化 `Arc<LuaVmSnapshot>` 原子发布（`arc-swap` 无锁读）：
//!   索引镜像 + 搜索结果 `(回显 query, 命中)` 同帧发布；
//! - **命令** — root 注入 / 符号搜索经信箱进入，**单写者顺序执行流**
//!   ask 服务（future 直答 + 调用方自持截止）；GUI 不再直接 submit；
//! - **效果** — 注入失败点名回显（spec: failure surfaced naming the
//!   operation）以消息入队，主线程前台 watcher 取件落 notice 红条。
//!   **搜索失败静默**（spec: no error is shown）——只计观测数，不回显。
//!
//! 服务推送（`IndexChanged`）经 `PushPort` typed tell 直达本 actor 信箱；
//! watch 握手在首条命令前自发（幂等，服务重建 ⇒ id 变化自动重发）。
//!
//! 搜索陈旧丢弃：回执自带 query 回显，VM 落镜像时保留回显 —— 视图按
//! 当前输入比对新鲜度（既有 spec 语义逐字保留；串行信箱下回执天然有序，
//! query 回显是第二道保险）。
//!
//! 物理宿主 = 惰性自持的 1-worker runtime（`lua-vm` 线程；asset 同款）。

use std::path::PathBuf;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex, OnceLock};
use std::time::Duration;

use arc_swap::ArcSwapOption;

use crate::contract::{IndexChanged, IndexSnapshot, LuaEvents, SearchReq, SetRootsReq, WatchReq};
use crate::service::LuaIndexService;
use crate::types::SymbolHit;
use app_core::kameo::actor::{Actor, ActorId, ActorRef, Spawn};
use app_core::kameo::error::Infallible;
use app_core::kameo::mailbox;
use app_core::kameo::message::{Context, Message};

/// VM 信箱容量（容量即失败边界）。
pub const VM_MAILBOX_BOUND: usize = 64;

/// ask 截止时限（调用方持有；对齐 asset）。
pub const VM_ASK_TIMEOUT: Duration = Duration::from_secs(5);

/// 版本化快照（读面单元）：不可变，整体替换。
#[derive(Clone, Debug)]
pub struct LuaVmSnapshot {
    /// VM 发布版本（单调；wake 第一道门）。
    pub version: u64,
    /// 索引镜像（None = 首推未达）。
    pub view: Option<IndexSnapshot>,
    /// 搜索结果镜像: (回显 query, 命中)——视图按当前输入比对新鲜度。
    pub hits: Option<(String, Vec<SymbolHit>)>,
}

/// 效果消息：注入失败点名回显（主线程 watcher 取件落红条）。
pub use app_core::contract::lua::Effect as LuaEffect;

/// actor 面计数（薄观测口数据源）。
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct LuaCounters {
    /// 注入命令受理数。
    pub set_roots_sends: usize,
    /// 搜索命令受理数。
    pub search_sends: usize,
    /// try_send 即败数（fail-fast 留痕）。
    pub failed_sends: usize,
    /// ask 超时数。
    pub ask_timeouts: usize,
}

/// 三态出口的共享载体（handle 读 + actor 写）。
#[doc(hidden)]
#[derive(Default)]
pub struct Shared {
    published: ArcSwapOption<LuaVmSnapshot>,
    effects: Mutex<Vec<LuaEffect>>,
    c_set_roots: AtomicUsize,
    c_search: AtomicUsize,
    c_failed: AtomicUsize,
    c_timeout: AtomicUsize,
    #[cfg(test)]
    ask_timeout: Mutex<Option<Duration>>,
}

impl Shared {
    fn ask_timeout(&self) -> Duration {
        #[cfg(test)]
        if let Some(d) = *self.ask_timeout.lock().expect("ask timeout seam poisoned") {
            return d;
        }
        VM_ASK_TIMEOUT
    }

    fn notice(&self, msg: String) {
        self.effects
            .lock()
            .expect("lua effects poisoned")
            .push(LuaEffect::Notice(msg.clone()));
        app_core::log::info!("[notice] {msg}");
    }

    fn counters(&self) -> LuaCounters {
        LuaCounters {
            set_roots_sends: self.c_set_roots.load(Ordering::Relaxed),
            search_sends: self.c_search.load(Ordering::Relaxed),
            failed_sends: self.c_failed.load(Ordering::Relaxed),
            ask_timeouts: self.c_timeout.load(Ordering::Relaxed),
        }
    }
}

/// 域 actor 状态（**唯一写者**）。
pub struct LuaVM {
    svc: Option<ActorRef<LuaIndexService>>,
    me: ActorRef<Self>,
    shared: Arc<Shared>,
    view: Option<IndexSnapshot>,
    hits: Option<(String, Vec<SymbolHit>)>,
    version: u64,
    watched_for: Option<ActorId>,
}

#[derive(Clone)]
struct VmSetService(Option<ActorRef<LuaIndexService>>);
#[derive(Clone)]
struct VmSetRoots(Vec<PathBuf>);
#[derive(Clone)]
struct VmSearch(String);

/// `LuaEvents` 接收半边：服务推口（命名 trait）→ VM actor tell。
pub(crate) struct VmEvents(pub(crate) ActorRef<LuaVM>);
impl LuaEvents for VmEvents {
    fn on_index_changed(&self, event: IndexChanged) {
        let _ = self.0.tell(event).try_send();
    }
}

impl Actor for LuaVM {
    type Args = (Option<ActorRef<LuaIndexService>>, Arc<Shared>);
    type Error = Infallible;

    async fn on_start((svc, shared): Self::Args, me: ActorRef<Self>) -> Result<Self, Self::Error> {
        Ok(Self {
            svc,
            me,
            shared,
            view: None,
            hits: None,
            version: 0,
            watched_for: None,
        })
    }
}

impl LuaVM {
    fn publish(&mut self) {
        self.version += 1;
        self.shared.published.store(Some(Arc::new(LuaVmSnapshot {
            version: self.version,
            view: self.view.clone(),
            hits: self.hits.clone(),
        })));
    }

    fn ensure_service(&mut self) -> Option<ActorRef<LuaIndexService>> {
        let svc = self.svc.clone()?;
        if self.watched_for != Some(svc.id()) {
            let req = WatchReq {
                vm: Arc::new(VmEvents(self.me.clone())),
            };
            match svc.tell(req).try_send() {
                Ok(()) => self.watched_for = Some(svc.id()),
                Err(_) => {
                    self.shared.c_failed.fetch_add(1, Ordering::Relaxed);
                }
            }
        }
        Some(svc)
    }

    /// 注入出站 ask：失败点名（spec: naming the operation）；受理即返回
    /// （索引经推送落地）。
    async fn pump_set_roots(&mut self, roots: Vec<PathBuf>) {
        let Some(svc) = self.ensure_service() else {
            self.shared.notice("注入失败: 服务未就绪".to_string());
            return;
        };
        match app_core::tokio::time::timeout(
            self.shared.ask_timeout(),
            svc.ask(SetRootsReq { roots }),
        )
        .await
        {
            Ok(Ok(_)) => {} // 受理 — 镜像随 IndexChanged 推送落地
            Ok(Err(app_core::kameo::error::SendError::HandlerError(msg))) => {
                self.shared.notice(format!("注入失败: {msg}"));
            }
            Ok(Err(_)) => {
                self.shared.c_failed.fetch_add(1, Ordering::Relaxed);
                self.shared.notice("注入失败: 服务不可达".to_string());
            }
            Err(_) => {
                self.shared.c_timeout.fetch_add(1, Ordering::Relaxed);
                self.shared.notice("注入失败: 超时".to_string());
            }
        }
    }

    /// 搜索出站 ask：失败**静默**（spec: no error is shown）——只计观测数；
    /// 成功落镜像（query 回显保留，视图比对新鲜度）。
    async fn pump_search(&mut self, query: String) {
        let Some(svc) = self.ensure_service() else {
            return; // 静默
        };
        match app_core::tokio::time::timeout(
            self.shared.ask_timeout(),
            svc.ask(SearchReq { query }),
        )
        .await
        {
            Ok(Ok(hits)) => {
                self.hits = Some((hits.query, hits.hits));
                self.publish();
            }
            Ok(Err(app_core::kameo::error::SendError::HandlerError(_))) => {
                // 服务结构化错误 — 搜索面静默（无此分支预期, 防御计数）。
                self.shared.c_failed.fetch_add(1, Ordering::Relaxed);
            }
            Ok(Err(_)) => {
                self.shared.c_failed.fetch_add(1, Ordering::Relaxed);
            }
            Err(_) => {
                self.shared.c_timeout.fetch_add(1, Ordering::Relaxed);
            }
        }
    }
}

impl Message<VmSetService> for LuaVM {
    type Reply = ();
    async fn handle(
        &mut self,
        msg: VmSetService,
        _ctx: &mut Context<Self, Self::Reply>,
    ) -> Self::Reply {
        if msg.0.as_ref().map(|r| r.id()) != self.svc.as_ref().map(|r| r.id()) {
            self.svc = msg.0;
            self.watched_for = None;
        }
    }
}

impl Message<VmSetRoots> for LuaVM {
    type Reply = ();
    async fn handle(
        &mut self,
        msg: VmSetRoots,
        _ctx: &mut Context<Self, Self::Reply>,
    ) -> Self::Reply {
        self.pump_set_roots(msg.0).await;
    }
}

impl Message<VmSearch> for LuaVM {
    type Reply = ();
    async fn handle(
        &mut self,
        msg: VmSearch,
        _ctx: &mut Context<Self, Self::Reply>,
    ) -> Self::Reply {
        self.pump_search(msg.0).await;
    }
}

/// 服务推送入口：索引镜像整体替换 + 发布新版。
impl Message<IndexChanged> for LuaVM {
    type Reply = ();
    async fn handle(
        &mut self,
        msg: IndexChanged,
        _ctx: &mut Context<Self, Self::Reply>,
    ) -> Self::Reply {
        self.view = Some(msg.0);
        self.publish();
    }
}

// ---------------- handle（GUI 侧唯一入口） ----------------

fn vm_runtime() -> &'static app_core::tokio::runtime::Runtime {
    static RT: OnceLock<app_core::tokio::runtime::Runtime> = OnceLock::new();
    RT.get_or_init(|| {
        app_core::tokio::runtime::Builder::new_multi_thread()
            .worker_threads(1)
            .enable_all()
            .thread_name("lua-vm")
            .build()
            .expect("lua-vm runtime")
    })
}

/// 域 handle（克隆廉价；装配期注入）。
#[derive(Clone)]
pub struct LuaDomain {
    vm: ActorRef<LuaVM>,
    shared: Arc<Shared>,
}

impl LuaDomain {
    /// 起域 actor（有界信箱 fail-fast；服务句柄从 manager 实例槽直注）。
    pub fn spawn(service: Option<ActorRef<LuaIndexService>>) -> Self {
        let rt = vm_runtime();
        let _guard = rt.enter();
        let shared = Arc::new(Shared::default());
        let vm = LuaVM::spawn_with_mailbox(
            (service, shared.clone()),
            mailbox::bounded::<LuaVM>(VM_MAILBOX_BOUND),
        );
        drop(_guard);
        Self { vm, shared }
    }

    /// 服务句柄换绑（实例重建路径; 同 id 幂等）。
    pub fn set_service(&self, service: Option<ActorRef<LuaIndexService>>) {
        let _ = self.send(VmSetService(service));
    }

    pub fn snapshot(&self) -> Option<Arc<LuaVmSnapshot>> {
        self.shared.published.load_full()
    }

    pub fn version(&self) -> u64 {
        self.snapshot().map_or(0, |s| s.version)
    }

    /// 索引镜像（debug 视图读口）。
    pub fn view(&self) -> Option<IndexSnapshot> {
        self.snapshot().and_then(|s| s.view.clone())
    }

    /// 搜索结果镜像（debug 视图读口）。
    pub fn hits(&self) -> Option<(String, Vec<SymbolHit>)> {
        self.snapshot().and_then(|s| s.hits.clone())
    }

    /// 取件效果消息（主线程 watcher 每拍调用）。
    pub fn take_effects(&self) -> Vec<LuaEffect> {
        std::mem::take(&mut *self.shared.effects.lock().expect("lua effects poisoned"))
    }

    pub fn counters(&self) -> LuaCounters {
        self.shared.counters()
    }

    /// root 注入命令。返回 `false` = 投递即败（信箱满/actor 已停）。
    pub fn set_roots(&self, roots: Vec<PathBuf>) -> bool {
        self.shared.c_set_roots.fetch_add(1, Ordering::Relaxed);
        self.send(VmSetRoots(roots))
    }

    /// 符号搜索命令（实时搜索 = 每次输入变化一发）。
    pub fn search(&self, query: String) -> bool {
        self.shared.c_search.fetch_add(1, Ordering::Relaxed);
        self.send(VmSearch(query))
    }

    fn send<M>(&self, msg: M) -> bool
    where
        LuaVM: Message<M, Reply = ()>,
        M: Send + Clone + 'static,
    {
        match self.vm.tell(msg).try_send() {
            Ok(()) => true,
            Err(_) => {
                self.shared.c_failed.fetch_add(1, Ordering::Relaxed);
                app_core::log::warn!("lua vm mailbox full/stopped; command dropped");
                false
            }
        }
    }
}

impl app_core::contract::lua::LuaVm for LuaDomain {
    fn version(&self) -> u64 {
        LuaDomain::version(self)
    }
    fn view(&self) -> Option<IndexSnapshot> {
        LuaDomain::view(self)
    }
    fn hits(&self) -> Option<(String, Vec<SymbolHit>)> {
        LuaDomain::hits(self)
    }
    fn take_effects(&self) -> Vec<app_core::contract::lua::Effect> {
        LuaDomain::take_effects(self)
    }
    fn set_roots(&self, roots: Vec<PathBuf>) -> bool {
        LuaDomain::set_roots(self, roots)
    }
    fn search(&self, query: String) -> bool {
        LuaDomain::search(self, query)
    }
}

#[cfg(test)]
mod tests;
