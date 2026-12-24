//! `FileService`：文件读路的 **kameo actor**（change detail-content-file-subsystem
//! task 1.3，形态对齐 `asset_subsystem::service`）。
//!
//! ## actor 通路形态（design D10）
//!
//! - **写只在自身信箱顺序执行流**（kameo actor = 单写者，无锁）；
//! - 入站 = typed 消息（`Open` ask 三态回执；`Cancel`/`Watch`/`Unwatch`
//!   tell；work 线程回投 `ReadProgress`/`ReadDone`/`FileChanged`）；
//! - 出站 = ask 回执（future 直答）+ [`FileEvent`] 推送（订阅者经
//!   [`crate::contract::VmHandle`] 推口）；
//! - **有界信箱 fail-fast**（design D4）：满即失败、不背压；完成回投是
//!   落地事实 —— 短延时重投，终失败点名落日志（asset enum_done 同款）。
//!
//! ## 快/慢路（spec: Open replies with one of three states）
//!
//! handler 把读交给 work 线程后**有界等待**（[`OPEN_FAST_DEADLINE`]）：
//! 内结算 → `Ready`/`Failed` 直答；超时 → `Pending{handle}` 直答，结算
//! 转前置任务回投 `ReadDone`（慢路完成 → 订阅者 `ReadComplete` 推送）。
//! 阻塞上界 = deadline（32ms，可测缝覆写）。
//!
//! ## 数据主权（spec: The service does not retain file content）
//!
//! 本 actor 的长期状态**只有**在途镜像（reading/in_flight）、取消集合与
//! 订阅者 —— 没有任何字段承载已交付内容；内容经回执/推送过路即弃。

use app_core::contract::file::FileEvents;
use std::collections::{HashMap, HashSet};
use std::path::PathBuf;
use std::sync::Arc;
use std::time::Duration;

use crate::contract::{
    Cancel, FileChanged, FileEvent, Open, OpenReply, Progress, ReadComplete, ReadDone, ReadHandle,
    ReadProgress, Unwatch, Watch,
};
use crate::local_file::{WorkerCmd, WorkerHandle, spawn_worker};
use app_core::kameo::actor::{Actor, ActorRef, PreparedActor};
use app_core::kameo::error::Infallible;
use app_core::kameo::mailbox;
use app_core::kameo::message::{Context, Message};

/// actor 信箱容量（design D4：容量即失败边界 —— 满即 fail-fast）。
pub const SERVICE_MAILBOX_BOUND: usize = 64;

/// 快路等待上界：窗口内结算 → `Ready`/`Failed` 直答；超时 → `Pending`。
/// 阻塞执行流的上界即此值（测试以 ZERO 覆写强制慢路）。
pub const OPEN_FAST_DEADLINE: Duration = Duration::from_millis(32);

/// 慢路回投满载重试延时（asset `SELF_RETRY_DELAY` 同款）。
const SELF_RETRY_DELAY: Duration = Duration::from_millis(5);

/// 文件读路服务 actor（信箱顺序执行流 = 唯一写者；簿记与转发，零 fs）。
pub struct FileService {
    /// 自身引用（work 线程回投 / 前置任务回投用；装配期注入）。
    me: ActorRef<Self>,
    /// work 线程句柄（读/挂听/停听命令入口）。
    worker: WorkerHandle,
    /// 句柄发号器（单调）。
    next_handle: u64,
    /// 在途读镜像：句柄 → 路径（取消路由 / 进度门卫）。
    reading: HashMap<ReadHandle, PathBuf>,
    /// 在途读镜像：路径 → 句柄（同路径去重 —— 不起第二读）。
    in_flight: HashMap<PathBuf, ReadHandle>,
    /// 已取消句柄（抑制完成；`ReadDone` 到达即修剪，不漏账）。
    cancelled: HashSet<ReadHandle>,
    /// 订阅者（进度/完成/变更的推送目的地；`Watch` 握手登记）。
    subscriber: Option<Arc<dyn FileEvents>>,
    /// 快路等待上界（测试缝：ZERO 强制慢路）。
    #[cfg(test)]
    fast_deadline: Duration,
    /// 测试观测：受理过的 Open 总数（同路径去重的判据面）。
    #[cfg(test)]
    pub(crate) opens_seen: usize,
}

impl FileService {
    /// 以自身引用装配（`PreparedActor` 先取 ref 再构造 —— asset 同款）。
    pub(crate) fn with_self(me: ActorRef<Self>) -> Self {
        let worker = spawn_worker(me.clone());
        Self {
            me,
            worker,
            next_handle: 0,
            reading: HashMap::new(),
            in_flight: HashMap::new(),
            cancelled: HashSet::new(),
            subscriber: None,
            #[cfg(test)]
            fast_deadline: OPEN_FAST_DEADLINE,
            #[cfg(test)]
            opens_seen: 0,
        }
    }

    #[cfg(test)]
    pub(crate) fn with_fast_deadline(mut self, d: Duration) -> Self {
        self.fast_deadline = d;
        self
    }

    fn fast_deadline(&self) -> Duration {
        #[cfg(test)]
        {
            return self.fast_deadline;
        }
        #[cfg(not(test))]
        {
            OPEN_FAST_DEADLINE
        }
    }

    fn next_handle(&mut self) -> ReadHandle {
        self.next_handle += 1;
        ReadHandle(self.next_handle)
    }

    /// 推送（无订阅者不发 —— 对齐 asset `emit` 字面语义）。
    fn emit(&self, event: FileEvent) {
        if let Some(sub) = &self.subscriber {
            sub.on_file_event(event);
        }
    }

    // ---------- 状态机（簿记；fs 全在 work 线程） ----------

    /// Open：同路径在读 → 复用句柄直答 `Pending`（不起第二读）；
    /// 否则发号 → 交 work 线程 → 有界等待结算（快路直答 / 慢路转回投）。
    async fn on_open(&mut self, path: PathBuf) -> OpenReply {
        #[cfg(test)]
        {
            self.opens_seen += 1;
        }
        if let Some(&existing) = self.in_flight.get(&path) {
            return OpenReply::Pending { handle: existing };
        }
        let handle = self.next_handle();
        self.reading.insert(handle, path.clone());
        self.in_flight.insert(path.clone(), handle);

        let (tx, mut rx) = app_core::tokio::sync::oneshot::channel();
        self.worker.send(WorkerCmd::Read {
            handle,
            path: path.clone(),
            reply: tx,
        });

        // 测试缝（ZERO）：确定性强制慢路 —— 不等结算，直转回投
        #[cfg(test)]
        if self.fast_deadline.is_zero() {
            spawn_forwarder(self.me.clone(), handle, path, rx);
            return OpenReply::Pending { handle };
        }

        match app_core::tokio::time::timeout(self.fast_deadline(), &mut rx).await {
            // 快路：窗口内结算 —— 内容/原因直答，监听随成功挂上
            // （外层 = timeout，内层 = oneshot）
            Ok(Ok(Ok(content))) => {
                self.settle(handle, &path);
                self.worker.send(WorkerCmd::Watch { path });
                OpenReply::Ready {
                    content: Arc::from(content),
                    handle,
                }
            }
            Ok(Ok(Err(reason))) => {
                self.settle(handle, &path);
                OpenReply::Failed { reason }
            }
            // work 线程已亡（oneshot 关闭）：点名失败，不留暗账
            Ok(Err(_)) => {
                self.settle(handle, &path);
                OpenReply::Failed {
                    reason: "read task failed".to_string(),
                }
            }
            // 慢路：Pending 直答；结算转前置任务回投自己信箱
            Err(_elapsed) => {
                spawn_forwarder(self.me.clone(), handle, path, rx);
                OpenReply::Pending { handle }
            }
        }
    }

    /// 结算：撤销在途镜像（快路用；慢路走 `on_read_done`）。
    fn settle(&mut self, handle: ReadHandle, path: &std::path::Path) {
        self.reading.remove(&handle);
        if self.in_flight.get(path) == Some(&handle) {
            self.in_flight.remove(path);
        }
    }

    /// 慢读完成落地（work/前置任务回投）：取消抑制 → 成功挂听 + 推完成。
    fn on_read_done(&mut self, done: ReadDone) {
        // 取消已发生 ⇒ 抑制完成（spec: Cancel … suppress its completion）
        if self.cancelled.remove(&done.handle) {
            self.settle(done.handle, &done.path);
            return;
        }
        // 未知/已结算句柄（重复回投）⇒ 静默丢
        if self.reading.remove(&done.handle).is_none() {
            return;
        }
        if self.in_flight.get(&done.path) == Some(&done.handle) {
            self.in_flight.remove(&done.path);
        }
        match &done.result {
            Ok(_) => self.worker.send(WorkerCmd::Watch {
                path: done.path.clone(),
            }),
            Err(_) => {}
        }
        self.emit(FileEvent::ReadComplete(ReadComplete {
            handle: done.handle,
            path: done.path,
            result: done.result,
        }));
    }

    /// Cancel：仅在途句柄入取消集合（已完/未知 = 幂等 no-op，且不漏账）。
    fn on_cancel(&mut self, handle: ReadHandle) {
        let Some(path) = self.reading.remove(&handle) else {
            return; // 已完成 / 未知 —— 无害 no-op
        };
        if self.in_flight.get(&path) == Some(&handle) {
            self.in_flight.remove(&path);
        }
        self.cancelled.insert(handle);
        self.worker.mark_cancelled(handle);
    }

    /// Unwatch：停该文件监听（work 线程幂等移除）+ 取消其在途读。
    fn on_unwatch(&mut self, path: &std::path::Path) {
        if let Some(&handle) = self.in_flight.get(path) {
            self.on_cancel(handle);
        }
        self.worker.send(WorkerCmd::Unwatch {
            path: path.to_path_buf(),
        });
    }
}

/// 慢路前置任务：等 work 线程结算 → fail-fast 回投自己信箱。
fn spawn_forwarder(
    me: ActorRef<FileService>,
    handle: ReadHandle,
    path: PathBuf,
    rx: app_core::tokio::sync::oneshot::Receiver<Result<String, String>>,
) {
    app_core::tokio::spawn(async move {
        let result = match rx.await {
            Ok(r) => r.map(Arc::from),
            Err(_) => Err("read task failed".to_string()),
        };
        retry_tell(
            me,
            ReadDone {
                handle,
                path,
                result,
            },
        )
        .await;
    });
}

/// 完成回投的 fail-fast 重投（落地事实不静默丢；asset enum_done 同款）。
async fn retry_tell(me: ActorRef<FileService>, msg: ReadDone) {
    let mut pending = Some(msg);
    while let Some(m) = pending.take() {
        match me.tell(m).try_send() {
            Ok(()) => break,
            Err(e) => {
                let m = e.msg().expect("MailboxFull carries the message back");
                if me.is_alive() {
                    app_core::log::warn!(
                        "file-subsystem ReadDone mailbox full; retry in {SELF_RETRY_DELAY:?}"
                    );
                    app_core::tokio::time::sleep(SELF_RETRY_DELAY).await;
                    pending = Some(m);
                } else {
                    app_core::log::error!("file-subsystem ReadDone dropped: actor stopped");
                }
            }
        }
    }
}

// ---------------- Actor ----------------

impl Actor for FileService {
    type Args = Self;
    type Error = Infallible;

    async fn on_start(args: Self::Args, _: ActorRef<Self>) -> Result<Self, Self::Error> {
        Ok(args)
    }
}

// ---------------- typed 消息处理 ----------------

impl Message<Open> for FileService {
    // kameo 0.22: 非 `Result` 载荷需 `Reply` 实现 —— 统一走
    // `Result<_, Infallible>` 形状（asset 同款）；三态失败已在
    // `OpenReply::Failed` 带内，无结构化 handler 错误面。
    type Reply = Result<OpenReply, Infallible>;
    async fn handle(&mut self, msg: Open, _ctx: &mut Context<Self, Self::Reply>) -> Self::Reply {
        Ok(self.on_open(msg.path).await)
    }
}

impl Message<Cancel> for FileService {
    type Reply = ();
    async fn handle(&mut self, msg: Cancel, _ctx: &mut Context<Self, Self::Reply>) -> Self::Reply {
        self.on_cancel(msg.handle);
    }
}

impl Message<Watch> for FileService {
    type Reply = ();
    async fn handle(&mut self, msg: Watch, _ctx: &mut Context<Self, Self::Reply>) -> Self::Reply {
        self.subscriber = Some(msg.subscriber);
    }
}

impl Message<Unwatch> for FileService {
    type Reply = ();
    async fn handle(&mut self, msg: Unwatch, _ctx: &mut Context<Self, Self::Reply>) -> Self::Reply {
        self.on_unwatch(&msg.path);
    }
}

impl Message<ReadProgress> for FileService {
    type Reply = ();
    async fn handle(
        &mut self,
        msg: ReadProgress,
        _ctx: &mut Context<Self, Self::Reply>,
    ) -> Self::Reply {
        // 门卫：仅在途句柄转发（快路结算后的迟到进度直接滤掉）
        if self.reading.contains_key(&msg.handle) {
            self.emit(FileEvent::Progress(Progress {
                handle: msg.handle,
                pct: msg.pct,
            }));
        }
    }
}

impl Message<FileChanged> for FileService {
    type Reply = ();
    async fn handle(
        &mut self,
        msg: FileChanged,
        _ctx: &mut Context<Self, Self::Reply>,
    ) -> Self::Reply {
        // work 线程轮询发现变更 —— 只带 path 不带内容（spec 字面）
        self.emit(FileEvent::FileChanged(msg));
    }
}

impl Message<ReadDone> for FileService {
    type Reply = ();
    async fn handle(
        &mut self,
        msg: ReadDone,
        _ctx: &mut Context<Self, Self::Reply>,
    ) -> Self::Reply {
        self.on_read_done(msg);
    }
}

// ---------------- 起动面 ----------------

/// 直起（唯一起动面，asset `spawn_service` 同款）：有界信箱 +
/// 裸 run（无 supervision 链）；crash 只上报不拉起（`on_crash` 回调）。
pub fn spawn_service(
    handle: &app_core::tokio::runtime::Handle,
    on_crash: impl FnOnce() + Send + 'static,
) -> Result<ActorRef<FileService>, String> {
    let pair = mailbox::bounded::<FileService>(SERVICE_MAILBOX_BOUND);
    let prepared = PreparedActor::new(pair);
    let actor_ref = prepared.actor_ref().clone();
    let actor = FileService::with_self(actor_ref.clone());
    handle.spawn(async move {
        let outcome = match prepared.run(actor).await {
            Ok((_, app_core::kameo::error::ActorStopReason::Panicked(err))) => Some(err),
            Err(err) if err.is_panic() => Some(err),
            _ => None, // 正常停 / 运行时取消 —— 零动作
        };
        if let Some(err) = outcome {
            let detail = err
                .with_str(str::to_string)
                .unwrap_or_else(|| format!("actor stopped: {:?}", err.reason()));
            app_core::log::error!("file-subsystem actor 异常终止: {detail}");
            on_crash();
        }
    });
    Ok(actor_ref)
}

/// 测试直起（同款裸 prepare；调用方须在 tokio 上下文内）。
#[cfg(test)]
pub(crate) fn spawn_for_test(deadline: Duration) -> ActorRef<FileService> {
    let pair = mailbox::bounded::<FileService>(SERVICE_MAILBOX_BOUND);
    let prepared = PreparedActor::new(pair);
    let me = prepared.actor_ref().clone();
    let actor = FileService::with_self(me.clone()).with_fast_deadline(deadline);
    let _join = app_core::tokio::spawn(prepared.run(actor));
    me
}

/// 测试探针（task 1.5 数据主权自证）：问 actor 长期状态的调试面 ——
/// 断言「只有读/听标志，没有已交付内容」。
#[cfg(test)]
#[derive(Clone, Copy)]
pub(crate) struct StateProbe;

#[cfg(test)]
impl Message<StateProbe> for FileService {
    type Reply = Result<String, Infallible>;
    async fn handle(
        &mut self,
        _msg: StateProbe,
        _ctx: &mut Context<Self, Self::Reply>,
    ) -> Self::Reply {
        Ok(format!(
            "reading={:?} in_flight={:?} cancelled={:?} subscriber={} opens={}",
            self.reading,
            self.in_flight,
            self.cancelled,
            self.subscriber.is_some(),
            self.opens_seen
        ))
    }
}

#[cfg(test)]
mod tests;

/// `FileServicePort` 适配器（core 端口 trait ← kameo actor 句柄）。
#[derive(Clone)]
pub struct FileServiceAdapter(pub ActorRef<FileService>);

impl app_core::contract::file::FileServicePort for FileServiceAdapter {
    fn open(
        &self,
        path: std::path::PathBuf,
    ) -> app_core::contract::PortFuture<app_core::contract::file::OpenReply> {
        let svc = self.0.clone();
        Box::pin(async move {
            match svc.ask(Open { path }).await {
                Ok(reply) => reply,
                Err(err) => app_core::contract::file::OpenReply::Failed {
                    reason: format!("file service ask failed: {err}"),
                },
            }
        })
    }
    fn cancel(&self, handle: app_core::contract::file::ReadHandle) -> bool {
        self.0.tell(Cancel { handle }).try_send().is_ok()
    }
    fn watch(&self, subscriber: std::sync::Arc<dyn app_core::contract::file::FileEvents>) -> bool {
        self.0.tell(Watch { subscriber }).try_send().is_ok()
    }
    fn unwatch(&self, path: std::path::PathBuf) -> bool {
        self.0.tell(Unwatch { path }).try_send().is_ok()
    }
}
