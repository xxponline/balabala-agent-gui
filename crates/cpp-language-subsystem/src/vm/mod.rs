//! cpp 域（C++ 索引）：**域 actor** —— change clean-batch-actor-migration
//! design D3/D6（模板对齐 `lua-language-subsystem::vm` + 配置命令）。
//!
//! 三态出口：版本化快照（索引镜像 + 搜索命中）/ 命令（注入/搜索/clangd
//! 配置/ watch 绑定）/ 效果（注入与配置失败点名；搜索失败静默）。
//! 搜索走**嵌入式回执通道**（`SearchCall` + oneshot，调用方自持截止）；
//! 服务推送（`IndexChanged`）经 `PushPort` 直达。watch 握手携当前
//! workspace（配置面板预填源，design D10）。

use std::path::PathBuf;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex, OnceLock};
use std::time::Duration;

use arc_swap::ArcSwapOption;

use crate::contract::{
    CppEvents, IndexChanged, IndexSnapshot, SearchCall, SetClangdPathReq, SetRootsReq, WatchReq,
};
use crate::service::CppIndexService;
use crate::types::SymbolHit;
use app_core::kameo::actor::{Actor, ActorId, ActorRef, Spawn};
use app_core::kameo::error::Infallible;
use app_core::kameo::mailbox;
use app_core::kameo::message::{Context, Message};
use app_core::tokio::sync::oneshot;

pub const VM_MAILBOX_BOUND: usize = 64;
pub const VM_ASK_TIMEOUT: Duration = Duration::from_secs(5);

/// 版本化快照（读面单元）。
#[derive(Clone, Debug)]
pub struct CppVmSnapshot {
    pub version: u64,
    pub view: Option<IndexSnapshot>,
    pub hits: Option<(String, Vec<SymbolHit>)>,
}

/// 效果消息：注入/配置失败点名（搜索失败静默不入队）。
pub use app_core::contract::cpp::Effect as CppEffect;

/// actor 面计数。
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct CppCounters {
    pub set_roots_sends: usize,
    pub search_sends: usize,
    pub config_sends: usize,
    pub failed_sends: usize,
    pub ask_timeouts: usize,
}

#[doc(hidden)]
#[derive(Default)]
pub struct Shared {
    published: ArcSwapOption<CppVmSnapshot>,
    effects: Mutex<Vec<CppEffect>>,
    c_set_roots: AtomicUsize,
    c_search: AtomicUsize,
    c_config: AtomicUsize,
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
            .expect("cpp effects poisoned")
            .push(CppEffect::Notice(msg.clone()));
        app_core::log::info!("[notice] {msg}");
    }

    fn counters(&self) -> CppCounters {
        CppCounters {
            set_roots_sends: self.c_set_roots.load(Ordering::Relaxed),
            search_sends: self.c_search.load(Ordering::Relaxed),
            config_sends: self.c_config.load(Ordering::Relaxed),
            failed_sends: self.c_failed.load(Ordering::Relaxed),
            ask_timeouts: self.c_timeout.load(Ordering::Relaxed),
        }
    }
}

/// 域 actor 状态（唯一写者）。
pub struct CppVM {
    svc: Option<ActorRef<CppIndexService>>,
    me: ActorRef<Self>,
    shared: Arc<Shared>,
    view: Option<IndexSnapshot>,
    hits: Option<(String, Vec<SymbolHit>)>,
    version: u64,
    watched_for: Option<ActorId>,
    /// 最近 workspace（watch 握手携带，配置面板预填源）。
    ws: Option<PathBuf>,
}

#[derive(Clone)]
struct VmSetService(Option<ActorRef<CppIndexService>>);
#[derive(Clone)]
struct VmSetRoots(Vec<PathBuf>, Option<PathBuf>);
#[derive(Clone)]
struct VmSearch(String);
#[derive(Clone)]
struct VmSetClangdPath(PathBuf, PathBuf);
#[derive(Clone)]
struct VmWatch(Option<PathBuf>);

/// `CppEvents` 接收半边：服务推口（命名 trait）→ VM actor tell。
pub(crate) struct VmEvents(pub(crate) ActorRef<CppVM>);
impl CppEvents for VmEvents {
    fn on_index_changed(&self, event: IndexChanged) {
        let _ = self.0.tell(event).try_send();
    }
}

impl Actor for CppVM {
    type Args = (Option<ActorRef<CppIndexService>>, Arc<Shared>);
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
            ws: None,
        })
    }
}

impl CppVM {
    fn publish(&mut self) {
        self.version += 1;
        self.shared.published.store(Some(Arc::new(CppVmSnapshot {
            version: self.version,
            view: self.view.clone(),
            hits: self.hits.clone(),
        })));
    }

    fn ensure_service(&mut self) -> Option<ActorRef<CppIndexService>> {
        let svc = self.svc.clone()?;
        if self.watched_for != Some(svc.id()) {
            let req = WatchReq {
                vm: Arc::new(VmEvents(self.me.clone())),
                workspace_dir: self.ws.clone(),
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

    async fn pump_set_roots(&mut self, roots: Vec<PathBuf>, ws: Option<PathBuf>) {
        if let Some(ws) = &ws {
            self.ws = Some(ws.clone());
        }
        let Some(svc) = self.ensure_service() else {
            self.shared.notice("C++ 注入失败: 服务未就绪".to_string());
            return;
        };
        match app_core::tokio::time::timeout(
            self.shared.ask_timeout(),
            svc.ask(SetRootsReq {
                roots,
                workspace_dir: ws,
            }),
        )
        .await
        {
            Ok(Ok(_)) => {}
            Ok(Err(app_core::kameo::error::SendError::HandlerError(msg))) => {
                self.shared.notice(format!("C++ 注入失败: {msg}"));
            }
            Ok(Err(_)) => {
                self.shared.c_failed.fetch_add(1, Ordering::Relaxed);
                self.shared.notice("C++ 注入失败: 服务不可达".to_string());
            }
            Err(_) => {
                self.shared.c_timeout.fetch_add(1, Ordering::Relaxed);
                self.shared.notice("C++ 注入失败: 超时".to_string());
            }
        }
    }

    /// 搜索：嵌入式回执通道 + 截止；失败静默（spec: no error is shown）。
    async fn pump_search(&mut self, query: String) {
        let Some(svc) = self.ensure_service() else {
            return;
        };
        let (tx, rx) = oneshot::channel();
        if svc
            .tell(SearchCall {
                query: query.clone(),
                reply: tx,
            })
            .try_send()
            .is_err()
        {
            self.shared.c_failed.fetch_add(1, Ordering::Relaxed);
            return;
        }
        match app_core::tokio::time::timeout(self.shared.ask_timeout(), rx).await {
            Ok(Ok(hits)) => {
                self.hits = Some((hits.query, hits.hits));
                self.publish();
            }
            Ok(Err(_)) => {
                self.shared.c_failed.fetch_add(1, Ordering::Relaxed);
            }
            Err(_) => {
                self.shared.c_timeout.fetch_add(1, Ordering::Relaxed);
            }
        }
    }

    async fn pump_config(&mut self, ws: PathBuf, dir: PathBuf) {
        self.ws = Some(ws.clone());
        let Some(svc) = self.ensure_service() else {
            self.shared
                .notice("clangd 配置失败: 服务未就绪".to_string());
            return;
        };
        match app_core::tokio::time::timeout(
            self.shared.ask_timeout(),
            svc.ask(SetClangdPathReq {
                workspace_dir: ws,
                clangd_dir: dir,
            }),
        )
        .await
        {
            Ok(Ok(_)) => {}
            Ok(Err(app_core::kameo::error::SendError::HandlerError(msg))) => {
                self.shared.notice(format!("clangd 配置失败: {msg}"));
            }
            Ok(Err(_)) => {
                self.shared.c_failed.fetch_add(1, Ordering::Relaxed);
                self.shared
                    .notice("clangd 配置失败: 服务不可达".to_string());
            }
            Err(_) => {
                self.shared.c_timeout.fetch_add(1, Ordering::Relaxed);
                self.shared.notice("clangd 配置失败: 超时".to_string());
            }
        }
    }

    fn pump_watch(&mut self, ws: Option<PathBuf>) {
        if let Some(ws) = &ws {
            self.ws = Some(ws.clone());
        }
        let Some(svc) = self.ensure_service() else {
            return;
        };
        // 显式 watch（配置面板开面板绑定）：重置握手位强制重发带 ws。
        self.watched_for = None;
        let req = WatchReq {
            vm: Arc::new(VmEvents(self.me.clone())),
            workspace_dir: ws,
        };
        match svc.tell(req).try_send() {
            Ok(()) => self.watched_for = Some(svc.id()),
            Err(_) => {
                self.shared.c_failed.fetch_add(1, Ordering::Relaxed);
            }
        }
    }
}

impl Message<VmSetService> for CppVM {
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

impl Message<VmSetRoots> for CppVM {
    type Reply = ();
    async fn handle(
        &mut self,
        msg: VmSetRoots,
        _ctx: &mut Context<Self, Self::Reply>,
    ) -> Self::Reply {
        self.pump_set_roots(msg.0, msg.1).await;
    }
}

impl Message<VmSearch> for CppVM {
    type Reply = ();
    async fn handle(
        &mut self,
        msg: VmSearch,
        _ctx: &mut Context<Self, Self::Reply>,
    ) -> Self::Reply {
        self.pump_search(msg.0).await;
    }
}

impl Message<VmSetClangdPath> for CppVM {
    type Reply = ();
    async fn handle(
        &mut self,
        msg: VmSetClangdPath,
        _ctx: &mut Context<Self, Self::Reply>,
    ) -> Self::Reply {
        self.pump_config(msg.0, msg.1).await;
    }
}

impl Message<VmWatch> for CppVM {
    type Reply = ();
    async fn handle(&mut self, msg: VmWatch, _ctx: &mut Context<Self, Self::Reply>) -> Self::Reply {
        self.pump_watch(msg.0);
    }
}

impl Message<IndexChanged> for CppVM {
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

// ---------------- handle ----------------

fn vm_runtime() -> &'static app_core::tokio::runtime::Runtime {
    static RT: OnceLock<app_core::tokio::runtime::Runtime> = OnceLock::new();
    RT.get_or_init(|| {
        app_core::tokio::runtime::Builder::new_multi_thread()
            .worker_threads(1)
            .enable_all()
            .thread_name("cpp-vm")
            .build()
            .expect("cpp-vm runtime")
    })
}

#[derive(Clone)]
pub struct CppDomain {
    vm: ActorRef<CppVM>,
    shared: Arc<Shared>,
}

impl CppDomain {
    pub fn spawn(service: Option<ActorRef<CppIndexService>>) -> Self {
        let rt = vm_runtime();
        let _guard = rt.enter();
        let shared = Arc::new(Shared::default());
        let vm = CppVM::spawn_with_mailbox(
            (service, shared.clone()),
            mailbox::bounded::<CppVM>(VM_MAILBOX_BOUND),
        );
        drop(_guard);
        Self { vm, shared }
    }

    pub fn set_service(&self, service: Option<ActorRef<CppIndexService>>) {
        let _ = self.send(VmSetService(service));
    }

    pub fn snapshot(&self) -> Option<Arc<CppVmSnapshot>> {
        self.shared.published.load_full()
    }

    pub fn version(&self) -> u64 {
        self.snapshot().map_or(0, |s| s.version)
    }

    pub fn view(&self) -> Option<IndexSnapshot> {
        self.snapshot().and_then(|s| s.view.clone())
    }

    pub fn hits(&self) -> Option<(String, Vec<SymbolHit>)> {
        self.snapshot().and_then(|s| s.hits.clone())
    }

    pub fn take_effects(&self) -> Vec<CppEffect> {
        std::mem::take(&mut *self.shared.effects.lock().expect("cpp effects poisoned"))
    }

    pub fn counters(&self) -> CppCounters {
        self.shared.counters()
    }

    pub fn set_roots(&self, roots: Vec<PathBuf>, workspace_dir: Option<PathBuf>) -> bool {
        self.shared.c_set_roots.fetch_add(1, Ordering::Relaxed);
        self.send(VmSetRoots(roots, workspace_dir))
    }

    pub fn search(&self, query: String) -> bool {
        self.shared.c_search.fetch_add(1, Ordering::Relaxed);
        self.send(VmSearch(query))
    }

    pub fn set_clangd_path(&self, workspace_dir: PathBuf, clangd_dir: PathBuf) -> bool {
        self.shared.c_config.fetch_add(1, Ordering::Relaxed);
        self.send(VmSetClangdPath(workspace_dir, clangd_dir))
    }

    /// watch 绑定（配置面板开面板时带 ws 补发；预填源）。
    pub fn watch(&self, workspace_dir: Option<PathBuf>) -> bool {
        self.send(VmWatch(workspace_dir))
    }

    fn send<M>(&self, msg: M) -> bool
    where
        CppVM: Message<M, Reply = ()>,
        M: Send + Clone + 'static,
    {
        match self.vm.tell(msg).try_send() {
            Ok(()) => true,
            Err(_) => {
                self.shared.c_failed.fetch_add(1, Ordering::Relaxed);
                app_core::log::warn!("cpp vm mailbox full/stopped; command dropped");
                false
            }
        }
    }
}

#[cfg(test)]
mod tests;

impl app_core::contract::cpp::CppVm for CppDomain {
    fn version(&self) -> u64 {
        CppDomain::version(self)
    }
    fn view(&self) -> Option<IndexSnapshot> {
        CppDomain::view(self)
    }
    fn hits(&self) -> Option<(String, Vec<SymbolHit>)> {
        CppDomain::hits(self)
    }
    fn take_effects(&self) -> Vec<app_core::contract::cpp::Effect> {
        CppDomain::take_effects(self)
    }
    fn set_roots(&self, roots: Vec<PathBuf>, workspace_dir: Option<PathBuf>) -> bool {
        CppDomain::set_roots(self, roots, workspace_dir)
    }
    fn search(&self, query: String) -> bool {
        CppDomain::search(self, query)
    }
    fn set_clangd_path(&self, workspace_dir: PathBuf, clangd_dir: PathBuf) -> bool {
        CppDomain::set_clangd_path(self, workspace_dir, clangd_dir)
    }
    fn watch(&self, workspace_dir: Option<PathBuf>) -> bool {
        CppDomain::watch(self, workspace_dir)
    }
}
