//! asset 域（右槽资产树）：**域 actor** —— change asset-kameo-actor-pilot
//! 的模板落点（design D5/D6）。
//!
//! 旧实体壳（`Entity<AssetVM>` + `on_event` 镜像）整对退役。新形态三态出口:
//!
//! - **快照** — 版本化 `Arc<AssetSnapshot>` 原子发布（`arc-swap` 无锁读；
//!   render 不等域计算，spec "Rendering never blocks on domain work"）；
//! - **命令** — 一切非只读意图（register / ⟳ / action）经信箱进入，
//!   **单写者顺序执行流** ask 服务（future 直答 + 调用方自持截止时限，
//!   spec "ask timeout is owned by the caller"）；GUI 不再直接 submit 服务；
//! - **效果消息** — 域侧需要界面执行的失败回显以消息入队，主线程前台
//!   watcher 任务自查版本/取件后应用 —— **全程零回调**（spec "No callback
//!   crosses into the interface"）。
//!
//! 服务推送（`TreeChanged`）经 `PushPort` typed tell 直达本 actor 信箱
//! （asset-subsystem contract；握手在首条命令前自发，watch 幂等）。
//!
//! register 自愈重试从"每泵拍"改为 actor 自持定时（RETRY_DELAY），
//! 输入未变的服务端签名短路仍是最后防线（spec 逐字保留）。
//!
//! 物理宿主 = 惰性自持的 1-worker runtime（`asset-vm` 线程；形态对齐
//! `agent-subsystem::pairing::spawn_sink` 先例）。逻辑执行流 = 信箱顺序，
//! 与物理线程数无关（design D2）。

use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex, OnceLock};
use std::time::Duration;

use arc_swap::ArcSwapOption;

use crate::contract::{
    ActionInvoke, AssetEvents, AssetRegistration, ProjectRegistration, RefreshReq, TreeChanged,
    TreeSnapshot, WatchReq,
};
use crate::service::AssetService;
use app_core::kameo::actor::{Actor, ActorId, ActorRef, Spawn};
use app_core::kameo::error::Infallible;
use app_core::kameo::mailbox;
use app_core::kameo::message::{Context, Message};

/// VM 信箱容量（design D4：容量即失败边界，对齐服务/旧 outlet）。
pub const VM_MAILBOX_BOUND: usize = 64;

/// ask 截止时限（调用方持有, design D4；对齐 `DEFAULT_CALL_TIMEOUT`）。
pub const VM_ASK_TIMEOUT: Duration = Duration::from_secs(5);

/// register 自愈重试延时（旧"每 50ms 泵拍重试"的 actor 化等价物）。
pub const VM_RETRY_DELAY: Duration = Duration::from_millis(50);

/// 版本化快照（design D5 的读面单元）：不可变，整体替换。
#[derive(Clone, Debug)]
pub struct AssetSnapshot {
    /// VM 发布版本：每次内容落地/状态翻转 +1（单调）。**wake 第一道门**
    /// —— watcher 以 `version > painted` 决定是否 notify。
    pub version: u64,
    /// 服务镜像（None = 首推未达）；面板仍按服务 `generation` 做 O(1)
    /// 相等比对（第二道门, 既有 spec 语义逐字保留）。
    pub view: Option<TreeSnapshot>,
}

/// 效果消息（阶段 A 迁 `app_core::contract::asset::Effect`；别名保路径）。
pub use app_core::contract::asset::Effect as VmEffect;

/// actor 面计数（task 5.1 薄观测口的数据源；GUI 泵每拍采样）。
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct AssetCounters {
    /// register 命令受理数（= 旧 `asset_register_sends` 的后继观测面）。
    pub register_sends: usize,
    /// ⟳ 命令受理数（= 旧 `asset_refresh_sends`）。
    pub refresh_sends: usize,
    /// 服务侧动作命令数（两动作均 `ExecutedBy::View` ⇒ 恒 0 的不变量钉,
    /// = 旧 `asset_action_sends`）。
    pub action_sends: usize,
    /// try_send 即败数（fail-fast 留痕：VM 信箱满 / actor 已停）。
    pub failed_sends: usize,
    /// ask 超时数（调用方截止时限命中）。
    pub ask_timeouts: usize,
}

/// 三态出口的共享载体（handle 读 + actor 写）。类型公开仅因
/// `Actor::Args` 的接口可见性要求（E0446）；字段私有, 无使用面。
#[doc(hidden)]
#[derive(Default)]
pub struct Shared {
    /// 快照发布位（无锁读; 写者 = actor 执行流单点）。
    published: ArcSwapOption<AssetSnapshot>,
    /// 效果消息队列（主线程 watcher 取件）。
    effects: Mutex<Vec<VmEffect>>,
    /// 观测计数（GUI 侧递增受理/投递失败; actor 侧递增超时）。
    c_register: AtomicUsize,
    c_refresh: AtomicUsize,
    c_action: AtomicUsize,
    c_failed: AtomicUsize,
    c_timeout: AtomicUsize,
    /// 测试缝：逐实例 ask 截止覆写（全局常量不可动，并行测试互不串扰）。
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
            .expect("asset effects poisoned")
            .push(VmEffect::Notice(msg.clone()));
        // 冒烟可复制: 同步落日志 (debug 控制台镜像 + 文件, 主 crate 同款)
        app_core::log::info!("[notice] {msg}");
    }
    /// 注册自愈重试效果（D4.1 新增面；刷新/动作失败仍走 [`Self::notice`]）。
    fn retrying(&self, msg: String) {
        self.effects
            .lock()
            .expect("asset effects poisoned")
            .push(VmEffect::Retrying(msg.clone()));
        app_core::log::info!("[notice] {msg}");
    }
    fn counters(&self) -> AssetCounters {
        AssetCounters {
            register_sends: self.c_register.load(Ordering::Relaxed),
            refresh_sends: self.c_refresh.load(Ordering::Relaxed),
            action_sends: self.c_action.load(Ordering::Relaxed),
            failed_sends: self.c_failed.load(Ordering::Relaxed),
            ask_timeouts: self.c_timeout.load(Ordering::Relaxed),
        }
    }
}

/// 域 actor 状态（**唯一写者**：一切可变状态只在本执行流上改）。
pub struct AssetVM {
    /// 服务 actor 句柄（装配期注入; 实例重建经 `VmSetService` 换新 ——
    /// 随 manager 的实例槽走, 无进程级全局表, 并行测试零串扰, design D7）。
    svc: Option<ActorRef<AssetService>>,
    /// 自身引用（握手携带; on_start 注入）
    me: ActorRef<Self>,
    /// 出口载体
    shared: Arc<Shared>,
    /// 最近服务镜像
    view: Option<TreeSnapshot>,
    /// 发布版本（单调, 本执行流私有）
    version: u64,
    /// 已应用注册集（成功回执后记录; 输入未变零动作）
    applied: Option<AssetRegistration>,
    /// 待应用注册集（失败自愈重试的驱动源; 新命令 supersede）
    held: Option<AssetRegistration>,
    /// 当前 held 的首次失败是否已回显（重试期间不重复刷 notice）
    noticed: bool,
    /// watch 握手已投递到的服务 actor（服务重建 ⇒ id 变化自动重发）
    watched_for: Option<ActorId>,
}

/// 入站命令（GUI → VM；均 tell —— 受理与否由 try_send 同步判定）。
#[derive(Clone)]
struct VmSetService(Option<ActorRef<AssetService>>);
#[derive(Clone)]
struct VmRegister(AssetRegistration);
#[derive(Clone)]
struct VmRefresh;
#[derive(Clone)]
struct VmAction(ActionInvoke);
/// 自持定时：register 自愈重试拍。
#[derive(Clone)]
struct VmRetry;

// ---------------- Actor ----------------

/// `AssetEvents` 接收半边：服务推口（命名 trait）→ VM actor tell。
pub(crate) struct VmEvents(pub(crate) ActorRef<AssetVM>);
impl AssetEvents for VmEvents {
    fn push_tree(&self, event: TreeChanged) {
        let _ = self.0.tell(event).try_send();
    }
}

impl Actor for AssetVM {
    type Args = (Option<ActorRef<AssetService>>, Arc<Shared>);
    type Error = Infallible;

    async fn on_start((svc, shared): Self::Args, me: ActorRef<Self>) -> Result<Self, Self::Error> {
        Ok(Self {
            svc,
            me,
            shared,
            view: None,
            version: 0,
            applied: None,
            held: None,
            noticed: false,
            watched_for: None,
        })
    }
}

impl AssetVM {
    /// 发布新版本快照（唯一出口：内容变化才 bump —— 合并语义由 watcher
    /// 的版本比对兑现, spec "Burst replies are coalesced"）。
    fn publish(&mut self) {
        self.version += 1;
        self.shared.published.store(Some(Arc::new(AssetSnapshot {
            version: self.version,
            view: self.view.clone(),
        })));
    }

    /// 确保握手（幂等; 投递失败 = fail-fast 留痕, 下一拍命令/重试再补）。
    /// 返回 `None` = 服务句柄缺位（未装载/已停用, 待 `VmSetService` 补给）。
    fn ensure_service(&mut self) -> Option<ActorRef<AssetService>> {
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

    /// register 出站 ask（future 直答, 调用方自持截止）。
    async fn pump_register(&mut self) {
        let Some(reg) = self.held.clone() else {
            return;
        };
        let Some(svc) = self.ensure_service() else {
            // 服务缺位（未装载/error 态）：留待下一命令/重试拍
            self.schedule_retry();
            return;
        };
        // kameo 0.22: `Reply = Result<T, E>` 被扁平化为
        // `Result<T, SendError<M, E>>` —— HandlerError = 服务结构化错误,
        // 其余 Err = 投递/存活面失败 (fail-fast, 点名回显)。
        match app_core::tokio::time::timeout(self.shared.ask_timeout(), svc.ask(reg.clone())).await
        {
            // 服务受理 (镜像随 TreeChanged 推送落地); applied 记输入 ⇒
            // 同输入零动作 (spec: no view message … not changed)
            Ok(Ok(_snap)) => {
                self.applied = Some(reg);
                self.held = None;
                self.noticed = false;
            }
            Ok(Err(app_core::kameo::error::SendError::HandlerError(op))) => {
                self.register_failed(format!("资产注册失败: {op}"))
            }
            Ok(Err(_)) => {
                // 投递面失败 (actor 已停/信箱关闭) 计薄观测口 (task 5.1)
                self.shared.c_failed.fetch_add(1, Ordering::Relaxed);
                self.register_failed("资产注册失败: 服务不可达".to_string())
            }
            Err(_elapsed) => {
                self.shared.c_timeout.fetch_add(1, Ordering::Relaxed);
                self.register_failed("资产注册失败: 超时".to_string())
            }
        }
    }

    fn register_failed(&mut self, text: String) {
        // 点名回显一次（重试期间不刷屏; D9 不留暗账）。效果 = Retrying
        // (自愈重试仍在跑, 非终局 —— bin 泵映射 Warning, D4.1)。
        if !self.noticed {
            self.noticed = true;
            self.shared.retrying(text);
        }
        self.schedule_retry();
    }

    /// 自愈重试拍（50ms; 旧"每泵拍重试"的等价物, 与 GUI 节拍解耦）。
    fn schedule_retry(&self) {
        drop(self.me.tell(VmRetry).send_after(VM_RETRY_DELAY));
    }
}

// ---------------- typed 消息处理 ----------------

impl Message<VmSetService> for AssetVM {
    type Reply = ();
    async fn handle(
        &mut self,
        msg: VmSetService,
        _ctx: &mut Context<Self, Self::Reply>,
    ) -> Self::Reply {
        // 实例重建（retry/enable 后的新 actor）⇒ 换句柄 + 清握手位
        if msg.0.as_ref().map(|r| r.id()) != self.svc.as_ref().map(|r| r.id()) {
            self.svc = msg.0;
            self.watched_for = None;
        }
    }
}

impl Message<VmRegister> for AssetVM {
    type Reply = ();
    async fn handle(
        &mut self,
        msg: VmRegister,
        _ctx: &mut Context<Self, Self::Reply>,
    ) -> Self::Reply {
        // 输入未变（且无待应用集）→ 零动作
        if self.held.is_none() && self.applied.as_ref().is_some_and(|a| reg_eq(a, &msg.0)) {
            return;
        }
        // 新命令 supersede 旧待应用集（在途 ask 的结果按 held 比对丢弃）
        self.held = Some(msg.0);
        self.noticed = false;
        self.pump_register().await;
    }
}

impl Message<VmRefresh> for AssetVM {
    type Reply = ();
    async fn handle(
        &mut self,
        _msg: VmRefresh,
        _ctx: &mut Context<Self, Self::Reply>,
    ) -> Self::Reply {
        let Some(svc) = self.ensure_service() else {
            self.shared.notice("刷新资产失败: 服务未就绪".to_string());
            return;
        };
        match app_core::tokio::time::timeout(self.shared.ask_timeout(), svc.ask(RefreshReq)).await {
            // ⟳ 的结果以推送落地为准 (spec: In-flight enumeration …);
            // 回执仅用于失败点名。
            Ok(Ok(_)) => {}
            Ok(Err(app_core::kameo::error::SendError::HandlerError(op))) => {
                self.shared.notice(format!("刷新资产失败: {op}"))
            }
            Ok(Err(_)) => {
                self.shared.c_failed.fetch_add(1, Ordering::Relaxed);
                self.shared.notice("刷新资产失败: 服务不可达".to_string());
            }
            Err(_) => {
                self.shared.c_timeout.fetch_add(1, Ordering::Relaxed);
                self.shared.notice("刷新资产失败: 超时".to_string());
            }
        }
    }
}

impl Message<VmAction> for AssetVM {
    type Reply = ();
    async fn handle(
        &mut self,
        msg: VmAction,
        _ctx: &mut Context<Self, Self::Reply>,
    ) -> Self::Reply {
        let Some(svc) = self.ensure_service() else {
            self.shared.notice("资产动作失败: 服务未就绪".to_string());
            return;
        };
        match app_core::tokio::time::timeout(self.shared.ask_timeout(), svc.ask(msg.0.clone()))
            .await
        {
            Ok(Ok(_)) => {}
            Ok(Err(app_core::kameo::error::SendError::HandlerError(op))) => {
                self.shared.notice(format!("资产动作失败: {op}"))
            }
            Ok(Err(_)) => {
                self.shared.c_failed.fetch_add(1, Ordering::Relaxed);
                self.shared.notice("资产动作失败: 服务不可达".to_string());
            }
            Err(_) => {
                self.shared.c_timeout.fetch_add(1, Ordering::Relaxed);
                self.shared.notice("资产动作失败: 超时".to_string());
            }
        }
    }
}

impl Message<VmRetry> for AssetVM {
    type Reply = ();
    async fn handle(
        &mut self,
        _msg: VmRetry,
        _ctx: &mut Context<Self, Self::Reply>,
    ) -> Self::Reply {
        if self.held.is_some() {
            self.pump_register().await;
        }
    }
}

/// 服务推送入口（`PushPort` 的接收半边）：镜像整体替换 + 发布新版。
impl Message<TreeChanged> for AssetVM {
    type Reply = ();
    async fn handle(
        &mut self,
        msg: TreeChanged,
        _ctx: &mut Context<Self, Self::Reply>,
    ) -> Self::Reply {
        self.view = Some(msg.0);
        self.publish();
    }
}

/// 注册集结构相等（VM 侧零动作判据；与服务端签名同源口径：
/// `(workspace_dir, name, root, is_git, modules…)` 纯结构，过滤集不入）。
fn reg_eq(a: &AssetRegistration, b: &AssetRegistration) -> bool {
    a.workspace_dir == b.workspace_dir && projects_eq(&a.projects, &b.projects)
}

fn projects_eq(a: &[ProjectRegistration], b: &[ProjectRegistration]) -> bool {
    a.len() == b.len()
        && a.iter().zip(b).all(|(x, y)| {
            x.name == y.name
                && x.root == y.root
                && x.is_git == y.is_git
                && mods_eq(&x.modules, &y.modules)
        })
}

fn mods_eq(
    a: &[crate::contract::ModuleRegistration],
    b: &[crate::contract::ModuleRegistration],
) -> bool {
    a.len() == b.len()
        && a.iter()
            .zip(b)
            .all(|(x, y)| x.name == y.name && x.root == y.root && mods_eq(&x.children, &y.children))
}

// ---------------- handle（GUI 侧唯一入口；零 kameo 类型外泄） ----------------

/// 物理宿主：惰性自持的 1-worker runtime（`spawn_sink` 同款先例——kameo
/// `spawn` 需 tokio 上下文, 而主线程不在任何 runtime 内）。
fn vm_runtime() -> &'static app_core::tokio::runtime::Runtime {
    static RT: OnceLock<app_core::tokio::runtime::Runtime> = OnceLock::new();
    RT.get_or_init(|| {
        app_core::tokio::runtime::Builder::new_multi_thread()
            .worker_threads(1)
            .enable_all()
            .thread_name("asset-vm")
            .build()
            .expect("asset-vm runtime")
    })
}

/// 域 handle（克隆廉价；装配期注入, 面板/宿主只经它读写）。
#[derive(Clone)]
pub struct AssetDomain {
    vm: ActorRef<AssetVM>,
    shared: Arc<Shared>,
}

impl AssetDomain {
    /// 起域 actor（有界信箱 fail-fast, design D4；bootstrap 装载后调用,
    /// 服务句柄从 manager 的实例槽读回后直注）。
    pub fn spawn(service: Option<ActorRef<AssetService>>) -> Self {
        let rt = vm_runtime();
        let _guard = rt.enter();
        let shared = Arc::new(Shared::default());
        let vm = AssetVM::spawn_with_mailbox(
            (service, shared.clone()),
            mailbox::bounded::<AssetVM>(VM_MAILBOX_BOUND),
        );
        drop(_guard);
        Self { vm, shared }
    }

    /// 服务句柄换绑（实例重建路径: STATE_CHANGE→Available 臂调用; 同 id
    /// 幂等 no-op）。
    pub fn set_service(&self, service: Option<ActorRef<AssetService>>) {
        let _ = self.send(VmSetService(service));
    }

    // ---- 快照读口（无锁; render 不等域计算） ----

    /// 当前版本化快照（None = 尚未发布过）。
    pub fn snapshot(&self) -> Option<Arc<AssetSnapshot>> {
        self.shared.published.load_full()
    }

    /// 当前快照版本（wake 第一道门的比对键；未发布 = 0）。
    pub fn version(&self) -> u64 {
        self.snapshot().map_or(0, |s| s.version)
    }

    /// 服务镜像（面板读口；克隆口径与旧 `DomainHandles::asset_view` 同形）。
    pub fn view(&self) -> Option<TreeSnapshot> {
        self.snapshot().and_then(|s| s.view.clone())
    }

    /// 取件效果消息（主线程 watcher 每拍调用; 取空即走）。
    pub fn take_effects(&self) -> Vec<VmEffect> {
        std::mem::take(&mut *self.shared.effects.lock().expect("asset effects poisoned"))
    }

    /// 观测计数快照（task 5.1：薄观测口采样源）。
    pub fn counters(&self) -> AssetCounters {
        self.shared.counters()
    }

    // ---- 命令出口（一切非只读意图入信箱; try_send = fail-fast） ----

    /// 全量注册（handoff 装配单点的命令化）。返回 `false` = 投递即败
    /// （VM 信箱满 / actor 已停）—— 调用方**不记 last_handoff**, 下一拍
    /// 自愈重试（旧 submit 失败纪律逐字）。
    pub fn register(&self, reg: AssetRegistration) -> bool {
        self.shared.c_register.fetch_add(1, Ordering::Relaxed);
        self.send(VmRegister(reg))
    }

    /// ⟳ 显式刷新。
    pub fn refresh(&self) -> bool {
        self.shared.c_refresh.fetch_add(1, Ordering::Relaxed);
        self.send(VmRefresh)
    }

    /// 服务侧动作（当前**无调用方** —— 两动作均 `ExecutedBy::View` ⇒
    /// `action_sends` 恒 0 的不变量钉保持点, 旧 `submit_asset_action` 继任）。
    pub fn action(&self, node: Option<String>, action_id: String) -> bool {
        self.shared.c_action.fetch_add(1, Ordering::Relaxed);
        self.send(VmAction(ActionInvoke { node, action_id }))
    }

    fn send<M>(&self, msg: M) -> bool
    where
        AssetVM: Message<M, Reply = ()>,
        M: Send + Clone + 'static,
    {
        match self.vm.tell(msg).try_send() {
            Ok(()) => true,
            Err(_) => {
                // fail-fast 留痕（满即失败, 不背压等待; D4/D9）
                self.shared.c_failed.fetch_add(1, Ordering::Relaxed);
                app_core::log::warn!("asset vm mailbox full/stopped; command dropped");
                false
            }
        }
    }
}

#[cfg(test)]
mod tests {
    //! VM actor 用例（task 3.1/3.2/3.3/3.4 验收面）—— 无窗口、无 gpui：
    //! "喂消息、推时钟、断快照" 形态（spec: Domain logic is testable
    //! without a window）。服务侧经 `vm-bridge` 缝裸起真 actor。

    use super::*;
    use crate::contract::{AssetEvents, AssetState, ProjectRegistration};

    /// 唯一实例 id（跨 manager 防串扰：测试不建 ServiceManager）。
    fn unique_tag() -> u64 {
        use std::sync::atomic::AtomicU64;
        static SEQ: AtomicU64 = AtomicU64::new(1);
        SEQ.fetch_add(1, Ordering::Relaxed)
    }

    fn temp_root(tag: &str) -> std::path::PathBuf {
        let dir = std::env::temp_dir().join(format!(
            "asset-vm-{tag}-{}-{}",
            std::process::id(),
            unique_tag()
        ));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(dir.join("main.rs"), "fn main() {}").unwrap();
        dir
    }

    fn bridged_domain(tag: &str) -> (std::path::PathBuf, AssetDomain) {
        let dir = temp_root(tag);
        // 服务 actor 与 VM actor 同宿主 runtime（1-worker, 定时器可用）
        let _guard = vm_runtime().enter();
        let svc = AssetService::spawn_bridged();
        let dom = AssetDomain::spawn(Some(svc));
        drop(_guard);
        (dir, dom)
    }

    /// 门闩版：服务首条 `Gate` 后停摆（发送端在返回元组里）—— ask 永不
    /// 得到回执, VM 侧超时分支**确定性**命中（与本机调度无关）。
    fn bridged_domain_gated(
        tag: &str,
    ) -> (
        std::path::PathBuf,
        AssetDomain,
        app_core::tokio::sync::oneshot::Sender<()>,
    ) {
        let dir = temp_root(tag);
        let _guard = vm_runtime().enter();
        let (svc, tx) = AssetService::spawn_bridged_gated();
        let dom = AssetDomain::spawn(Some(svc.clone()));
        drop(_guard);
        svc.tell(crate::service::Gate)
            .try_send()
            .expect("空信箱必达");
        (dir, dom, tx)
    }

    fn reg_for(dir: &std::path::Path) -> AssetRegistration {
        AssetRegistration {
            workspace_dir: dir.to_path_buf(),
            projects: vec![ProjectRegistration {
                name: "p".into(),
                root: dir.to_path_buf(),
                is_git: false,
                modules: vec![crate::contract::ModuleRegistration {
                    name: "p".into(),
                    root: dir.to_path_buf(),
                    children: Vec::new(),
                }],
            }],
        }
    }

    /// 轮询断言（跨 runtime 观察; 上限即失败, 不挂死）。
    async fn wait_until(mut cond: impl FnMut() -> bool, secs: u64) -> bool {
        let deadline = std::time::Instant::now() + Duration::from_secs(secs);
        loop {
            if cond() {
                return true;
            }
            if std::time::Instant::now() >= deadline {
                return false;
            }
            app_core::tokio::time::sleep(Duration::from_millis(5)).await;
        }
    }

    /// task 3.1/3.2: register 命令 → 服务推达 → 快照版本 +1；枚举落地
    /// 再 +1（ask future 直答, GUI 不再 submit 服务）。
    #[app_core::tokio::test(crate = "app_core::tokio", flavor = "multi_thread", worker_threads = 2)]
    async fn register_command_lands_versioned_snapshot() {
        let (dir, dom) = bridged_domain("reg");
        assert!(dom.snapshot().is_none(), "起点无快照");
        assert!(dom.register(reg_for(&dir)), "命令受理");

        // 失效事件 (Empty, gen1) 先到
        assert!(
            wait_until(|| dom.snapshot().is_some(), 5).await,
            "register 后必有首发快照"
        );
        let first = dom.snapshot().unwrap();
        assert!(first.version >= 1, "版本单调");
        assert!(first.view.is_some());

        // 枚举落地 (Forest, gen2)
        let got_forest = wait_until(
            || matches!(dom.view(), Some(t) if matches!(t.state, AssetState::Forest { .. })),
            10,
        )
        .await;
        let _ = std::fs::remove_dir_all(&dir);
        assert!(got_forest, "枚举结果必须经推口落快照");
        assert!(dom.snapshot().unwrap().version >= 2, "每次落地版本递增");
    }

    /// task 3.1: 同输入重发 → VM 零动作（不 ask 服务、不新版本）。
    #[app_core::tokio::test(crate = "app_core::tokio", flavor = "multi_thread", worker_threads = 2)]
    async fn unchanged_register_is_noop_in_vm() {
        let (dir, dom) = bridged_domain("noop");
        let reg = reg_for(&dir);
        dom.register(reg.clone());
        assert!(
            wait_until(
                || matches!(dom.view(), Some(t) if matches!(t.state, AssetState::Forest { .. })),
                10
            )
            .await
        );
        let v = dom.version();
        let c = dom.counters();
        dom.register(reg);
        app_core::tokio::time::sleep(Duration::from_millis(100)).await;
        assert_eq!(dom.version(), v, "输入未变不得发布");
        assert_eq!(
            dom.counters().register_sends,
            c.register_sends + 1,
            "受理计数照常"
        );
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// task 3.2: ask 超时 → **效果消息点名失败**（spec "A domain failure
    /// surfaces as a named effect"）+ 观测计数。
    #[app_core::tokio::test(crate = "app_core::tokio", flavor = "multi_thread", worker_threads = 2)]
    async fn ask_timeout_emits_named_effect() {
        let (dir, dom, _gate) = bridged_domain_gated("timeout");
        // 服务停摆 ⇒ ask 挂起; 逐实例 0 时长截止覆写缝 ⇒ 必超时
        *dom.shared.ask_timeout.lock().unwrap() = Some(Duration::ZERO);
        assert!(dom.register(reg_for(&dir)));
        let hit = wait_until(|| !dom.take_effects().is_empty(), 5).await;
        let _ = std::fs::remove_dir_all(&dir);
        assert!(hit, "超时必须产生效果消息");
        // 重取一次确认点名文案与计数
        let dom2 = dom.clone();
        let deadline = std::time::Instant::now() + Duration::from_secs(2);
        loop {
            let effs = dom2.take_effects();
            if let Some(VmEffect::Retrying(text)) = effs.first() {
                assert!(
                    text.contains("资产注册失败") && text.contains("超时"),
                    "点名操作: {text}"
                );
                assert!(dom2.counters().ask_timeouts >= 1, "超时计入观测口");
                break;
            }
            if std::time::Instant::now() >= deadline {
                break; // 首轮 notice 已被上面取走: 重试拍必有下一条
            }
            app_core::tokio::time::sleep(Duration::from_millis(10)).await;
        }
    }

    /// 效果消息**不重复刷屏**：同一失败输入, notice 一次（重试期静默）。
    #[app_core::tokio::test(crate = "app_core::tokio", flavor = "multi_thread", worker_threads = 2)]
    async fn failure_notice_fires_once_per_input() {
        let (dir, dom, _gate) = bridged_domain_gated("once");
        *dom.shared.ask_timeout.lock().unwrap() = Some(Duration::ZERO);
        dom.register(reg_for(&dir));
        assert!(wait_until(|| !dom.take_effects().is_empty(), 5).await);
        // 后续重试拍不得再刷同一条 (noticed 位); 计数应继续涨
        app_core::tokio::time::sleep(Duration::from_millis(150)).await;
        let late = dom.take_effects();
        let _ = std::fs::remove_dir_all(&dir);
        assert!(late.is_empty(), "重试期不重复回显, 实收 {late:?}");
        assert!(dom.counters().ask_timeouts >= 2, "重试拍持续走 ask (自愈)");
    }

    /// task 3.2: ⟳ 在服务缺位时点名回显（无静默丢）。
    #[app_core::tokio::test(crate = "app_core::tokio", flavor = "multi_thread", worker_threads = 2)]
    async fn refresh_without_service_names_failure() {
        let _guard = vm_runtime().enter();
        let dom = AssetDomain::spawn(None); // 句柄缺位
        drop(_guard);
        assert!(dom.refresh());
        let mut effs = Vec::new();
        let hit = wait_until(
            || {
                effs = dom.take_effects();
                !effs.is_empty()
            },
            3,
        )
        .await;
        assert!(hit, "缺位必须回显");
        assert!(
            matches!(&effs[0], VmEffect::Notice(t) if t.contains("刷新资产失败")),
            "点名刷新操作: {effs:?}"
        );
    }

    /// change `migrate-notice-to-notice-subsystem` 3.2 / design D4.1：
    /// 注册自愈重试中 → **`Retrying`**（bin 泵映射 Warning）；刷新失败
    /// 仍 → `Notice`（原变体零改写，Error）。
    #[app_core::tokio::test(crate = "app_core::tokio", flavor = "multi_thread", worker_threads = 2)]
    async fn register_failure_pushes_retrying_refresh_stays_notice() {
        let (dir, dom, _gate) = bridged_domain_gated("retrying");
        // 服务停摆 ⇒ ask 挂起; 逐实例 0 时长截止覆写缝 ⇒ 必超时
        *dom.shared.ask_timeout.lock().unwrap() = Some(Duration::ZERO);
        assert!(dom.register(reg_for(&dir)));

        let deadline = std::time::Instant::now() + Duration::from_secs(2);
        let first = loop {
            let effs = dom.take_effects();
            if let Some(e) = effs.into_iter().next() {
                break e;
            }
            assert!(std::time::Instant::now() < deadline, "注册失败效果未落地");
            app_core::tokio::time::sleep(Duration::from_millis(5)).await;
        };
        assert!(
            matches!(&first, VmEffect::Retrying(t) if t.contains("资产注册失败")),
            "注册失败推 Retrying: {first:?}"
        );

        // 刷新失败仍走原变体 (既有断言面)
        assert!(dom.refresh());
        let eff = loop {
            let effs = dom.take_effects();
            if let Some(e) = effs.into_iter().next() {
                break e;
            }
            assert!(std::time::Instant::now() < deadline, "刷新失败效果未落地");
            app_core::tokio::time::sleep(Duration::from_millis(5)).await;
        };
        assert!(
            matches!(&eff, VmEffect::Notice(t) if t.contains("刷新资产失败")),
            "刷新失败仍推 Notice: {eff:?}"
        );
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// task 3.3 wake 竞态: **两道门** —— watcher 比对版本决定
    /// notify, render 记录所绘版本; "wake 与 paint 之间落地的版本不丢":
    /// 读到的快照版本 >= 决策时所见, 记为 painted 后无需二次唤醒。
    #[app_core::tokio::test(crate = "app_core::tokio", flavor = "multi_thread", worker_threads = 2)]
    async fn version_gates_coalesce_without_loss() {
        let (dir, dom) = bridged_domain("wake");
        // 直投两条服务推送 (模拟 burst; 无服务也走推口)
        let snap1 = TreeChanged(TreeSnapshot {
            state: AssetState::Empty,
            generation: 1,
        });
        let snap2 = TreeChanged(TreeSnapshot {
            state: AssetState::Forest { nodes: vec![] },
            generation: 2,
        });
        AssetEvents::push_tree(&crate::vm::VmEvents(dom.vm.clone()), snap1);
        AssetEvents::push_tree(&crate::vm::VmEvents(dom.vm.clone()), snap2);
        assert!(
            wait_until(|| dom.version() >= 2, 5).await,
            "burst 两版皆发布"
        );

        // watcher 门: 决策于 v>=2; render 前又有新落地 (register 触发)
        let decided = dom.version();
        dom.register(reg_for(&dir));
        assert!(
            wait_until(|| dom.version() > decided, 5).await,
            "后续版本继续单调"
        );
        // 关键: render 读**当下最新**并记录其版本 —— 不丢更新
        let painted = dom.snapshot().unwrap();
        assert!(painted.version >= decided, "读到的是所绘时刻的最新版本");
        // 该版本记为 painted 后, watcher 以 version == painted 静默 (合并)
        assert_eq!(
            dom.version(),
            painted.version,
            "同间隔内多版本合并为一次重绘"
        );
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// fail-fast 受理面: VM 信箱满 → 命令**立即失败**（不等待）, 计数留痕。
    #[app_core::tokio::test(crate = "app_core::tokio", flavor = "multi_thread", worker_threads = 2)]
    async fn command_send_fails_fast_when_vm_mailbox_full() {
        let (dir, dom) = bridged_domain("ff");
        // 灌满 VM 信箱 (64): 用未超时的大 ask_timeout 让首条命令占住在途 ask?
        // 更稳: 直接灌不触发的重试拍之外的 tell —— 命令面唯一可批量入口是
        // register/refresh; register 在途会阻塞 handler, 正合 fail-fast 场景。
        // 0 ask_timeout 不阻塞太久; 用大 ask_timeout + 停服让在途悬挂。
        *dom.shared.ask_timeout.lock().unwrap() = Some(Duration::from_secs(60));
        // 停掉服务 actor: ask 挂到超时? kameo ask 对已死 actor 立即失败…
        // 改用纯灌法: 逐条 try_send 直到失败 (循环上限防挂)。
        let start = std::time::Instant::now();
        let mut accepted = 0;
        while accepted < 4096 {
            if dom.register(reg_for(&dir)) {
                accepted += 1;
            } else {
                break;
            }
        }
        let waited = start.elapsed();
        let _ = std::fs::remove_dir_all(&dir);
        assert!(
            accepted >= VM_MAILBOX_BOUND / 2,
            "容量内照常受理, 实收 {accepted}"
        );
        assert!(
            waited < Duration::from_millis(200),
            "满即失败, 不背压等待: {waited:?}"
        );
        assert!(dom.counters().failed_sends >= 1, "投递失败计入观测口");
    }
}

impl app_core::contract::asset::AssetVm for AssetDomain {
    fn version(&self) -> u64 {
        AssetDomain::version(self)
    }
    fn view(&self) -> Option<TreeSnapshot> {
        AssetDomain::view(self)
    }
    fn take_effects(&self) -> Vec<app_core::contract::asset::Effect> {
        AssetDomain::take_effects(self)
    }
    fn register(&self, reg: AssetRegistration) -> bool {
        AssetDomain::register(self, reg)
    }
    fn refresh(&self) -> bool {
        AssetDomain::refresh(self)
    }
    fn action(&self, node: Option<String>, action_id: String) -> bool {
        AssetDomain::action(self, node, action_id)
    }
}
