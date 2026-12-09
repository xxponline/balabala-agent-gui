//! `DetailContentVM`：文件详情内容域的 **kameo actor**（change
//! detail-content-file-service task 2.x，asset-kameo 模板落点）。
//!
//! 三态出口（asset vm 同构）：
//!
//! - **快照** — 版本化 `Arc<DetailSnapshot>` 原子发布（arc-swap 无锁读，
//!   render 不等域计算）；
//! - **命令** — 一切非只读意图（open/reload/close）经信箱进入，单写者
//!   顺序执行流 ask `file-service`（future 直答 + 调用方自持截止时限）；
//! - **推送** — `FileService` 的进度/完成/变更经 `PushPort` typed tell
//!   直达本 actor 信箱（握手在 on_start 自发）。
//!
//! ## 决议落点（proposal 附录）
//!
//! - **#2 先开签**：`VmOpen` 受理即立 entry + 调开签口，不等内容
//!   （Loading → Ready/Failed）；
//! - **#4 认领门**：[`claim_file`] 一份知识一处收口 —— 未认领连开签口
//!   都不调（无任何可见变化）；registry 反向委托本函数；
//! - **#1 走线**：本 actor 只收轻量 `path`，不转手内容；开签经注入的
//!   [`TabOpener`] 接口（实现在 `src/shell`）；
//! - **#6/#7**：失败 = `Failed{reason}`；外部变更 = `Dirty`（chrome 由
//!   view 渲染，无忽略、不自动重载）。

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, OnceLock};
use std::time::Duration;

use arc_swap::ArcSwapOption;
use file_service::contract::{FileEvent, Open, OpenReply, ReadHandle, Unwatch, VmHandle, Watch};
use file_service::FileService;
use kameo::actor::{Actor, ActorRef, Spawn};
use kameo::error::Infallible;
use kameo::mailbox;
use kameo::message::{Context, Message};

/// VM 信箱容量（design D4：容量即失败边界，对齐 asset `VM_MAILBOX_BOUND`）。
pub const VM_MAILBOX_BOUND: usize = 64;

/// ask 截止时限（调用方持有；对齐 asset `VM_ASK_TIMEOUT`）。
pub const VM_ASK_TIMEOUT: Duration = Duration::from_secs(5);

// ---------- 认领门 + 分派（决议 #4：一份知识一处收口） ----------

/// 文件查看种类（认领分派结果；开签口与 registry 委托共用词汇）。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum FileViewKind {
    /// `.rs` / `.lua` → 只读文本 viewer（`PureTextView`）。
    Text,
    /// `.md` → markdown viewer（`MdView`）。
    Markdown,
}

/// 认领门 + 分派纯函数（spec: The domain claims open intents and
/// dispatches by file type）：`rs`/`lua` → Text、`md` → Markdown、
/// 其余（目录、无扩展、未知扩展）→ `None`（未认领 = 无任何可见变化）。
///
/// **center-tabs 注册表的 `claims_file`/`build_file` 反向委托本函数**
/// （决议 #4：知识不裂两半）。
pub fn claim_file(path: &Path) -> Option<FileViewKind> {
    match path.extension()?.to_str()? {
        "rs" | "lua" => Some(FileViewKind::Text),
        "md" => Some(FileViewKind::Markdown),
        _ => None,
    }
}

// ---------- Tabs 开签口（决议 #1：接口，壳实现） ----------

/// 「Tabs 开签口」—— detail-content 对 center-tabs 的**唯一依赖面**。
///
/// trait 定义在本 crate（域只表达语义），实现在 `src/shell`（组 TabKey →
/// `TabsVM::open_tab`）。同一路径重复调用 = 账本命中臂（select +
/// refocus），去重语义由账本兑现。
pub trait TabOpener: Send + Sync + 'static {
    fn open_detail_tab(&self, path: &Path, view: FileViewKind);
}

/// 排队开签口（决议 #1 的实现半边）：VM actor 线程**无 window** ——
/// 只入队；主线程排水泵（`TerminalApp` 的 detail_wake 拍）出队调
/// `open_tab`（开签唯一实现不旁路）。
///
/// 依赖方向：本 crate 不认识 TabsVM/TabKey；队列只是轻量传送带，
/// 「组键 → 账本」的翻译在壳侧泵里完成。
#[derive(Default)]
pub struct QueueOpener {
    pending: std::sync::Mutex<Vec<(PathBuf, FileViewKind)>>,
}

impl QueueOpener {
    pub fn new() -> Self {
        Self::default()
    }

    /// 排水（泵每拍调用；空队零成本）。
    pub fn take_pending(&self) -> Vec<(PathBuf, FileViewKind)> {
        std::mem::take(
            &mut *self
                .pending
                .lock()
                .expect("detail queue opener poisoned"),
        )
    }

    /// 队列在队数（测试等链用：VM 受理 → 入队 → 泵排水 → 归零即链走完）。
    pub fn pending_len(&self) -> usize {
        self.pending
            .lock()
            .expect("detail queue opener poisoned")
            .len()
    }
}

impl TabOpener for QueueOpener {
    fn open_detail_tab(&self, path: &Path, view: FileViewKind) {
        self.pending
            .lock()
            .expect("detail queue opener poisoned")
            .push((path.to_path_buf(), view));
    }
}

// ---------- entry 状态机（spec: state machine） ----------

/// entry 状态（spec 字面：Loading → Ready → Dirty / Failed）。
#[derive(Clone, Debug, PartialEq)]
pub enum EntryState {
    /// 读取中（`handle` = 服务侧句柄；`pct` 0-100，仅慢读有值）。
    Loading { handle: Option<ReadHandle>, pct: u8 },
    /// 内容就位（`content` 在 [`EntryView::content`]）。
    Ready,
    /// 磁盘上已变（chrome 常驻直到用户重载；无忽略、不自动重载）。
    Dirty,
    /// 读失败 / 校验拒绝 / 服务不可达（点名原因，绝不伪装空内容）。
    Failed { reason: String },
}

/// 快照中的 entry 视图（view 只读这个）。
#[derive(Clone, Debug, PartialEq)]
pub struct EntryView {
    pub state: EntryState,
    /// 域持有的内容（Loading/Failed 为 `None`；关签即丢）。
    pub content: Option<Arc<str>>,
    pub view: FileViewKind,
}

/// 版本化快照（读面单元；不可变，整体替换）。
#[derive(Clone, Debug, PartialEq)]
pub struct DetailSnapshot {
    /// 发布版本：每次落地 +1（单调）；watcher 以 `version > painted`
    /// 决定是否重绘（第一道门）。
    pub version: u64,
    /// path → entry 视图。
    pub entries: HashMap<PathBuf, EntryView>,
}

/// 域内 entry（actor 私有真值）。
struct Entry {
    state: EntryState,
    content: Option<Arc<str>>,
    view: FileViewKind,
}

// ---------- Shared（handle 读 + actor 写） ----------

/// 三态出口的共享载体。类型公开仅因 `Actor::Args` 接口可见性（E0446）；
/// 字段私有。
#[doc(hidden)]
#[derive(Default)]
pub struct Shared {
    published: ArcSwapOption<DetailSnapshot>,
    /// `VmOpen` 受理数（含重复 select）。
    c_opens: AtomicUsize,
    /// 发往服务的 Open ask 数（去重判据：Loading 期间重复 open 不 +1）。
    c_open_asks: AtomicUsize,
    /// reload 受理数。
    c_reloads: AtomicUsize,
    /// close（撤 entry + 停听）受理数。
    c_closes: AtomicUsize,
    /// try_send 即败数（fail-fast 留痕）。
    c_failed_sends: AtomicUsize,
}

/// 观测计数（测试与诊断读口）。
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct DetailCounters {
    pub opens: usize,
    pub open_asks: usize,
    pub reloads: usize,
    pub closes: usize,
    pub failed_sends: usize,
}

impl Shared {
    fn counters(&self) -> DetailCounters {
        DetailCounters {
            opens: self.c_opens.load(Ordering::Relaxed),
            open_asks: self.c_open_asks.load(Ordering::Relaxed),
            reloads: self.c_reloads.load(Ordering::Relaxed),
            closes: self.c_closes.load(Ordering::Relaxed),
            failed_sends: self.c_failed_sends.load(Ordering::Relaxed),
        }
    }
}

// ---------- 域 actor ----------

/// 域 actor 状态（**唯一写者**：一切可变状态只在本执行流上改）。
pub struct DetailContentVM {
    /// `file-service` actor 句柄（装配期注入；`None` = 测试缺位/未装载）。
    svc: Option<ActorRef<FileService>>,
    /// 开签口（接口注入；实现在 `src/shell`）。
    opener: Arc<dyn TabOpener>,
    /// 出口载体。
    shared: Arc<Shared>,
    /// path → entry（真值；内容长期住这里 = 数据主权）。
    entries: HashMap<PathBuf, Entry>,
    /// 发布版本（单调，本执行流私有）。
    version: u64,
}

/// 入站命令（GUI/壳 → VM；均 tell —— 受理与否由 try_send 同步判定）。
#[derive(Clone)]
pub(crate) struct VmOpen(pub PathBuf);
#[derive(Clone)]
pub(crate) struct VmReload(pub PathBuf);
#[derive(Clone)]
pub(crate) struct VmUnwatch(pub PathBuf);

impl Actor for DetailContentVM {
    type Args = (
        Option<ActorRef<FileService>>,
        Arc<dyn TabOpener>,
        Arc<Shared>,
    );
    type Error = Infallible;

    async fn on_start(
        (svc, opener, shared): Self::Args,
        me: ActorRef<Self>,
    ) -> Result<Self, Self::Error> {
        // 订阅握手（幂等；fail-fast 留痕 —— 缺位时服务重建也无从补，
        // 本域无 VmSetService：file-service 装载期直起，见 design D9）
        if let Some(svc) = &svc {
            let req = Watch {
                subscriber: VmHandle(Arc::new(me.clone())),
            };
            if svc.tell(req).try_send().is_err() {
                shared.c_failed_sends.fetch_add(1, Ordering::Relaxed);
            }
        }
        Ok(Self {
            svc,
            opener,
            shared,
            entries: HashMap::new(),
            version: 0,
        })
    }
}

impl DetailContentVM {
    /// 发布新版本快照（唯一出口；内容变化才 bump）。
    fn publish(&mut self) {
        self.version += 1;
        let entries = self
            .entries
            .iter()
            .map(|(p, e)| {
                (
                    p.clone(),
                    EntryView {
                        state: e.state.clone(),
                        content: e.content.clone(),
                        view: e.view,
                    },
                )
            })
            .collect();
        self.shared.published.store(Some(Arc::new(DetailSnapshot {
            version: self.version,
            entries,
        })));
    }

    /// VmOpen（决议 #2 先开签）：认领 → 立 entry → 开签 → ask 服务。
    async fn on_open(&mut self, path: PathBuf) {
        // 决议 #4：未认领 = 无任何可见变化（不开签、不问服务、不改状态）
        let Some(view) = claim_file(&path) else {
            return;
        };
        self.shared.c_opens.fetch_add(1, Ordering::Relaxed);

        // entry 已在（Loading 在途 / Ready / Dirty）→ 只 select，不起第二读
        // （Failed 例外：重开即重试）
        if let Some(entry) = self.entries.get(&path) {
            let loading_or_live = !matches!(entry.state, EntryState::Failed { .. });
            self.opener.open_detail_tab(&path, view);
            if loading_or_live {
                return;
            }
            // Failed → 落回 Loading 重试（下落 ask）
        } else {
            // 先开签：受理即立 entry（Loading）并开签，不等内容
            self.entries.insert(
                path.clone(),
                Entry {
                    state: EntryState::Loading {
                        handle: None,
                        pct: 0,
                    },
                    content: None,
                    view,
                },
            );
            self.publish();
            self.opener.open_detail_tab(&path, view);
        }
        self.ask_open(path).await;
    }

    /// ask `file-service` Open 并落地三态（open 与 reload 共用）。
    async fn ask_open(&mut self, path: PathBuf) {
        self.shared.c_open_asks.fetch_add(1, Ordering::Relaxed);
        let Some(svc) = self.svc.clone() else {
            self.settle(&path, OpenReply::Failed {
                reason: "文件服务未就绪".to_string(),
            });
            return;
        };
        let reply = match tokio::time::timeout(
            VM_ASK_TIMEOUT,
            svc.ask(Open {
                path: path.clone(),
            }),
        )
        .await
        {
            Ok(Ok(reply)) => reply,
            Ok(Err(_)) => OpenReply::Failed {
                reason: "文件服务不可达".to_string(),
            },
            Err(_elapsed) => OpenReply::Failed {
                reason: "文件服务超时".to_string(),
            },
        };
        self.settle(&path, reply);
    }

    /// 三态落地（entry 仍在才落 —— ask 期间关签的晚到结果直接丢）。
    fn settle(&mut self, path: &Path, reply: OpenReply) {
        let Some(entry) = self.entries.get_mut(path) else {
            return;
        };
        match reply {
            OpenReply::Ready { content, handle: _ } => {
                // 内容就位即 Ready（spec: content replaces loading）
                entry.content = Some(content);
                entry.state = EntryState::Ready;
            }
            OpenReply::Pending { handle } => {
                entry.state = EntryState::Loading {
                    handle: Some(handle),
                    pct: 0,
                };
            }
            OpenReply::Failed { reason } => {
                entry.content = None;
                entry.state = EntryState::Failed { reason };
            }
        }
        self.publish();
    }

    /// VmReload（spec: Reload replaces content with a fresh read）。
    async fn on_reload(&mut self, path: PathBuf) {
        let Some(entry) = self.entries.get_mut(&path) else {
            return; // 无 entry 零变化
        };
        if matches!(entry.state, EntryState::Loading { .. }) {
            return; // 在读中不重复（幂等）
        }
        self.shared.c_reloads.fetch_add(1, Ordering::Relaxed);
        entry.state = EntryState::Loading {
            handle: None,
            pct: 0,
        };
        entry.content = None;
        self.publish();
        self.ask_open(path).await;
    }

    /// VmUnwatch（决议 #3：账本回边的落点）：撤 entry（丢内容）+
    /// Tell 服务停听/取消在途读。
    fn on_close(&mut self, path: &Path) {
        if self.entries.remove(path).is_none() {
            return; // 幂等：重复 close 零变化
        }
        self.shared.c_closes.fetch_add(1, Ordering::Relaxed);
        self.publish();
        if let Some(svc) = &self.svc {
            if svc
                .tell(Unwatch {
                    path: path.to_path_buf(),
                })
                .try_send()
                .is_err()
            {
                self.shared.c_failed_sends.fetch_add(1, Ordering::Relaxed);
            }
        }
    }

    /// 推送分派（进度门卫 / 完成落地 / 变更置脏）。
    fn on_event(&mut self, event: FileEvent) {
        match event {
            FileEvent::Progress(p) => {
                // 门卫：仅 Loading 且句柄匹配；pct 单调不减
                let mut bumped = false;
                if let Some(entry) = self.entries.values_mut().find(|e| {
                    matches!(&e.state, EntryState::Loading { handle: Some(h), .. } if *h == p.handle)
                }) {
                    if let EntryState::Loading { pct, .. } = &mut entry.state {
                        if p.pct > *pct {
                            *pct = p.pct;
                            bumped = true;
                        }
                    }
                }
                if bumped {
                    self.publish();
                }
            }
            FileEvent::ReadComplete(done) => {
                // 句柄/路径双重门卫：晚到/被关签的结果直接丢
                let Some(entry) = self.entries.get_mut(&done.path) else {
                    return;
                };
                let matches = matches!(
                    &entry.state,
                    EntryState::Loading { handle: Some(h), .. } if *h == done.handle
                );
                if !matches {
                    return;
                }
                match done.result {
                    Ok(content) => {
                        entry.content = Some(content);
                        entry.state = EntryState::Ready;
                    }
                    Err(reason) => {
                        entry.content = None;
                        entry.state = EntryState::Failed { reason };
                    }
                }
                self.publish();
            }
            FileEvent::FileChanged(changed) => {
                // spec: Dirty 幂等 —— 已 Dirty/Loading/Failed 不重复发布
                let Some(entry) = self.entries.get_mut(&changed.path) else {
                    return;
                };
                if !matches!(entry.state, EntryState::Ready) {
                    return;
                }
                entry.state = EntryState::Dirty;
                self.publish();
            }
        }
    }
}

// ---------------- typed 消息处理 ----------------

impl Message<VmOpen> for DetailContentVM {
    type Reply = ();
    async fn handle(&mut self, msg: VmOpen, _ctx: &mut Context<Self, Self::Reply>) -> Self::Reply {
        self.on_open(msg.0).await;
    }
}

impl Message<VmReload> for DetailContentVM {
    type Reply = ();
    async fn handle(
        &mut self,
        msg: VmReload,
        _ctx: &mut Context<Self, Self::Reply>,
    ) -> Self::Reply {
        self.on_reload(msg.0).await;
    }
}

impl Message<VmUnwatch> for DetailContentVM {
    type Reply = ();
    async fn handle(
        &mut self,
        msg: VmUnwatch,
        _ctx: &mut Context<Self, Self::Reply>,
    ) -> Self::Reply {
        self.on_close(&msg.0);
    }
}

/// 服务推送入口（`PushPort` 接收半边）。
impl Message<FileEvent> for DetailContentVM {
    type Reply = ();
    async fn handle(
        &mut self,
        msg: FileEvent,
        _ctx: &mut Context<Self, Self::Reply>,
    ) -> Self::Reply {
        self.on_event(msg);
    }
}

// ---------------- handle（GUI 侧唯一入口） ----------------

/// 物理宿主：惰性自持的 1-worker runtime（asset `vm_runtime` 同款 ——
/// kameo spawn 需 tokio 上下文，而主线程不在任何 runtime 内）。
fn vm_runtime() -> &'static tokio::runtime::Runtime {
    static RT: OnceLock<tokio::runtime::Runtime> = OnceLock::new();
    RT.get_or_init(|| {
        tokio::runtime::Builder::new_multi_thread()
            .worker_threads(1)
            .enable_all()
            .thread_name("detail-vm")
            .build()
            .expect("detail-vm runtime")
    })
}

/// 域 handle（克隆廉价；装配期注入，面板/宿主只经它读写）。
#[derive(Clone)]
pub struct DetailDomain {
    vm: ActorRef<DetailContentVM>,
    shared: Arc<Shared>,
}

impl DetailDomain {
    /// 起域 actor（有界信箱 fail-fast；bootstrap 装载后调用）。
    pub fn spawn(
        service: Option<ActorRef<FileService>>,
        opener: Arc<dyn TabOpener>,
    ) -> Self {
        let rt = vm_runtime();
        let _guard = rt.enter();
        let shared = Arc::new(Shared::default());
        let vm = DetailContentVM::spawn_with_mailbox(
            (service, opener, shared.clone()),
            mailbox::bounded::<DetailContentVM>(VM_MAILBOX_BOUND),
        );
        drop(_guard);
        Self { vm, shared }
    }

    // ---- 命令（tell；受理即信箱顺序执行） ----

    /// 打开文件（认领门在 VM 内；未认领零变化）。
    pub fn open(&self, path: impl Into<PathBuf>) {
        let _ = self.vm.tell(VmOpen(path.into())).try_send();
    }

    /// 重载（Dirty/Failed → Loading → Ready/Failed）。
    pub fn reload(&self, path: impl Into<PathBuf>) {
        let _ = self.vm.tell(VmReload(path.into())).try_send();
    }

    /// 关签联动（账本回边调用）：撤内容 + 停听/取消在途读。
    pub fn close(&self, path: impl Into<PathBuf>) {
        let _ = self.vm.tell(VmUnwatch(path.into())).try_send();
    }

    // ---- 快照读口（无锁；render 不等域计算） ----

    /// 当前版本化快照（None = 尚未发布过）。
    pub fn snapshot(&self) -> Option<Arc<DetailSnapshot>> {
        self.shared.published.load_full()
    }

    /// 当前快照版本（wake 第一道门的比对键；未发布 = 0）。
    pub fn version(&self) -> u64 {
        self.snapshot().map_or(0, |s| s.version)
    }

    /// 观测计数（测试/诊断读口）。
    pub fn counters(&self) -> DetailCounters {
        self.shared.counters()
    }

    /// 测试注入缝（view 测试驱动 FileEvent；生产边零表面）。
    #[cfg(test)]
    pub fn inject(&self, event: FileEvent) {
        let _ = self.vm.tell(event).try_send();
    }
}

#[cfg(test)]
mod tests;
