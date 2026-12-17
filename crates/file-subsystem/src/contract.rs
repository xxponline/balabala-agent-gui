//! 消息词汇（change detail-content-file-subsystem design D8）：file-subsystem
//! 与 detail-content 域之间**唯一的共享词汇** —— 五动词
//! `Open / Progress / Cancel / Watch / Unwatch` 与三态回执。
//!
//! 形态对齐 `asset_subsystem::contract`：
//! - 入站载荷（Open/Cancel/Watch/Unwatch）与回执（[`OpenReply`]）本模块；
//! - `Message<M>` 的实现落接收方 actor（[`crate::service`]）；
//! - 服务 → 订阅者走 [`PushPort`] 推口（依赖方向钉死：本 crate 不认识
//!   VM 类型，握手时由 VM 自备 `ActorRef` 实现）。

use std::path::PathBuf;
use std::sync::Arc;

use kameo::actor::ActorRef;

// ---------- 读句柄 ----------

/// 读句柄（每次受理的唯一身份；[`Cancel`] 的路由键）。
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct ReadHandle(pub u64);

// ---------- 动词载荷 ----------

/// **Open**（ask）：读一个文件。
///
/// 有效性校验（存在/权限/非文本）**并入本回执**，无独立校验动词
/// （design D8）。读成功后服务自动为该文件挂变更监听
/// （spec: Watching begins after a successful read）。
#[derive(Clone, Debug)]
pub struct Open {
    pub path: PathBuf,
}

/// **Cancel**（tell）：中止在途读并抑制其完成投递。
/// 未知或已完成句柄的取消是**幂等无害** no-op（spec 场景钉住）。
#[derive(Clone, Debug)]
pub struct Cancel {
    pub handle: ReadHandle,
}

/// **Watch**（tell）：订阅握手 —— 进度/完成/变更推送的**目的地**（单订阅
/// 者，对齐 asset `WatchReq` 形态）。per-file 监听随读成功自动安装，
/// 本消息不逐文件开听。
#[derive(Clone)]
pub struct Watch {
    pub subscriber: VmHandle,
}

/// **Unwatch**（tell）：文件级停听 —— 停该文件的变更通知，并取消其在途
/// 读（spec: Watching stops on demand）。未监听文件的 unwatch 幂等无害。
#[derive(Clone, Debug)]
pub struct Unwatch {
    pub path: PathBuf,
}

// ---------- 三态回执 ----------

/// **Open 三态回执**（design D6/D8）：校验并入回执，恰好三选一。
#[derive(Clone, Debug, PartialEq)]
pub enum OpenReply {
    /// 快读直返：内容 + 句柄（监听已随读成功挂上）。
    Ready {
        content: Arc<str>,
        handle: ReadHandle,
    },
    /// 慢读受理：句柄；后续 [`Progress`] 推送 + [`ReadComplete`] 完成推送。
    Pending {
        handle: ReadHandle,
    },
    /// 校验拒绝 / 读失败：点名原因（spec: Failed{reason}，绝不伪装空内容）。
    Failed {
        reason: String,
    },
}

// ---------- 推送词汇（服务 → 订阅者） ----------

/// 进度推送（仅 Pending 在途期间；`pct` 0-100）。
#[derive(Clone, Debug, PartialEq)]
pub struct Progress {
    pub handle: ReadHandle,
    pub pct: u8,
}

/// 变更推送（**只带 path 不带内容** —— spec: Notifications carry no
/// content）。
#[derive(Clone, Debug, PartialEq)]
pub struct FileChanged {
    pub path: PathBuf,
}

/// 完成推送（慢读路径专用：快读的完成在 [`OpenReply::Ready`] 里，
/// 同一结果不重复投递）。
#[derive(Clone, Debug, PartialEq)]
pub struct ReadComplete {
    pub handle: ReadHandle,
    pub path: PathBuf,
    /// `Ok` = 内容送达；`Err` = 读/校验失败点名。
    pub result: Result<Arc<str>, String>,
}

/// 订阅者收到的推送事件（进度/完成/变更共一口，VM 侧单 handler 分派）。
#[derive(Clone, Debug, PartialEq)]
pub enum FileEvent {
    Progress(Progress),
    ReadComplete(ReadComplete),
    FileChanged(FileChanged),
}

// ---------- 内部回投（work 线程 → actor） ----------

/// 进度回投（work 线程 → actor；actor 仅在该句柄仍在读时转发订阅者）。
#[derive(Clone, Debug, PartialEq)]
pub struct ReadProgress {
    pub handle: ReadHandle,
    pub pct: u8,
}

/// 慢读完成回投（快路径的完成由 Open ask 的 oneshot 直答，不走本消息）。
#[derive(Clone, Debug, PartialEq)]
pub struct ReadDone {
    pub handle: ReadHandle,
    pub path: PathBuf,
    pub result: Result<Arc<str>, String>,
}

// ---------- 推口（依赖方向钉死） ----------

/// 服务 → VM 的**推口抽象**：file-subsystem 不知道 VM actor 类型（服务不
/// 依赖域层，方向不可逆反），握手时由 VM 自备实现 —— 内部就是 VM 自持
/// 的 `ActorRef`，typed 消息直投。
///
/// fail-fast（design D4）：`push` **不得等待**信箱空位；满载由 VM 侧
/// 留痕处置，服务不背压。
pub trait PushPort: Send + Sync + 'static {
    fn push(&self, event: FileEvent);
}

/// 握手携带的推口句柄（类型擦除的 VM actor 引用）。
#[derive(Clone)]
pub struct VmHandle(pub Arc<dyn PushPort>);

/// 通用实现：VM actor 侧直接以 `ActorRef<Vm>` 包进来（Vm 实现
/// `Message<FileEvent, Reply = ()>` —— tell 语义，无回执）。
impl<Vm> PushPort for ActorRef<Vm>
where
    Vm: kameo::Actor + kameo::message::Message<FileEvent, Reply = ()> + Send + Sync + 'static,
{
    fn push(&self, event: FileEvent) {
        // fail-fast: try_send 满即弃（事件幂等/可由重载补齐, 不留背压）
        let _ = self.tell(event).try_send();
    }
}
