//! `DetailContentVM`：文件详情内容域的 **kameo actor**（change
//! detail-content-file-subsystem task 2.x，asset-kameo 模板落点）。
//!
//! 三态出口（asset vm 同构）：
//!
//! - **快照** — 版本化 `Arc<DetailSnapshot>` 原子发布（arc-swap 无锁读，
//!   render 不等域计算）；
//! - **命令** — 一切非只读意图（open/reload/close）经信箱进入，单写者
//!   顺序执行流 ask `file-subsystem`（future 直答 + 调用方自持截止时限）；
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
use file_subsystem::contract::{FileEvent, Open, OpenReply, ReadHandle, Unwatch, VmHandle, Watch};
use file_subsystem::FileService;
use missive_subsystem::contract::{GetChain, MissiveInfo, OpError, Status};
use missive_subsystem::service::MissiveService;
use kameo::actor::{Actor, ActorRef, Spawn};
use kameo::error::Infallible;
use kameo::mailbox;
use kameo::message::{Context, Message};
use tokio::sync::oneshot;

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

// ---------- 对象键（spec: entries 键泛化；design D5） ----------

/// 对象键：快照 entries 的身份（文件 = 路径、书信 = 链锚 id；两族互不
/// 串键 —— center-tabs 签族命名空间同源）。
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub enum ObjectKey {
    /// 文件（绝对路径即身份）。
    File(PathBuf),
    /// 书信（链锚 id 即身份；一链一签的锚点）。
    Missive(i64),
}

// ---------- Tabs 开签口（决议 #1：接口，壳实现） ----------

/// 「Tabs 开签口」—— detail-content 对 center-tabs 的**唯一依赖面**。
///
/// trait 定义在本 crate（域只表达语义），实现在 `src/shell`（组 TabKey →
/// `TabsVM::open_tab`）。同一路径重复调用 = 账本命中臂（select +
/// refocus），去重语义由账本兑现。
pub trait TabOpener: Send + Sync + 'static {
    fn open_detail_tab(&self, path: &Path, view: FileViewKind);
    /// 书信链签（design D6：锚 id 即签身份；一链一签，链内再点 = 选签）。
    fn open_missive_tab(&self, anchor: i64);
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
    /// 书信链签队（锚 id；task 4.2 泵排水 —— 与文件队同拍不同列）。
    pending_missive: std::sync::Mutex<Vec<i64>>,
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

    /// 书信链签排水（task 4.2 泵调用；空队零成本）。
    pub fn take_pending_missives(&self) -> Vec<i64> {
        std::mem::take(
            &mut *self
                .pending_missive
                .lock()
                .expect("detail queue opener poisoned"),
        )
    }

    /// 书信链签在队数（测试等链用）。
    pub fn pending_missive_len(&self) -> usize {
        self.pending_missive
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

    fn open_missive_tab(&self, anchor: i64) {
        self.pending_missive
            .lock()
            .expect("detail queue opener poisoned")
            .push(anchor);
    }
}

/// 回答出口（change add-agent-ask-tool design D6）—— 域只表达语义
/// （“回答这封问题”），送达/记录的编排在宿主实现（主 crate；
/// `TabOpener` 同款依赖方向：trait 定义在本 crate）。
///
/// 回执：`Ok(())` = 已送达已记录（域随后刷新链）；`Err(原因)` = 未记录
/// （域点名展示，框留文本由视图自理）。实现自行调度 —— 域只持有
/// receiver，**不**把 await 挂在信箱上。
pub trait AnswerPort: Send + Sync + 'static {
    /// 提交一次回答（id = 被答的 `new` 书信）。
    fn submit(&self, id: i64, text: String) -> oneshot::Receiver<Result<(), String>>;
}

/// 未接线的惰性回答口（宿主实现落地前的占位；测试缺省同用）：
/// 恒 `Err` —— 不假装送达（spec: failure surfaces the reason）。
pub fn inert_answer_port() -> Arc<dyn AnswerPort> {
    struct Inert;
    impl AnswerPort for Inert {
        fn submit(&self, _id: i64, _text: String) -> oneshot::Receiver<Result<(), String>> {
            let (tx, rx) = oneshot::channel();
            let _ = tx.send(Err("回答通道未接线".to_string()));
            rx
        }
    }
    Arc::new(Inert)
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

/// 回答流状态（change add-agent-ask-tool；spec: Answer submission is
/// single-flight / A failed submission keeps the answer for retry）。
#[derive(Clone, Debug, PartialEq, Default)]
pub enum AnswerFlow {
    /// 无在途、无错误（默认）。
    #[default]
    Idle,
    /// 提交在途 —— 域侧单飞闸（在途拒二次；成功后保持到链刷新落地）。
    InFlight,
    /// 上次提交失败（点名原因；框留文本由视图自理）。
    Failed(String),
}

/// entry 载荷（design D5 分形态：各持所需字段 —— 文件持内容/查看种类，
/// 书信持链/选中光标/回答流）。
#[derive(Clone, Debug, PartialEq)]
pub enum EntryBody {
    /// 文件形态：域持有的内容（Loading/Failed 为 `None`；关签即丢）+
    /// 查看种类（认领门分派结果）。
    File {
        content: Option<Arc<str>>,
        view: FileViewKind,
    },
    /// 书信形态：head→tail 有序全链 + 选中光标（task 2.2 落地构造）
    /// + 回答流（add-agent-ask-tool：单飞位/失败点名）。
    Missive {
        chain: Vec<MissiveInfo>,
        selected: i64,
        answer: AnswerFlow,
    },
}

/// 快照中的 entry 视图（view 只读这个）。
#[derive(Clone, Debug, PartialEq)]
pub struct EntryView {
    /// 三态（两形态共用：Loading → Ready/Failed；Dirty 仅文件形态）。
    pub state: EntryState,
    /// 形态载荷。
    pub body: EntryBody,
}

impl EntryView {
    /// 文件形态的内容（书信形态 = `None`；文件 viewer 兜底防御）。
    pub fn file_content(&self) -> Option<Arc<str>> {
        match &self.body {
            EntryBody::File { content, .. } => content.clone(),
            EntryBody::Missive { .. } => None,
        }
    }

    /// 文件形态的查看种类（书信形态 = `None`）。
    pub fn file_kind(&self) -> Option<FileViewKind> {
        match &self.body {
            EntryBody::File { view, .. } => Some(*view),
            EntryBody::Missive { .. } => None,
        }
    }
}

/// 版本化快照（读面单元；不可变，整体替换）。
#[derive(Clone, Debug, PartialEq)]
pub struct DetailSnapshot {
    /// 发布版本：每次落地 +1（单调）；watcher 以 `version > painted`
    /// 决定是否重绘（第一道门）。
    pub version: u64,
    /// 对象键 → entry 视图。
    pub entries: HashMap<ObjectKey, EntryView>,
}

impl DetailSnapshot {
    /// 文件 entry 读口（书信 entry 不落此键；文件 viewer / 测试共用）。
    pub fn file_entry(&self, path: &Path) -> Option<&EntryView> {
        self.entries.get(&ObjectKey::File(path.to_path_buf()))
    }
}

/// 域内 entry（actor 私有真值）。
struct Entry {
    state: EntryState,
    body: EntryBody,
}

// ---------- Shared（handle 读 + actor 写） ----------

/// 三态出口的共享载体。类型公开仅因 `Actor::Args` 接口可见性（E0446）；
/// 字段私有。
#[doc(hidden)]
#[derive(Default)]
pub struct Shared {
    published: ArcSwapOption<DetailSnapshot>,
    /// `VmOpen` 受理数（文件/书信；含重复 select）。
    c_opens: AtomicUsize,
    /// 发往服务的 ask 数（文件 Open / 书信 GetChain；去重判据：在途期间
    /// 重复 open 不 +1）。
    c_open_asks: AtomicUsize,
    /// reload 受理数。
    c_reloads: AtomicUsize,
    /// close（撤 entry + 停听）受理数。
    c_closes: AtomicUsize,
    /// try_send 即败数（fail-fast 留痕）。
    c_failed_sends: AtomicUsize,
    /// 测试缝：链读 ask 截止覆写（并行测试互不串扰；missive Shared 同款）。
    #[cfg(test)]
    ask_timeout: std::sync::Mutex<Option<Duration>>,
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

    fn ask_timeout(&self) -> Duration {
        #[cfg(test)]
        if let Some(d) = *self
            .ask_timeout
            .lock()
            .expect("detail ask timeout seam poisoned")
        {
            return d;
        }
        VM_ASK_TIMEOUT
    }
}

// ---------- 链失败归因（书信服务错误 → 用户可见原因） ----------

/// 链读错误 → entry 失败原因（点名原因，spec: fail explicitly）。
fn chain_failure_reason(error: OpError) -> String {
    match error {
        OpError::NotFound(id) => format!("书信 #{id} 不存在"),
        OpError::NoWorkspace => "工作区未绑定".to_string(),
        other => format!("取链失败：{other}"),
    }
}

// ---------- 域 actor ----------

/// 域 actor 状态（**唯一写者**：一切可变状态只在本执行流上改）。
pub struct DetailContentVM {
    /// `file-subsystem` actor 句柄（装配期注入；`None` = 测试缺位/未装载）。
    svc: Option<ActorRef<FileService>>,
    /// `MissiveService` actor 句柄（装配期注入；链读面，design D7 ——
    /// 一个 VM 与多个服务交往，view-model 纪律允许）。
    missive_svc: Option<ActorRef<MissiveService>>,
    /// 开签口（接口注入；实现在 `src/shell`）。
    opener: Arc<dyn TabOpener>,
    /// 回答口（接口注入；实现在主 crate —— 送达/记录编排，design D6）。
    answer: Arc<dyn AnswerPort>,
    /// 出口载体。
    shared: Arc<Shared>,
    /// 对象键 → entry（真值；内容/链长期住这里 = 数据主权）。
    entries: HashMap<ObjectKey, Entry>,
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
/// 打开书信链签（锚 id；design D3/D6 —— 一链一签）。
#[derive(Clone)]
pub(crate) struct VmOpenMissive(pub i64);
/// 关闭书信链签（账本回边；spec: 关签即丢链）。
#[derive(Clone)]
pub(crate) struct VmCloseMissive(pub i64);
/// 提交回答（view → 域；spec: viewer dispatches, SHALL NOT record）。
#[derive(Clone)]
pub(crate) struct VmAnswer {
    pub id: i64,
    pub text: String,
}
/// 回答回执（域内**二次消息**：回答口的送达可达 15s，若在 handler 里
/// await 会连坐链读/文件读 —— design D6：信箱永不挂等待）。
#[derive(Clone)]
pub(crate) struct VmAnswerDone {
    pub anchor: i64,
    pub outcome: Result<(), String>,
}

impl Actor for DetailContentVM {
    type Args = (
        Option<ActorRef<FileService>>,
        Option<ActorRef<MissiveService>>,
        Arc<dyn TabOpener>,
        Arc<dyn AnswerPort>,
        Arc<Shared>,
    );
    type Error = Infallible;

    async fn on_start(
        (svc, missive_svc, opener, answer, shared): Self::Args,
        me: ActorRef<Self>,
    ) -> Result<Self, Self::Error> {
        // 订阅握手（幂等；fail-fast 留痕 —— 缺位时服务重建也无从补，
        // 本域无 VmSetService：file-subsystem 装载期直起，见 design D9）。
        // 面向 missive_svc 无握手：链读是拉面（GetChain ask），零推送。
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
            missive_svc,
            opener,
            answer,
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
            .map(|(k, e)| {
                (
                    k.clone(),
                    EntryView {
                        state: e.state.clone(),
                        body: e.body.clone(),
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
        if let Some(entry) = self.entries.get(&ObjectKey::File(path.clone())) {
            let loading_or_live = !matches!(entry.state, EntryState::Failed { .. });
            self.opener.open_detail_tab(&path, view);
            if loading_or_live {
                return;
            }
            // Failed → 落回 Loading 重试（下落 ask）
        } else {
            // 先开签：受理即立 entry（Loading）并开签，不等内容
            self.entries.insert(
                ObjectKey::File(path.clone()),
                Entry {
                    state: EntryState::Loading {
                        handle: None,
                        pct: 0,
                    },
                    body: EntryBody::File {
                        content: None,
                        view,
                    },
                },
            );
            self.publish();
            self.opener.open_detail_tab(&path, view);
        }
        self.ask_open(path).await;
    }

    /// ask `file-subsystem` Open 并落地三态（open 与 reload 共用）。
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
        let Some(entry) = self.entries.get_mut(&ObjectKey::File(path.to_path_buf())) else {
            return;
        };
        let EntryBody::File { content, .. } = &mut entry.body else {
            return; // 形态不匹配（防御）：文件结算不落书信 entry
        };
        match reply {
            OpenReply::Ready { content: ready, handle: _ } => {
                // 内容就位即 Ready（spec: content replaces loading）
                *content = Some(ready);
                entry.state = EntryState::Ready;
            }
            OpenReply::Pending { handle } => {
                entry.state = EntryState::Loading {
                    handle: Some(handle),
                    pct: 0,
                };
            }
            OpenReply::Failed { reason } => {
                *content = None;
                entry.state = EntryState::Failed { reason };
            }
        }
        self.publish();
    }

    // ---------- 书信链（change add-missive-chain-detail；design D2/D3/D6） ----------

    /// VmOpenMissive（design D3/D6）：三臂分派 —— 臂0 同锚既有 entry
    /// （在途/已落地 = 选签零二读，Failed = 重试）；臂1 目标已在某条落地
    /// 链内（激活该签 + 光标翻转，不另开签不重取）；臂2 全新开签（受理
    /// 即立 entry + 开签，不等链）。
    async fn on_open_missive(&mut self, anchor: i64) {
        self.shared.c_opens.fetch_add(1, Ordering::Relaxed);

        // 臂0：同锚既有 entry（spec: Repeated intent … selects the tab）
        if let Some(entry) = self.entries.get(&ObjectKey::Missive(anchor)) {
            let loading_or_live = !matches!(entry.state, EntryState::Failed { .. });
            self.opener.open_missive_tab(anchor);
            if loading_or_live {
                return; // Loading 在途 / Ready → 零二读
            }
            // Failed → 重试（下落 ask；state 待回执覆盖，镜像文件语义）
            self.ask_chain(anchor).await;
            return;
        }

        // 臂1（D3）：目标 id 已在某条落地链内 → 激活该签 + 光标翻转；
        // 不另开签、不重取链（spec: One chain is shown in one tab）。
        // 加载中的链链位空（成员关系未知）⇒ 天然落不到这臂（臂3 竞态
        // 场景各开各签，见 task 2.3 测试）。
        let host = self.entries.iter().find_map(|(k, e)| match k {
            ObjectKey::Missive(key)
                if matches!(&e.body, EntryBody::Missive { chain, .. }
                    if chain.iter().any(|m| m.id == anchor)) =>
            {
                Some(*key)
            }
            _ => None,
        });
        if let Some(host) = host {
            self.opener.open_missive_tab(host); // 激活既有签（键 = 首点锚）
            let flipped = match self.entries.get_mut(&ObjectKey::Missive(host)) {
                Some(entry) => match &mut entry.body {
                    EntryBody::Missive { selected, .. } if *selected != anchor => {
                        *selected = anchor;
                        true
                    }
                    _ => false,
                },
                None => false,
            };
            if flipped {
                self.publish();
            }
            return;
        }

        // 臂2：先开签 —— 受理即立 entry（Loading）并开签，不等链
        self.entries.insert(
            ObjectKey::Missive(anchor),
            Entry {
                state: EntryState::Loading {
                    handle: None,
                    pct: 0,
                },
                body: EntryBody::Missive {
                    chain: Vec::new(),
                    selected: anchor,
                    answer: AnswerFlow::Idle,
                },
            },
        );
        self.publish();
        self.opener.open_missive_tab(anchor);
        self.ask_chain(anchor).await;
    }

    /// ask `MissiveService` GetChain（自持 `VM_ASK_TIMEOUT` 截止，design
    /// D7）并落地三态。`c_open_asks` 与文件 ask 共用（去重判据同源）。
    async fn ask_chain(&mut self, anchor: i64) {
        self.shared.c_open_asks.fetch_add(1, Ordering::Relaxed);
        let outcome: Result<Vec<MissiveInfo>, String> = match self.missive_svc.clone() {
            None => Err("书信服务未就绪".to_string()),
            Some(svc) => {
                match tokio::time::timeout(
                    self.shared.ask_timeout(),
                    svc.ask(GetChain { id: anchor }),
                )
                .await
                {
                    Ok(Ok(result)) => result.map_err(chain_failure_reason),
                    Ok(Err(_)) => Err("书信服务不可达".to_string()),
                    Err(_elapsed) => Err("书信服务超时".to_string()),
                }
            }
        };
        self.settle_chain(anchor, outcome);
    }

    /// 链回执落地（entry 仍在才落 —— 关签后晚到的回执静默弃，spec:
    /// late chain reply is discarded）。
    fn settle_chain(&mut self, anchor: i64, outcome: Result<Vec<MissiveInfo>, String>) {
        let Some(entry) = self.entries.get_mut(&ObjectKey::Missive(anchor)) else {
            return;
        };
        let EntryBody::Missive { chain, answer, .. } = &mut entry.body else {
            return; // 形态不匹配（防御）：链结算不落文件 entry
        };
        match outcome {
            Ok(missives) => {
                *chain = missives;
                // 刷新落地 = 回答闭环：单飞位翻 Idle（开签路径本就 Idle，
                // 幂等）—— 框随问题离开 `new` 自行消失。
                *answer = AnswerFlow::Idle;
                entry.state = EntryState::Ready;
            }
            Err(reason) => {
                chain.clear(); // 失败绝不伪装内容（spec: not empty content）
                entry.state = EntryState::Failed { reason };
            }
        }
        self.publish();
    }

    /// VmCloseMissive（spec: Closing a chain tab drops the chain）：撤
    /// entry（链与光标即丢）；链读是拉面 —— 无监听可停，在途回执落已关
    /// 条目由 `settle_chain` 静默弃。
    fn on_close_missive(&mut self, anchor: i64) {
        if self.entries.remove(&ObjectKey::Missive(anchor)).is_none() {
            return; // 幂等：重复 close 零变化
        }
        self.shared.c_closes.fetch_add(1, Ordering::Relaxed);
        self.publish();
    }

    /// VmAnswer（spec: The chain viewer offers an answer box… /
    /// Answer submission is single-flight）：找链 → 目标仍是 `new` +
    /// 域侧单飞闸 → 经回答口出域 → 挂回执续章（[`VmAnswerDone`]）。
    /// **本 handler 不 await**：回答口的送达可达 15s，挂住信箱会连坐
    /// 链读/文件读（design D6：信箱永不挂等待）。
    fn on_answer(&mut self, id: i64, text: String, me: ActorRef<DetailContentVM>) {
        // 找持有该问题的链签（entry 锚 ≠ 提交 id —— 链内任意成员可答）。
        let Some(anchor) = self.entries.iter().find_map(|(k, e)| match k {
            ObjectKey::Missive(a)
                if matches!(&e.body, EntryBody::Missive { chain, .. }
                    if chain.iter().any(|m| m.id == id)) =>
            Some(*a),
            _ => None,
        }) else {
            return; // 无此链（关签竞态，防御）
        };
        {
            let Some(entry) = self.entries.get_mut(&ObjectKey::Missive(anchor)) else {
                return;
            };
            let EntryBody::Missive { chain, answer, .. } = &mut entry.body else {
                return;
            };
            // 目标必须仍是待答（视图状态可能滞后）+ 单飞：在途拒二次；
            // Failed 放行（重试，spec: keeps the box for retry）。
            let unanswered = chain.iter().any(|m| m.id == id && m.status == Status::New);
            if !unanswered || *answer == AnswerFlow::InFlight {
                return;
            }
            *answer = AnswerFlow::InFlight;
        }
        self.publish();

        let rx = self.answer.submit(id, text);
        // 回执续章：await 不进信箱 —— 完成后以 VmAnswerDone 回到本 actor。
        tokio::spawn(async move {
            let outcome = rx
                .await
                .unwrap_or_else(|_| Err("回答通道已关闭".to_string()));
            let _ = me.tell(VmAnswerDone { anchor, outcome }).try_send();
        });
    }

    /// VmAnswerDone：回执落地 —— `Ok` = 已送达已记录 → 链刷新（settle
    /// 翻 Idle，单飞盖到框消失）；`Err` = 未记录 → 点名留错（框留文本
    /// 由视图自理）。晚到遇关签：入口守卫丢弃。
    async fn on_answer_done(&mut self, anchor: i64, outcome: Result<(), String>) {
        match outcome {
            Ok(()) => self.ask_chain(anchor).await,
            Err(reason) => {
                let updated = match self.entries.get_mut(&ObjectKey::Missive(anchor)) {
                    Some(Entry {
                        body: EntryBody::Missive { answer, .. },
                        ..
                    }) => {
                        *answer = AnswerFlow::Failed(reason);
                        true
                    }
                    _ => false, // 已关签：丢弃
                };
                if updated {
                    self.publish();
                }
            }
        }
    }

    /// VmReload（spec: Reload replaces content with a fresh read）。
    async fn on_reload(&mut self, path: PathBuf) {
        let Some(entry) = self.entries.get_mut(&ObjectKey::File(path.clone())) else {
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
        if let EntryBody::File { content, .. } = &mut entry.body {
            *content = None;
        }
        self.publish();
        self.ask_open(path).await;
    }

    /// VmUnwatch（决议 #3：账本回边的落点）：撤 entry（丢内容）+
    /// Tell 服务停听/取消在途读。
    fn on_close(&mut self, path: &Path) {
        if self.entries.remove(&ObjectKey::File(path.to_path_buf())).is_none() {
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
                let Some(entry) = self.entries.get_mut(&ObjectKey::File(done.path.clone())) else {
                    return;
                };
                let matches = matches!(
                    &entry.state,
                    EntryState::Loading { handle: Some(h), .. } if *h == done.handle
                );
                if !matches {
                    return;
                }
                let EntryBody::File { content, .. } = &mut entry.body else {
                    return; // 形态不匹配（防御）：读完成不落书信 entry
                };
                match done.result {
                    Ok(ready) => {
                        *content = Some(ready);
                        entry.state = EntryState::Ready;
                    }
                    Err(reason) => {
                        *content = None;
                        entry.state = EntryState::Failed { reason };
                    }
                }
                self.publish();
            }
            FileEvent::FileChanged(changed) => {
                // spec: Dirty 幂等 —— 已 Dirty/Loading/Failed 不重复发布
                let Some(entry) = self.entries.get_mut(&ObjectKey::File(changed.path.clone())) else {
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

impl Message<VmOpenMissive> for DetailContentVM {
    type Reply = ();
    async fn handle(
        &mut self,
        msg: VmOpenMissive,
        _ctx: &mut Context<Self, Self::Reply>,
    ) -> Self::Reply {
        self.on_open_missive(msg.0).await;
    }
}

impl Message<VmCloseMissive> for DetailContentVM {
    type Reply = ();
    async fn handle(
        &mut self,
        msg: VmCloseMissive,
        _ctx: &mut Context<Self, Self::Reply>,
    ) -> Self::Reply {
        self.on_close_missive(msg.0);
    }
}

impl Message<VmAnswer> for DetailContentVM {
    type Reply = ();
    async fn handle(&mut self, msg: VmAnswer, ctx: &mut Context<Self, Self::Reply>) -> Self::Reply {
        self.on_answer(msg.id, msg.text, ctx.actor_ref().clone());
    }
}

impl Message<VmAnswerDone> for DetailContentVM {
    type Reply = ();
    async fn handle(
        &mut self,
        msg: VmAnswerDone,
        _ctx: &mut Context<Self, Self::Reply>,
    ) -> Self::Reply {
        self.on_answer_done(msg.anchor, msg.outcome).await;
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
        missive: Option<ActorRef<MissiveService>>,
        opener: Arc<dyn TabOpener>,
        answer: Arc<dyn AnswerPort>,
    ) -> Self {
        let rt = vm_runtime();
        let _guard = rt.enter();
        let shared = Arc::new(Shared::default());
        let vm = DetailContentVM::spawn_with_mailbox(
            (service, missive, opener, answer, shared.clone()),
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

    /// 打开书信链签（design D4/D6：受理即开签、取链后落地；一链一签
    /// 的去重在 VM 内）。
    pub fn open_missive(&self, anchor: i64) {
        let _ = self.vm.tell(VmOpenMissive(anchor)).try_send();
    }

    /// 关签联动（账本回边调用）：撤链 entry（关签即丢；无监听可停）。
    pub fn close_missive(&self, anchor: i64) {
        let _ = self.vm.tell(VmCloseMissive(anchor)).try_send();
    }

    /// 提交回答（spec: viewer dispatches … SHALL NOT record/deliver）：
    /// 受理即信箱顺序执行；送达与记录在回答口（宿主），成功由域刷新链、
    /// 失败点名留错。
    pub fn answer(&self, id: i64, text: impl Into<String>) {
        let _ = self
            .vm
            .tell(VmAnswer {
                id,
                text: text.into(),
            })
            .try_send();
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

pub mod ask_form;

#[cfg(test)]
mod tests;
