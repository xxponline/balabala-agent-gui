//! `AssetService`：右槽资产域的 **app_core::kameo actor**（change asset-app_core::kameo-actor-pilot,
//! design D7）。
//!
//! 状态单份归属服务端：`registrations` = 已注册的项目 DTO（真值），
//! `view` = 三态视图（每次落地原子替换）。GUI 侧只持**镜像**（经
//! `TreeChanged` tell 推达 VM actor），渲染时读版本化快照。
//!
//! ## actor 通路形态（试点模板, design D5/D7）
//!
//! - **写只在自身信箱顺序执行流**（app_core::kameo actor = 单写者逻辑执行流，无锁）；
//! - 入站 = typed 消息（`AssetRegistration`/`RefreshReq`/`ActionInvoke`/
//!   `GetState` ask；`WatchReq` tell；`EnumerationDone` 自投）；
//! - 出站 = ask 回执（future 直答，**corr 台账对本域退役**）+ `TreeChanged`
//!   tell（订阅者经 [`crate::contract::VmHandle`] 推口）；
//! - **有界信箱 fail-fast**（design D4）：入口/自投一律 try-send，满即失败、
//!   不背压等待；唯一例外是自投回环（枚举结果）——它是落地事实：短延时
//!   重投，终失败点名落日志（不留暗账, D9）。
//!
//! ## 单 worker 纪律（不变）
//!
//! handler **只做同步簿记**；枚举体经 `app_core::tokio::spawn` 送入 runtime，并在其中
//! 用 `app_core::tokio::task::spawn_blocking` 把同步 fs 挪到阻塞池 —— 否则 actor 的执行
//! 流会被 `std::fs::read_dir` 独占（spec: Enumeration does not delay other
//! services）。结果经 `EnumerationDone` tell **回投自己**，在 handler 里落地。
//!
//! ## 监督分工（design D3/D11）
//!
//! [`asset_subsystem_factory`] 产出**生命周期适配壳**：装载期把真实 actor 交
//! 宿主 runtime **裸 spawn**（无链接/无 supervision 链 ⇒ app_core::kameo 自动 restart
//! 结构上不存在）；handler panic 被 app_core::kameo 收敛为 `ActorStopReason::Panicked`
//! —— 适配壳据此在 driver 任务内显式 panic，走既有 monitor 的 JoinErr 上报
//! （`available → error`，**只上报不拉起**，D7 语义逐字保留）。生命周期状态
//! 机与 `StateChange` 事件仍走既有通路（design D11）。

use std::path::PathBuf;
use std::sync::Arc;
use std::time::Duration;

use crate::contract::{
    ActionInvoke, AssetRegistration, AssetState, AskReply, EnumerationDone, GetState, OpError,
    AssetEvents, AssetServicePort, OpResult, RefreshReq, TreeChanged, TreeSnapshot, WatchReq,
};
#[cfg(any(test, feature = "crash-probe"))]
use crate::contract::CrashProbe;
use crate::service::enumerate::EnumeratorOwner;
use app_core::kameo::actor::{Actor, ActorRef, PreparedActor};
use app_core::kameo::error::{ActorStopReason, Infallible};
use app_core::kameo::mailbox;
use app_core::kameo::message::{Context, Message};

/// 资产枚举引擎（service 块专属：扫盘与过滤是服务侧职责, 面板不触）。
pub mod enumerate;
/// `FileFilter` 与实现（service 块专属）。
pub mod filter;

/// 自投回环满载时的重试延时（远小于被废除的 50ms 泵相位；仅故障注入
/// 路径能走到 —— 信箱 64 深，回环消息每轮枚举至多一条在途）。
const SELF_RETRY_DELAY: Duration = Duration::from_millis(5);

/// actor 信箱容量（design D4：容量即失败边界 —— 满即 fail-fast, 不背压）。
pub const SERVICE_MAILBOX_BOUND: usize = 64;

/// 资产域服务 actor（信箱顺序执行流 = 唯一写者；同步簿记 + 同步回执）。
pub struct AssetService {
    /// 已绑定工作区 — `None` = 注册从未到达（`NoWorkspace` 归因依据）。
    ws_dir: Option<PathBuf>,
    /// 注册集（真值；GUI 经 DTO 提供，服务不认识 `Project`）。
    registrations: Vec<crate::contract::ProjectRegistration>,
    /// 三态视图（原 design D5：原子落地，不流式）。
    view: AssetState,
    /// 视图代数：**失效入口**（register/refresh）与**每次落地**各 +1 —
    /// 快照读者以相等比对做 O(1) 失效检测（spec: O(1) when nothing changed）。
    generation: u64,
    /// 视图变更订阅者（watch 握手记录的推口；单订阅者，对齐
    /// solution/agent 的一次性握手语义）。
    subscriber: Option<Arc<dyn AssetEvents>>,
    /// 在途枚举的代数令牌：被 supersede 的结果回投时 `seq != enum_seq`
    /// ⇒ 丢弃（刷新/重注册 supersede 在途，spec: In-flight enumeration）。
    enum_seq: u64,
    /// 上次注册的结构签名 —— 输入未变则不清场、不重枚举、**不发布**
    /// （spec: Published view reaches subscribers … no view message is
    /// published when inputs have not changed）。
    last_sig: Option<RegSig>,
    /// 自身强引用（枚举结果 fail-fast 回投自己信箱用）。缺位 = 无 runtime
    /// 的纯核驱动（状态机测试）：`spawn_enumeration` 只起计数、不起任务 —
    /// 旧 testkit `dropped_tasks` 观测面的等价替身。
    self_ref: Option<ActorRef<Self>>,
    /// 观测计数：枚举起动次数（纯核模式下唯一可见的"交接后台"证据）。
    #[cfg(test)]
    pub(crate) enum_spawned: usize,
    /// 测试门闩（task 1.1）。
    #[cfg(test)]
    pub(crate) gate_rx: Option<app_core::tokio::sync::oneshot::Receiver<()>>,
}

/// 注册集的结构签名（可比较）。
///
/// 过滤集本身**不进签名**：它是 `(is_git, root 内容)` 的函数，而
/// `.gitignore` 变化走显式 ⟳（refresh 不跳过），因此结构未变时跳过是
/// 安全的（spec: Refresh re-reads filter rules）。
type RegSig = Vec<(String, PathBuf, bool, Vec<(String, PathBuf)>)>;

fn signature(regs: &[crate::contract::ProjectRegistration]) -> RegSig {
    fn mods(m: &[crate::contract::ModuleRegistration]) -> Vec<(String, PathBuf)> {
        m.iter()
            .flat_map(|x| {
                std::iter::once((x.name.clone(), x.root.clone())).chain(mods(&x.children))
            })
            .collect()
    }
    regs.iter()
        .map(|p| {
            (
                p.name.clone(),
                p.root.clone(),
                p.is_git,
                mods(&p.modules),
            )
        })
        .collect()
}

impl AssetService {
    pub fn new() -> Self {
        Self {
            ws_dir: None,
            registrations: Vec::new(),
            view: AssetState::Empty,
            generation: 0,
            subscriber: None,
            enum_seq: 0,
            last_sig: None,
            self_ref: None,
            #[cfg(test)]
            enum_spawned: 0,
            #[cfg(test)]
            gate_rx: None,
        }
    }

    /// 纯核测试驱动口：注入自身引用（枚举将真实起 `app_core::tokio::spawn` —— 调用
    /// 方须处于 app_core::tokio 上下文）。
    #[cfg(test)]
    pub(crate) fn with_self_ref(mut self, me: ActorRef<Self>) -> Self {
        self.self_ref = Some(me);
        self
    }

    /// 测试装配口：以真实自身引用起服务（spawn_actor 用 —— 字段私有,
    /// 跨模块构造走本口）。
    #[cfg(test)]
    pub(crate) fn with_bound_self(me: ActorRef<Self>, base: AssetService) -> Self {
        AssetService {
            self_ref: Some(me),
            ..base
        }
    }

    /// 测试门闩注入（task 1.1 fail-fast 用例; 仅本 crate 测试——
    /// vm-bridge 的门闩版经 `spawn_bridged_gated` 直构字段, 不走此口）。
    #[cfg(test)]
    pub(crate) fn with_gate(mut self, rx: app_core::tokio::sync::oneshot::Receiver<()>) -> Self {
        self.gate_rx = Some(rx);
        self
    }

    /// 测试直注订阅者（跳过握手消息，纯核/单链路用例用）。
    #[cfg(test)]
    #[allow(dead_code)]
    pub(crate) fn set_subscriber(&mut self, vm: Arc<dyn AssetEvents>) {
        self.subscriber = Some(vm);
    }

    /// 测试观测：枚举起动次数。
    #[cfg(test)]
    #[allow(dead_code)]
    pub(crate) fn enum_spawned(&self) -> usize {
        self.enum_spawned
    }

    /// 当前快照（回执与事件共用）。
    pub fn snapshot(&self) -> TreeSnapshot {
        TreeSnapshot {
            state: self.view.clone(),
            generation: self.generation,
        }
    }

    // ---------- 出站 ----------

    /// 视图变更事件（推订阅者；事件自带快照；**无订阅者不发** —— spec
    /// 发布语义的字面兑现；typed 直投, 零信封）。
    pub(crate) fn emit(&self, snap: TreeSnapshot) {
        if let Some(sub) = &self.subscriber {
            sub.push_tree(TreeChanged(snap));
        }
    }

    /// 失效 +1（不改视图内容）—— register/refresh 入口用。
    pub(crate) fn invalidate(&mut self) {
        self.generation += 1;
    }

    // ---------- 状态机（语义逐字保留） ----------

    /// 全量注册（workspace 打开 / 切换 / 注册集变化）。
    ///
    /// - 先清场到 `Empty` 再起枚举（spec: 切换不闪旧树 / no stale rows）
    /// - 零注册 → 停在 `Empty` 且**不跑枚举**（spec: zero-project … no
    ///   enumeration runs）
    pub(crate) fn on_register(&mut self, req: AssetRegistration) -> OpResult {
        // ---- 输入未变 → 什么都不做（不清场、不重枚举、不发布）----
        // spec: Published view reaches subscribers —— 输入没变时不得推消息。
        let sig = signature(&req.projects);
        if self.ws_dir.as_deref() == Some(req.workspace_dir.as_path())
            && self.last_sig.as_ref() == Some(&sig)
        {
            return Ok(self.snapshot());
        }
        self.ws_dir = Some(req.workspace_dir);
        self.registrations = req.projects;
        self.last_sig = Some(sig);
        self.invalidate();
        self.view = AssetState::Empty;

        if self.registrations.is_empty() {
            let snap = self.snapshot();
            self.emit(snap.clone());
            return Ok(snap);
        }
        self.spawn_enumeration();
        let snap = self.snapshot();
        self.emit(snap.clone());
        Ok(snap)
    }

    /// 显式刷新（⟳）：重读 filter 源 + **supersede 在途**（spec: Explicit
    /// refresh still restarts）。从未注册 ⇒ 结构化 `NoWorkspace`。
    pub(crate) fn on_refresh(&mut self) -> OpResult {
        if self.ws_dir.is_none() {
            return Err(OpError::NoWorkspace);
        }
        self.invalidate();
        if self.registrations.is_empty() {
            self.view = AssetState::Empty;
            let snap = self.snapshot();
            self.emit(snap.clone());
            return Ok(snap);
        }
        self.spawn_enumeration();
        let snap = self.snapshot();
        self.emit(snap.clone());
        Ok(snap)
    }

    /// 节点动作写入口单点（`ActionInvoke`）。
    ///
    /// asset 侧两个动作（复制路径 / 在 Finder 显示）均标
    /// `ExecutedBy::View` ⇒ **服务收到的只能是将来新增的服务侧动作**；
    /// 当前收到一律按「未声明」立即回执 `UnknownAction`（对齐 solution
    /// 侧实施期定案 C —— reject 式沉默只会让调用方等超时）。
    pub(crate) fn on_action(&mut self, req: &ActionInvoke) -> OpResult {
        if self.ws_dir.is_none() {
            return Err(OpError::NoWorkspace);
        }
        Err(OpError::UnknownAction(req.action_id.clone()))
    }

    /// 订阅握手（原 `asset.watch`）：**只记推口，不即时推**（旧行为逐字
    /// —— 首帧镜像由随后的 register 回执/落地到达；bootstrap 侧另有
    /// "订阅时序补给"兜底）。
    pub(crate) fn on_watch(&mut self, vm: Arc<dyn AssetEvents>) {
        self.subscriber = Some(vm);
        self.emit(self.snapshot());
    }

    /// 枚举完成回投（`spawn_blocking` 内跑完 → tell 自己）。
    ///
    /// `seq` 不匹配 = 本次已被刷新/重注册 supersede ⇒ **丢弃**，旧结果
    /// 不得覆盖新视图。
    pub(crate) fn on_enum_done(&mut self, done: EnumerationDone) {
        if done.seq != self.enum_seq {
            return; // superseded — 静默丢弃
        }
        self.view = match &done.result {
            Ok(nodes) => AssetState::Forest { nodes: nodes.clone() },
            Err(msg) => AssetState::Degraded {
                message: msg.clone(),
            },
        };
        self.generation += 1; // 落地 +1
        let snap = self.snapshot();
        self.emit(snap);
    }

    // ---------- 枚举 ----------

    /// 起一次枚举：**supersede 在途**（seq 令牌），结果异步回投自己信箱。
    ///
    /// handler 在此即返回 —— 阻塞 fs 全部落在 `spawn_blocking`
    /// （design D4 修订），actor 执行流只跑簿记。`self_ref` 缺位 = 无
    /// runtime 的纯核驱动：只起计数、不起任务（旧 `dropped_tasks` 语义）。
    pub(crate) fn spawn_enumeration(&mut self) {
        if self.registrations.is_empty() {
            return;
        }
        self.enum_seq += 1; // 旧在途的结果届时 seq 不匹配 → 丢弃
        let seq = self.enum_seq;
        let Some(me) = self.self_ref.clone() else {
            #[cfg(test)]
            {
                self.enum_spawned += 1;
            }
            return;
        };
        let regs = self.registrations.clone();
        // 枚举 wrapper 任务跑在宿主 runtime（工厂已 enter；actor handler 的
        // poll 也在该 runtime 内 —— app_core::tokio::spawn 合法）。
        app_core::tokio::spawn(async move {
            let done = match run_enumeration(regs).await {
                Ok((result, fs_thread)) => EnumerationDone {
                    seq,
                    result,
                    fs_thread: Some(fs_thread),
                },
                Err(join) => EnumerationDone {
                    seq,
                    result: Err(format!("enumeration task failed: {join}")),
                    fs_thread: None,
                },
            };
            // 回投 = 对自己的 typed tell（fail-fast 入口, design D4）。
            // 满载 ≠ 丢弃：这是落地事实 —— 短延时重投, 终失败点名落日志。
            let mut pending = Some(done);
            while let Some(msg) = pending.take() {
                match me.tell(msg).try_send() {
                    Ok(()) => break,
                    Err(e) => {
                        let msg = e
                            .msg()
                            .expect("MailboxFull carries the message back");
                        if me.is_alive() {
                            app_core::log::warn!("asset enum_done mailbox full; retry in {SELF_RETRY_DELAY:?}");
                            app_core::tokio::time::sleep(SELF_RETRY_DELAY).await;
                            pending = Some(msg);
                        } else {
                            // actor 已停（disable/重建间隙）：旧事实随实例消亡,
                            // 重装载后由 register 重取 —— 留痕, 不静默。
                            app_core::log::error!("asset enum_done dropped: service actor stopped");
                        }
                    }
                }
            }
        });
    }
}

/// 枚举体（阻塞池内执行；`offload_tests` 直接复用本函数断言线程归属）。
pub(crate) async fn run_enumeration(
    regs: Vec<crate::contract::ProjectRegistration>,
) -> Result<
    (
        Result<Vec<crate::contract::AssetNode>, String>,
        std::thread::ThreadId,
    ),
    app_core::tokio::task::JoinError,
> {
    // 同步 fs 必须走阻塞池：actor 的执行流不得被 std::fs 独占
    // （spec: Enumeration does not delay other services）。
    app_core::tokio::task::spawn_blocking(move || {
        // 同步 fs 全部落在本线程（阻塞池）—— 随回投带回线程 id，供观测
        // 断言它 ≠ actor 执行流 (design D4 / task 2.2)。
        let fs_thread = std::thread::current().id();
        let mut nodes = Vec::with_capacity(regs.len());
        let mut err = None;
        for reg in regs {
            match reg.enumerator().enumerate() {
                Ok(n) => nodes.push(n),
                Err(e) => {
                    err = Some(e);
                    break;
                }
            }
        }
        let result = match err {
            Some(e) => Err(e),
            None => Ok(nodes),
        };
        (result, fs_thread)
    })
    .await
}

impl Default for AssetService {
    fn default() -> Self {
        Self::new()
    }
}

impl Actor for AssetService {
    type Args = Self;
    type Error = Infallible;

    // 无外部依赖要拉起; 裸 on_start 直通 (无 supervision 链, D3)
    async fn on_start(args: Self::Args, _: ActorRef<Self>) -> Result<Self, Self::Error> {
        Ok(args)
    }
}

// ---------- typed 消息处理（ask = future 直答；无 corr 台账） ----------

impl Message<AssetRegistration> for AssetService {
    type Reply = AskReply;
    async fn handle(
        &mut self,
        msg: AssetRegistration,
        _ctx: &mut Context<Self, Self::Reply>,
    ) -> Self::Reply {
        self.on_register(msg)
    }
}

impl Message<RefreshReq> for AssetService {
    type Reply = AskReply;
    async fn handle(
        &mut self,
        _msg: RefreshReq,
        _ctx: &mut Context<Self, Self::Reply>,
    ) -> Self::Reply {
        self.on_refresh()
    }
}

impl Message<GetState> for AssetService {
    // app_core::kameo 0.22: 非 `Result` 载荷需要 `Reply` 显式实现 —— 统一走
    // `Result<_, Infallible>` 形状 (ask future 直答, 无 corr 台账)。
    type Reply = Result<TreeSnapshot, Infallible>;
    async fn handle(
        &mut self,
        _msg: GetState,
        _ctx: &mut Context<Self, Self::Reply>,
    ) -> Self::Reply {
        Ok(self.snapshot())
    }
}

impl Message<ActionInvoke> for AssetService {
    type Reply = AskReply;
    async fn handle(
        &mut self,
        msg: ActionInvoke,
        _ctx: &mut Context<Self, Self::Reply>,
    ) -> Self::Reply {
        self.on_action(&msg)
    }
}

impl Message<WatchReq> for AssetService {
    type Reply = ();
    async fn handle(
        &mut self,
        msg: WatchReq,
        _ctx: &mut Context<Self, Self::Reply>,
    ) -> Self::Reply {
        self.on_watch(msg.vm);
    }
}

impl Message<EnumerationDone> for AssetService {
    type Reply = ();
    async fn handle(
        &mut self,
        msg: EnumerationDone,
        _ctx: &mut Context<Self, Self::Reply>,
    ) -> Self::Reply {
        self.on_enum_done(msg);
    }
}

/// 崩溃注入钉（task 1.2 / D3）：panic 被 app_core::kameo 收敛为
/// `ActorStopReason::Panicked` → 适配壳重放为 driver panic → 既有 monitor
/// 的 JoinErr 上报 supervisor（唯一恢复权威；无自动重启）。
/// 测试门闩（task 1.1）：`Gate` handler park 在此直到发送端 drop。
/// service/vm 两侧测试共用（同 crate）。
#[cfg(test)]
#[derive(Clone)]
pub(crate) struct Gate;

#[cfg(test)]
impl Message<Gate> for AssetService {
    type Reply = ();
    async fn handle(
        &mut self,
        _msg: Gate,
        _ctx: &mut Context<Self, Self::Reply>,
    ) -> Self::Reply {
        if let Some(rx) = self.gate_rx.take() {
            let _ = rx.await; // park 住执行流, 制造真实积压
        }
    }
}

/// 信箱灌满钉（task 1.1）：无副作用 tell, 只占容量。
#[cfg(test)]
#[derive(Clone)]
#[allow(dead_code)]
pub(crate) struct Fill(pub u32);

#[cfg(test)]
impl Message<Fill> for AssetService {
    type Reply = ();
    async fn handle(
        &mut self,
        _msg: Fill,
        _ctx: &mut Context<Self, Self::Reply>,
    ) -> Self::Reply {
    }
}


/// 测试缝（`vm-bridge` feature）：把裸起的 service actor
/// 绑到任意实例 id —— VM 集成用例专用, 生产边零表面。
#[cfg(test)]
impl AssetService {
    /// 裸起一个已接线自身引用的服务 actor（有界信箱, 工厂同款）。
    #[cfg(test)]
    pub(crate) fn spawn_bridged() -> ActorRef<Self> {
        let pair = mailbox::bounded::<AssetService>(SERVICE_MAILBOX_BOUND);
        let prepared = PreparedActor::new(pair);
        let me = prepared.actor_ref().clone();
        let svc = AssetService {
            self_ref: Some(me.clone()),
            ..AssetService::new()
        };
        // 需 ambient app_core::tokio 上下文（调用方 runtime 内; 用途即测试）
        let _join = prepared.spawn(svc);
        me
    }

    /// 门闩版直注：首条 `Gate` 后停摆（发送端交调用方）—— VM 侧 ask
    /// 超时用例的确定性挂起源。
    #[cfg(test)]
    pub(crate) fn spawn_bridged_gated() -> (ActorRef<Self>, app_core::tokio::sync::oneshot::Sender<()>) {
        let (tx, rx) = app_core::tokio::sync::oneshot::channel();
        let pair = mailbox::bounded::<AssetService>(SERVICE_MAILBOX_BOUND);
        let prepared = PreparedActor::new(pair);
        let me = prepared.actor_ref().clone();
        let svc = AssetService {
            self_ref: Some(me.clone()),
            gate_rx: Some(rx),
            ..AssetService::new()
        };
        let _join = prepared.spawn(svc);
        (me, tx)
    }
}


/// 崩溃注入钉（task 1.2 / D3）：panic 被 app_core::kameo 收敛为
/// `ActorStopReason::Panicked` → 适配壳重放为任务 panic → 既有 monitor 的
/// JoinErr 上报 supervisor（唯一恢复权威；无自动重启）。
/// 仅测试或 `crash-probe` feature 编译 —— 正常边零生产表面。
#[cfg(any(test, feature = "crash-probe"))]
impl Message<CrashProbe> for AssetService {
    type Reply = ();
    async fn handle(
        &mut self,
        _msg: CrashProbe,
        _ctx: &mut Context<Self, Self::Reply>,
    ) -> Self::Reply {
        panic!("asset actor crash injection (task 1.2)");
    }
}

// ---------- 生命周期适配壳（design D11：装载/状态机/事件照旧） ----------





/// 直起（change `retire-router-vml` design D2）：唯一起动面。
///
/// - 有界信箱 `PreparedActor` + 裸 `handle.spawn`（无 supervision 链 ⇒
///   自动 restart 结构上不存在 —— 与工厂同款纪律, D3）；
/// - **crash 监视随 spawn 走**：`Panicked`/任务级 panic → `app_core::log::error`
///   留痕 + `on_crash()` 回调（登记件落 `error` —— **只上报不拉起**, D4）；
///   正常停止（kill/stop）与运行时取消（关窗）零动作；
/// - 装载期句柄登记（SPAWNED / `messaging.attach_actor`）随装配换代退役
///   （D5）—— 调用方（bootstrap）直持返回的 `ActorRef` 注入 VM。
pub fn spawn_service(
    handle: &app_core::tokio::runtime::Handle,
    on_crash: impl FnOnce() + Send + 'static,
) -> Result<ActorRef<AssetService>, String> {
    let pair = mailbox::bounded::<AssetService>(SERVICE_MAILBOX_BOUND);
    let prepared = PreparedActor::new(pair);
    let actor_ref = prepared.actor_ref().clone();
    let actor = AssetService {
        self_ref: Some(actor_ref.clone()),
        ..AssetService::new()
    };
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
            app_core::log::error!("asset actor 异常终止: {detail}"); // 日志留痕 (spec: Crash)
            on_crash(); // 登记件落 error —— 只上报不拉起 (D4)
        }
    });
    Ok(actor_ref)
}



#[cfg(test)]
mod actor_tests;
#[cfg(test)]
mod offload_tests;
#[cfg(test)]
mod tests;

/// `AssetServicePort` 适配器（core 端口 trait ← app_core::kameo actor 句柄）。
#[derive(Clone)]
pub struct AssetServiceAdapter(pub ActorRef<AssetService>);

impl app_core::contract::asset::AssetServicePort for AssetServiceAdapter {
    fn register(&self, reg: AssetRegistration) -> app_core::contract::PortFuture<app_core::contract::asset::OpResult> {
        let svc = self.0.clone();
        Box::pin(async move {
            match svc.ask(reg).await {
                Ok(snap) => Ok(snap),
                Err(err) => Err(app_core::contract::asset::OpError::EnumFailed(format!("ask failed: {err}"))),
            }
        })
    }
    fn refresh(&self) -> app_core::contract::PortFuture<app_core::contract::asset::OpResult> {
        let svc = self.0.clone();
        Box::pin(async move {
            match svc.ask(RefreshReq).await {
                Ok(snap) => Ok(snap),
                Err(err) => Err(app_core::contract::asset::OpError::EnumFailed(format!("ask failed: {err}"))),
            }
        })
    }
    fn action(&self, invoke: app_core::contract::asset::ActionInvoke) -> app_core::contract::PortFuture<app_core::contract::asset::OpResult> {
        let svc = self.0.clone();
        Box::pin(async move {
            match svc.ask(invoke).await {
                Ok(snap) => Ok(snap),
                Err(err) => Err(app_core::contract::asset::OpError::EnumFailed(format!("ask failed: {err}"))),
            }
        })
    }
}
