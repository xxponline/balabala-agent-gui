//! `AgentService`：进程内会话服务的 **kameo actor**（change
//! agent-sessions-kameo-migration D1/D3/D4/D5；状态机自旧 Envelope 驱动版
//! **原样搬壳**，注册表/名额/三态/配对逻辑零改）。
//!
//! ## actor 通路形态（workspace/asset 模板）
//! - 写只在自身信箱顺序执行流（单写者，无锁）；
//! - 入站 = typed 消息（[`Select`]/[`Create`]/[`Close`]/[`Attach`] ask；
//!   [`Watch`]/[`StatusTick`] tell）；
//! - 出站 = ask 回执（handler 返回 `ControlResult<_>`，嵌入式回执 ——
//!   corr 台账蒸发，D3）+ 投影经 [`PushCore`] 推口（arc-swap 快照 +
//!   注册即推冷启动，D5 出口）；
//! - 有界信箱 try-send fail-fast；状态轮询 25ms **typed 自投**（D4：
//!   自寻址信封 → 自消息，节奏常量与"变化才推"语义原样）。
//!
//! ## 监督分工（D11，workspace 同款）
//! [`agent_service_factory`] 产出生命周期适配壳：裸 spawn（无 supervision
//! 链 ⇒ 无自动 restart）；handler panic 被 kameo 收敛为 `Panicked` → 适配壳
//! 在 driver 任务内重放 panic → 既有 monitor JoinErr 上报 supervisor。

use crate::contract::{
    Attach, AttachOk, Close, CloseOk, ControlErr, ControlResult, Create, CreateOk, Select,
    SelectOk, SessionId, SessionInfo, SessionStatus, SessionView, StatusTick, Watch,
};
use crate::session::{SessionFactory, SessionHandle, SessionIo};
use arc_swap::ArcSwap;
use kameo::actor::{Actor, ActorRef, PreparedActor};
use kameo::error::{ActorStopReason, Infallible, SendError};
use kameo::mailbox;
use kameo::message::{Context, Message};
use service_core::{InstanceId, Service, ServiceCtx, ServiceFuture};
use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::Mutex;
use std::time::Duration;

/// 状态轮询拍距。**25ms** (三次回改, 长文滚动验收驱动): 补采窗 (48ms)
/// 关闭后的遗留帧原本要等 50ms 主 tick — 单次刻意滚动 (滚一下停一下)
/// 恰好落这档, 实测滚动 52-77ms 里最多 50ms 是在等相位; 减半到 25ms。
/// 成本: 每秒 40 次 µs 级空轮询 <0.1% CPU。
const STATUS_INTERVAL_MS: u64 = 25;

/// actor 信箱容量（design D4：容量即失败边界，对齐
/// `service_manager::INSTANCE_OUTLET_BOUND = 64`）。
pub const SERVICE_MAILBOX_BOUND: usize = 64;

/// 进程级丢帧累计 (task 3.1, design D8 通路 1): 出口满被拒的帧数。
/// 服务实例在 manager 内部构造, GUI 够不着实例 —— 计数挂进程全局,
/// 经 [`dropped_frames`] 只读暴露 (debug section 消费)。
static DROPPED_FRAMES: AtomicU64 = AtomicU64::new(0);

/// 读取进程级丢帧累计 (只读, 不重置)。
pub fn dropped_frames() -> u64 {
    DROPPED_FRAMES.load(Ordering::Relaxed)
}

/// 一次状态 tick 的产出：状态是否变化。
pub(crate) struct TickOutcome {
    /// 测试观测（生产 handler 忽略返回值 — 轮询只在状态变化时推投影）。
    #[allow(dead_code)]
    pub changed: bool,
}

// ---------- 投影出口（change agent-sessions-kameo-migration D5）----------

/// 投影推口：arc-swap 快照 + 推口表。
///
/// - **快照**：`SessionView` 全量 arc-swap 原子换（读者无锁）；
/// - **推口**：closure 表 —— shell 装配期注册（中立，不点名任何 VM 类型，
///   P1：各 VM 各自订源、不经第三方 VM 转手）；
/// - **注册即推当前快照**（冷启动零回程，旧 watch 首推语义逐字）。
pub struct PushCore {
    view: ArcSwap<SessionView>,
    sinks: Mutex<Vec<crate::contract::SessionsPush>>,
}

impl PushCore {
    fn new(view: SessionView) -> Self {
        Self {
            view: ArcSwap::from_pointee(view),
            sinks: Mutex::new(Vec::new()),
        }
    }

    /// 推送 = 换快照 + 逐口投递（全量快照，事件自带数据，D10 零回程）。
    fn publish(&self, view: SessionView) {
        self.view.store(Arc::new(view.clone()));
        let sinks = self.sinks.lock().expect("agent push sinks poisoned");
        for sink in sinks.iter() {
            sink(view.clone());
        }
    }

    /// 注册推口并推**当前现算快照**（锁内先登记再推 —— 与并发 publish
    /// 顺序化，不丢更新）。冷启动语义 = 旧 `watch` 首推全量快照（现算，
    /// 非缓存帧 —— 注册前未推过的插入也如实入首帧）。
    pub fn attach(&self, deliver: crate::contract::SessionsPush, current: SessionView) {
        let mut sinks = self.sinks.lock().expect("agent push sinks poisoned");
        sinks.push(Arc::clone(&deliver));
        self.view.store(Arc::new(current.clone()));
        deliver(current);
    }

    /// 当前快照（测试/诊断读面）。
    pub fn snapshot(&self) -> Arc<SessionView> {
        self.view.load_full()
    }
}

// ---------- actor ----------

/// 服务实例状态（信箱顺序执行流 = 唯一写者）。
pub struct AgentService {
    factory: SessionFactory,
    /// 注册表（信箱顺序访问；规模 = 会话数，线性足够）。
    sessions: Vec<SessionHandle>,
    next_id: u64,
    /// active 归服务唯一权威（design D4）。
    active: Option<SessionId>,
    /// per-project `pi-N` 名额计数（spec: N 每项目从 1 起、**永不复用**——
    /// 计数存服务侧，关闭不回退；创建失败也已消耗，与原 claim-then-spawn 一致）。
    counters: HashMap<PathBuf, u64>,
    /// attach 配对表（task 2.3, design D4）：表内存 Weak、强引用在 GUI
    /// 映射表（S2 RAII）；陈旧判定 attach 时惰性 upgrade（S1）。
    attachments: crate::pairing::PairingTable,
    /// 投影出口（D5）。
    push: Arc<PushCore>,
}

impl AgentService {
    /// 以给定会话工厂构造（actor `on_start` 与测试直构共用；不带 ctx ——
    /// 旧 `ServiceCtx` 出站面随 Envelope 通路退役）。
    pub fn with_session_factory(factory: SessionFactory) -> Self {
        Self {
            factory,
            sessions: Vec::new(),
            next_id: 0,
            active: None,
            counters: HashMap::new(),
            attachments: crate::pairing::PairingTable::new(),
            push: Arc::new(PushCore::new(empty_view())),
        }
    }

    /// 投影出口（测试注册记录器 / 诊断快照读面）。
    pub fn push(&self) -> Arc<PushCore> {
        Arc::clone(&self.push)
    }

    // ---------- 注册表 ----------

    /// 登记新会话（`create` 的底层；测试直插用）。
    fn insert_session(&mut self, name: String, root: PathBuf, io: Box<dyn SessionIo>) -> SessionId {
        self.next_id += 1;
        let id = SessionId(self.next_id);
        // 状态唯一来源 = liveness (design D6): 新会话按三原子位推导
        // (正常 spawn 后 = Starting；探活前已死则直接 Exited)。
        let status = io.liveness().derive();
        self.sessions.push(SessionHandle {
            id,
            name,
            root,
            status,
            io,
        });
        id
    }

    /// 指定会话的状态（测试/投影断言）。
    pub fn session_status(&self, id: SessionId) -> Option<SessionStatus> {
        self.sessions.iter().find(|h| h.id == id).map(|h| h.status)
    }

    /// 当前 active（D4 唯一权威）。
    pub fn active(&self) -> Option<SessionId> {
        self.active
    }

    /// 全量快照（推口载荷 / 测试断言）。
    pub fn session_view(&self) -> SessionView {
        SessionView {
            sessions: self
                .sessions
                .iter()
                .map(|h| SessionInfo {
                    id: h.id,
                    name: h.name.clone(),
                    project_root: h.root.clone(),
                    status: h.status,
                })
                .collect::<Vec<_>>()
                .into(),
            active: self.active,
        }
    }

    // ---------- 三态状态观测 ----------

    /// 一次状态 tick：各会话读 `liveness().derive()`（task 2.6, design D6
    /// 徽章换源）——`Starting` 未见事件 → `Running` 已见事件 → `Exited`
    /// 已关闭或进程终止；变化即推投影。embed group4：字节/帧通路已删，
    /// 本 tick 纯状态。
    pub(crate) fn tick(&mut self) -> TickOutcome {
        let mut changed = false;
        for h in &mut self.sessions {
            let new_status = h.io.liveness().derive();
            if new_status != h.status {
                h.status = new_status;
                changed = true;
            }
        }
        // 状态变化 → 推投影 (task 2.5)
        if changed {
            self.publish();
        }
        TickOutcome { changed }
    }

    /// 推全量快照（注册表/状态/active 任何变化的唯一出口）。
    fn publish(&self) {
        let view = self.session_view();
        self.push.publish(view);
    }

    // ---------- 控制核心（同步；typed handler 与测试共用同一份判决） ----------

    /// `select`：id 存在 → active 归属（D4 唯一权威）；未知 id → Err。
    fn core_select(&mut self, id: SessionId) -> ControlResult<SelectOk> {
        if self.sessions.iter().any(|h| h.id == id) {
            let changed = self.active != Some(id);
            self.active = Some(id);
            if changed {
                self.publish(); // active 变化 → 投影 (task 2.5)
            }
            Ok(SelectOk)
        } else {
            Err(ControlErr(format!("no such session: {}", id.0)))
        }
    }

    /// `create`：名额计数 → 工厂产会话 → 登记 + 置 active；工厂 Err →
    /// 无新行、无投影、Err 回执（spec delta 场景 3）。
    fn core_create(&mut self, root: PathBuf) -> ControlResult<CreateOk> {
        let n = self.counters.entry(root.clone()).or_insert(0);
        *n += 1;
        // 显示名 = `<project>/pi-N` (project name = root 末段 — spec:
        // Project session creation: 行显示 `foo/pi-1`)
        let proj = root
            .file_name()
            .map(|s| s.to_string_lossy().into_owned())
            .filter(|s| !s.is_empty())
            .unwrap_or_else(|| "/".to_string());
        let name = format!("{proj}/pi-{n}");
        match (self.factory)(name.clone(), root.clone()) {
            Ok(io) => {
                let id = self.insert_session(name, root, io);
                self.active = Some(id); // spec: 新建即 active
                self.publish(); // 注册表 + active 变化 (task 2.5)
                Ok(CreateOk(id))
            }
            Err(e) => Err(ControlErr(e)),
        }
    }

    /// `close`：配对表清理 + 关 io + 移除；关的是 active → 退位剩余最后
    /// 一个/无则 None（spec: Manual session close —— 立即杀 pi、清单行消
    /// 失、active 退位；task 2.7 链序不变：close → 配对表清理 →
    /// `io.shutdown()` 杀 pi → 投影推送 → GUI 按快照差量丢组件实体）。
    /// 未知/重复 id → 幂等 Err。
    fn core_close(&mut self, id: SessionId) -> ControlResult<CloseOk> {
        let Some(idx) = self.sessions.iter().position(|h| h.id == id) else {
            return Err(ControlErr(format!("no such session: {}", id.0)));
        };
        let mut handle = self.sessions.remove(idx);
        // 配对表清理 (task 2.7 链第 2 环): 会话 id 消失即摘 sink 身份条目 —
        // 防陈旧条目积压 (GUI 侧强引用随快照差量脱落 = actor 自停, S2)。
        self.attachments.remove(id);
        handle.io.shutdown();
        if self.active == Some(id) {
            self.active = self.sessions.last().map(|h| h.id);
        }
        self.publish(); // 注册表 (+ active退位) 变化 (task 2.5)
        Ok(CloseOk)
    }

    /// `attach`（task 2.3, design D4）：配对登记 + 回执三件。
    /// - 会话不存在 → `no such session`；会话不可 attach（桩/未接 rpc，
    ///   `attach_handles = None`）→ 显式 Err——两条 Err 路径**不动配对表**；
    /// - 表：首挂/陈旧替换 → `Ok(AttachOk)`（全 Clone）；活配对 →
    ///   拒绝并点名占用者 actor id（S1 惰性 upgrade 判活）。
    ///
    /// 顺序：先取三件后登记——取不到不污染表（pairing_tests 钉三路径）。
    fn core_attach(&mut self, req: crate::contract::AttachReq) -> ControlResult<AttachOk> {
        let exists = self.sessions.iter().any(|h| h.id == req.id);
        let Some(handles) = self
            .sessions
            .iter()
            .find(|h| h.id == req.id)
            .and_then(|h| h.io.attach_handles())
        else {
            let msg = if exists {
                format!("session {} not attachable (rpc handles absent)", req.id.0)
            } else {
                format!("no such session: {}", req.id.0)
            };
            return Err(ControlErr(msg));
        };
        if let Err(crate::pairing::AttachConflict::Occupied(who)) =
            self.attachments.register(req.id, &req.sink)
        {
            return Err(ControlErr(format!(
                "session {} already attached (sink {who})",
                req.id.0
            )));
        }
        Ok(handles)
    }
}

/// 空投影（推口首版快照 —— 读者 spawn 即可读，不等第一帧）。
fn empty_view() -> SessionView {
    SessionView {
        sessions: std::sync::Arc::from([]),
        active: None,
    }
}

/// 默认工厂：会话 spawn 尚未接线（生产工厂由 `agent_service_factory_with`
/// 注入 —— service_layer 的 `gui_agent_factory` 同款接缝）。
fn default_factory() -> SessionFactory {
    Arc::new(|_, _| Err("agent: session spawn 未接线 (change task 3.2)".into()))
}

impl Actor for AgentService {
    type Args = SessionFactory;
    type Error = Infallible;

    async fn on_start(factory: SessionFactory, me: ActorRef<Self>) -> Result<Self, Self::Error> {
        let svc = Self::with_session_factory(factory);
        // 状态轮询：25ms **typed 自投**（D4 —— 自寻址信封 → 自消息；
        // 首拍跳过与旧 start() 同：此刻尚未转 available，自投会被拒）。
        // 轮询面：进程存活位由上游事件泵线程置/清 —— 无轮询则后台退出
        // 不被观察（spec: Subprocess exits on its own → badge becomes exited）。
        let ticker = me.clone();
        tokio::spawn(async move {
            let mut interval =
                tokio::time::interval(Duration::from_millis(STATUS_INTERVAL_MS));
            interval.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Delay);
            interval.tick().await; // 跳过立即首 tick
            loop {
                interval.tick().await;
                match ticker.tell(StatusTick).try_send() {
                    Ok(()) => {}
                    // 瞬时出口满: 不杀循环, 下拍再试 (状态自含, 丢拍无害)
                    Err(SendError::MailboxFull(_)) => continue,
                    // 实例不可达 (stopped): 循环自退出
                    Err(_) => break,
                }
            }
        });
        Ok(svc)
    }
}

// ---- typed 消息 handler（回执 = handler 返回，D3 嵌入式）----

impl Message<Select> for AgentService {
    type Reply = ControlResult<SelectOk>;
    async fn handle(
        &mut self,
        msg: Select,
        _ctx: &mut Context<Self, Self::Reply>,
    ) -> Self::Reply {
        self.core_select(msg.0)
    }
}

impl Message<Create> for AgentService {
    type Reply = ControlResult<CreateOk>;
    async fn handle(
        &mut self,
        msg: Create,
        _ctx: &mut Context<Self, Self::Reply>,
    ) -> Self::Reply {
        self.core_create(msg.root)
    }
}

impl Message<Close> for AgentService {
    type Reply = ControlResult<CloseOk>;
    async fn handle(
        &mut self,
        msg: Close,
        _ctx: &mut Context<Self, Self::Reply>,
    ) -> Self::Reply {
        self.core_close(msg.0)
    }
}

impl Message<Attach> for AgentService {
    type Reply = ControlResult<AttachOk>;
    async fn handle(
        &mut self,
        msg: Attach,
        _ctx: &mut Context<Self, Self::Reply>,
    ) -> Self::Reply {
        self.core_attach(msg.0)
    }
}

impl Message<Watch> for AgentService {
    type Reply = ();
    async fn handle(&mut self, msg: Watch, _ctx: &mut Context<Self, Self::Reply>) -> Self::Reply {
        // 注册即推当前现算快照（冷启动零回程 —— 旧 watch 首推语义逐字）。
        let current = self.session_view();
        self.push.attach(msg.deliver, current);
    }
}

impl Message<StatusTick> for AgentService {
    type Reply = ();
    async fn handle(
        &mut self,
        _msg: StatusTick,
        _ctx: &mut Context<Self, Self::Reply>,
    ) -> Self::Reply {
        self.tick();
    }
}

// ---------- 生命周期适配壳（workspace 同款，D11） ----------

/// 从 `ServiceCtx::runtime_token` 取宿主运行时句柄（asset 同款路线甲）。
fn runtime_handle(ctx: &ServiceCtx) -> Option<tokio::runtime::Handle> {
    let ptr = ctx.runtime_token.handle_ptr();
    if ptr.is_null() {
        return None;
    }
    // SAFETY: 宿主保证指针指向存活的 `tokio::runtime::Handle`；两侧同
    // rustc / 同 tokio 版本 / 同 target（"一起编译"前提）。
    let handle: &tokio::runtime::Handle = unsafe { &*(ptr as *const tokio::runtime::Handle) };
    Some(handle.clone())
}

/// 内部服务工厂（`ServiceOrigin::Internal`；GUI bootstrap
/// `register_internal("agent", …)` 装载；默认会话工厂 —— 生产/测试会话
/// 工厂走 [`agent_service_factory_with`]）。
pub fn agent_service_factory(ctx: ServiceCtx) -> Box<dyn Service> {
    agent_service_factory_with(ctx, default_factory())
}

/// 带会话工厂的装载壳（service_layer `gui_agent_factory` /
/// `gui_test_agent_factory` 的接缝；旧 `AgentService::with_factory(ctx, f)`
/// 的等价位）。
pub fn agent_service_factory_with(ctx: ServiceCtx, factory: SessionFactory) -> Box<dyn Service> {
    let handle = runtime_handle(&ctx).expect("agent factory requires the host layer runtime");
    let pair = mailbox::bounded::<AgentService>(SERVICE_MAILBOX_BOUND);
    let prepared = PreparedActor::new(pair);
    let actor_ref = prepared.actor_ref().clone();
    // actor 生命周期交 `Messaging::spawn_task`（自带 crash 监视）：handler
    // panic 被 kameo 收敛为 `Panicked` 终态（不重启）—— 本 future 重放为
    // 任务 panic → monitor JoinErr → supervisor 落 error（只上报不拉起）。
    let run = async move {
        let _ = &handle;
        let replay = match prepared.run(factory).await {
            Ok((_, ActorStopReason::Panicked(err))) => Some(err),
            Err(err) => Some(err),
            _ => None,
        };
        if let Some(err) = replay {
            if err.is_panic() {
                let detail = err
                    .with_str(str::to_string)
                    .unwrap_or_else(|| format!("actor stopped: {:?}", err.reason()));
                panic!("agent actor panicked: {detail}");
            }
        }
    };
    // 句柄入本实例槽（`manager.actor_handle::<AgentService>` 读回）——
    // VM 侧拿 typed 句柄的正路（无全局表, 并行 manager 互不串扰）。
    ctx.messaging
        .attach_actor(std::sync::Arc::new(actor_ref.clone()));
    ctx.messaging.spawn_task(Box::pin(run));
    Box::new(AgentServiceAdapter {
        actor: actor_ref,
        _instance: ctx.instance,
    })
}

/// 适配壳：Supervisor 装载流程 ↔ kameo actor 的接缝（workspace 同款）。
/// 本域无 envelope 数据面（旧入口已退役）：残留信封显式丢弃，绝不静默转发。
pub struct AgentServiceAdapter {
    actor: ActorRef<AgentService>,
    #[allow(dead_code)]
    _instance: InstanceId,
}

impl Service for AgentServiceAdapter {
    fn start(&mut self) -> Result<(), String> {
        Ok(())
    }

    fn handle(&mut self, _env: service_core::Envelope) -> ServiceFuture<'_> {
        Box::pin(std::future::ready(()))
    }
}

impl Drop for AgentServiceAdapter {
    fn drop(&mut self) {
        // retry 重建 = 新工厂调用重登；旧壳离场即停 actor（kill：无
        // supervision ⇒ 不会复活）。
        self.actor.kill();
    }
}

/// 裸起已接线会话工厂的服务 actor（`vm` 侧集成用例专用 —— asset
/// `spawn_bridged` 同款；须在 tokio 上下文内调用）。
#[cfg(test)]
pub(crate) fn spawn_bridged(factory: SessionFactory) -> ActorRef<AgentService> {
    let pair = mailbox::bounded::<AgentService>(SERVICE_MAILBOX_BOUND);
    let prepared = PreparedActor::new(pair);
    let me = prepared.actor_ref().clone();
    let _join = prepared.spawn(factory);
    me
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::contract::AttachReq;
    use crate::testkit::{stub_factory, StubScript, StubSession};
    use std::sync::Mutex;

    /// 构造推口记录器（旧"watch → 收投影信封"的等价驱动缝：注册即收
    /// 冷启动快照，随后每次状态变化各收一条全量快照）。
    fn recorder() -> Arc<Mutex<Vec<SessionView>>> {
        Arc::new(Mutex::new(Vec::new()))
    }

    /// 把记录器挂上推口（注册即推当前快照 —— 旧 watch 首推语义）。
    fn watch(svc: &AgentService, got: &Arc<Mutex<Vec<SessionView>>>) {
        let g = Arc::clone(got);
        let current = svc.session_view();
        svc.push()
            .attach(
                Arc::new(move |v: SessionView| {
                    g.lock().expect("push recorder").push(v);
                }),
                current,
            );
    }

    fn views(got: &Arc<Mutex<Vec<SessionView>>>) -> Vec<SessionView> {
        got.lock().expect("push recorder").clone()
    }

    /// 构造带桩工厂的服务（旧 `AgentService::with_factory(ctx, …)` 等价位）。
    fn rig(script: Arc<Mutex<StubScript>>) -> AgentService {
        AgentService::with_session_factory(stub_factory(Arc::clone(&script)))
    }

    /// task 2.1 验证: 空注册表构造即 Ok（旧 `start()` 面 —— actor 无
    /// start 概念, on_start 直通, 空注册表可读）。
    #[tokio::test]
    async fn start_returns_ok_on_empty_registry() {
        let svc = AgentService::with_session_factory(default_factory());
        assert!(svc.session_view().sessions.is_empty(), "无会话");
        assert_eq!(svc.active(), None, "初始无 active");
    }

    /// task 2.1 验证: 裸起（`spawn_bridged` = 工厂出厂形态）即可用 ——
    /// 注册表可读、状态轮询已在跑（旧 `factory_yields_startable_service`
    /// 的 actor 等价位；驱动缝换代记 tasks 5.1）。
    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn factory_yields_spawnable_actor() {
        let script = Arc::new(Mutex::new(StubScript::default()));
        let actor = spawn_bridged(stub_factory(Arc::clone(&script)));
        // 冷启动快照可读（push 注册即推）
        let got = recorder();
        let g = Arc::clone(&got);
        actor
            .tell(Watch {
                deliver: Arc::new(move |v: SessionView| {
                    g.lock().expect("recorder").push(v);
                }),
            })
            .try_send()
            .expect("watch 投递");
        // ask create → 回执即达 (嵌入式回执, corr 蒸发)
        let created = actor
            .ask(Create {
                root: PathBuf::from("/p0"),
            })
            .await
            .expect("create ask");
        assert!(
            views(&got)
                .iter()
                .any(|v| v.sessions.iter().any(|s| s.id == created.0)),
            "投影含新会话"
        );
        actor.kill();
    }

    /// task 2.3 验证: 胶水 —— 未知会话 / 不可 attach（桩）→ 显式 Err 且
    /// 配对表零写入；首挂 Ok 全路径需 RpcSession 后端（task 2.4 e2e），
    /// 三路径语义已在 `pairing_tests::attach_three_paths` 钉死。
    #[test]
    fn attach_rejects_unknown_and_non_attachable() {
        let script = Arc::new(Mutex::new(StubScript::default()));
        let mut svc = rig(Arc::clone(&script));
        let sid = svc.insert_session(
            "pi-1".into(),
            PathBuf::from("/p1"),
            Box::new(StubSession::new(Arc::clone(&script))),
        );
        let sink = crate::pairing::spawn_sink(SessionId(77));

        // 未知 id → no such
        let err = svc
            .core_attach(AttachReq {
                id: SessionId(999),
                sink: sink.clone(),
            })
            .expect_err("未知会话必须 Err");
        assert!(err.0.contains("no such"), "点名 no such: {}", err.0);

        // 桩会话不可 attach → 显式 Err
        let err = svc
            .core_attach(AttachReq {
                id: sid,
                sink: sink.clone(),
            })
            .expect_err("不可 attach 必须 Err");
        assert!(err.0.contains("not attachable"), "点名 not attachable");

        // Err 路径零写入配对表
        assert!(!svc.attachments.is_live(sid), "Err 路径不动表");
        assert!(svc.attachments.is_empty(), "表保持空");

        drop(sink); // sink actor 随强引用脱落自停
    }

    /// task 2.2 验证: 成功三支回执 + active 退位 + 未知/重复 id 幂等 Err。
    /// （回执载体从 corr 信封换 ask 返回值 —— 判决与文案零改写，5.1 例外。）
    #[test]
    fn control_select_create_close_replies_and_fallback() {
        let script = Arc::new(Mutex::new(StubScript::default()));
        let mut svc = rig(Arc::clone(&script));
        let a = svc.insert_session(
            "pi-1".into(),
            PathBuf::from("/p1"),
            Box::new(StubSession::new(Arc::clone(&script))),
        );
        let b = svc.insert_session(
            "pi-1".into(),
            PathBuf::from("/p2"),
            Box::new(StubSession::new(Arc::clone(&script))),
        );

        // select 成功 → active 归属
        assert_eq!(svc.core_select(a), Ok(SelectOk));
        assert_eq!(svc.active(), Some(a));

        // select 未知 id → Err (状态不变)
        let err = svc
            .core_select(SessionId(999))
            .expect_err("未知 select 必须 Err");
        assert!(err.0.contains("no such"), "点名 no such");
        assert_eq!(svc.active(), Some(a), "失败 select 不动 active");

        // create 成功 → 新 id + 置 active + 入清单
        let created = svc
            .core_create(PathBuf::from("/p3"))
            .expect("create ok")
            .0;
        assert_eq!(svc.active(), Some(created), "新建即 active");
        assert_eq!(svc.session_view().sessions.len(), 3, "新行入清单");
        assert_eq!(
            svc.session_view().sessions[2].name, "p3/pi-1",
            "/p3 首个名额 `<project>/pi-1` (spec)"
        );

        // close 非 active → 不动 active; io 必须 shutdown
        assert_eq!(svc.core_close(a), Ok(CloseOk));
        assert!(script.lock().expect("script").shutdowns >= 1, "close 须 shutdown io");
        assert_eq!(svc.active(), Some(created));

        // close active → 退位剩余最后一个 (b)
        assert_eq!(svc.core_close(created), Ok(CloseOk));
        assert_eq!(svc.active(), Some(b), "退位剩余最后一个");

        // close b → 无剩余 → None
        assert_eq!(svc.core_close(b), Ok(CloseOk));
        assert_eq!(svc.active(), None, "无剩余 → None");

        // 重复 close → 幂等 Err
        let err = svc.core_close(b).expect_err("重复 close 必须 Err");
        assert!(err.0.contains("no such"), "点名 no such");

        // 全部关完再建同 root → p3/pi-2: 名额计数不随关闭回退
        // (N 每项目起 1, 同项目内不复用 — spec)
        svc.core_create(PathBuf::from("/p3")).expect("second create ok");
        let view = svc.session_view();
        assert_eq!(view.sessions.len(), 1, "只剩新会话");
        assert_eq!(view.sessions[0].name, "p3/pi-2", "名额递增不复用 (spec)");
    }

    /// task 2.2 验证: create 失败 → Err(String)、无新行、active 不动。
    #[test]
    fn create_failure_returns_err_without_session() {
        let failing: crate::session::SessionFactory =
            Arc::new(|_, _| Err("spawn failed: pi missing".into()));
        let mut svc = AgentService::with_session_factory(failing);

        let err = svc
            .core_create(PathBuf::from("/p"))
            .expect_err("工厂失败必须 Err");
        assert!(err.0.contains("pi missing"), "点名工厂错误: {}", err.0);
        assert!(svc.session_view().sessions.is_empty(), "失败无新行");
        assert_eq!(svc.active(), None, "失败不动 active");
    }

    /// task 2.5 验证: select/create/status 变化 → 全量快照推送且 active
    /// 正确；无变化零推送（同 id select / idle tick）。
    /// （驱动缝从信封收集换推口记录器 —— 断言期望值零改写，5.1 例外。）
    #[test]
    fn projection_events_carry_full_snapshot_and_active() {
        let script = Arc::new(Mutex::new(StubScript::default()));
        let mut svc = rig(Arc::clone(&script));
        let a = svc.insert_session(
            "pi-1".into(),
            PathBuf::from("/p1"),
            Box::new(StubSession::new(Arc::clone(&script))),
        );

        // watch → 冷启动全量快照 (1 条, active None)
        let got = recorder();
        watch(&svc, &got);
        assert_eq!(views(&got).len(), 1, "watch 即推冷启动快照");
        let view = views(&got)[0].clone();
        assert_eq!(view.sessions.len(), 1, "全量清单");
        assert_eq!(view.active, None, "初始无 active");

        // select → active 变化 → 新推送
        assert_eq!(svc.core_select(a), Ok(SelectOk));
        let vs = views(&got);
        assert_eq!(vs.len(), 2, "select 变化推投影");
        assert_eq!(vs[1].active, Some(a));

        // select 同 id → 无变化 → 零新推送
        assert_eq!(svc.core_select(a), Ok(SelectOk));
        assert_eq!(views(&got).len(), 2, "同 id select 零推送");

        // create → 注册表 + active 变化
        let created = svc
            .core_create(PathBuf::from("/p2"))
            .expect("create ok")
            .0;
        let vs = views(&got);
        assert_eq!(vs.len(), 3, "create 推投影");
        assert_eq!(vs[2].sessions.len(), 2, "快照含新会话");
        assert_eq!(vs[2].active, Some(created), "create 置 active");
        assert_eq!(Some(created), svc.active());

        // close 非 active → 注册表变化
        assert_eq!(svc.core_close(a), Ok(CloseOk));
        let vs = views(&got);
        assert_eq!(vs.len(), 4, "close 推投影");
        assert_eq!(vs[3].sessions.len(), 1, "快照移除已关");
        assert_eq!(vs[3].active, Some(created), "非 active 关闭不动 active");

        // status 变化 → 快照携带新状态
        script.lock().expect("script").inject_output();
        assert!(svc.tick().changed, "状态翻转必须推投影");
        let vs = views(&got);
        assert_eq!(vs.len(), 5, "状态翻转推投影");
        assert_eq!(
            vs[4].sessions[0].status,
            SessionStatus::Running,
            "快照携带 Running"
        );

        // idle tick → 零推送
        assert!(!svc.tick().changed, "idle tick 零产出");
        assert_eq!(views(&got).len(), 5, "idle 零投影");
    }

    /// task 2.6b 验证: 状态轮询随 actor 起（25ms typed 自投）—— 不手动
    /// 投 `StatusTick`，注入输出后徽章自行翻 `Running`（轮询在跑的
    /// 行为钉；原"宿主 runtime 130ms 收 tick 信封"机制钉随 Envelope 通路
    /// 退役，驱动缝换代记 tasks 5.1）。
    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn status_loop_emits_ticks_on_host_runtime() {
        let script = Arc::new(Mutex::new(StubScript::default()));
        let actor = spawn_bridged(stub_factory(Arc::clone(&script)));
        // watch 记录器: 状态变化才推 —— 推到 Running 即证轮询在跑
        let got = recorder();
        let g = Arc::clone(&got);
        actor
            .tell(Watch {
                deliver: Arc::new(move |v: SessionView| {
                    g.lock().expect("recorder").push(v);
                }),
            })
            .try_send()
            .expect("watch 投递");
        let created = actor
            .ask(Create {
                root: PathBuf::from("/p"),
            })
            .await
            .expect("create ask")
            .0;
        // 注入「已见事件」→ 下一拍轮询推 Running
        script.lock().expect("script").inject_output();
        let deadline = tokio::time::Instant::now() + Duration::from_secs(3);
        loop {
            let running = views(&got).iter().any(|v| {
                v.sessions
                    .iter()
                    .any(|s| s.id == created && s.status == SessionStatus::Running)
            });
            if running {
                break;
            }
            assert!(
                tokio::time::Instant::now() < deadline,
                "状态轮询未把徽章推到 Running"
            );
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
        actor.kill();
    }

    /// task 2.1 验证: Starting → Running (首帧字节) → Exited (io 终止)，
    /// 且 tick 产出变化、无变化零翻转。
    #[test]
    fn status_transitions_on_output_and_io_end() {
        let script = Arc::new(Mutex::new(StubScript::default()));
        let mut svc = rig(Arc::clone(&script));
        let id = svc.insert_session(
            "pi-1".into(),
            PathBuf::from("/tmp/proj"),
            Box::new(StubSession::new(Arc::clone(&script))),
        );
        assert_eq!(svc.session_status(id), Some(SessionStatus::Starting), "起始态");

        // 首批输出 → Running（legacy 后端折算「输出即事件」）
        script.lock().expect("script").inject_output();
        assert!(svc.tick().changed, "首批输出必须翻转状态");
        assert_eq!(svc.session_status(id), Some(SessionStatus::Running));

        // 无新变化 → 零翻转
        let out = svc.tick();
        assert!(!out.changed, "idle tick 零产出");

        // io 终止 → Exited
        script.lock().expect("script").alive = false;
        assert!(svc.tick().changed, "io 死亡必须翻转");
        assert_eq!(svc.session_status(id), Some(SessionStatus::Exited));

        // 已 Exited → 稳定
        assert!(!svc.tick().changed, "Exited 稳态不再翻转");
    }

    /// task 2.6 验证 (design D6): 徽章三态由 liveness 三原子位推导 ——
    /// **零字节**直置 `saw_event` 即翻 `Running`（字节观测口径下不翻，
    /// 此为换源判别），进程终止翻 `Exited`；位单调 → 序列不回退。
    #[test]
    fn badge_three_state_derives_from_liveness_bits() {
        let script = Arc::new(Mutex::new(StubScript::default()));
        let mut svc = rig(Arc::clone(&script));
        let id = svc.insert_session(
            "pi-1".into(),
            PathBuf::from("/p"),
            Box::new(StubSession::new(Arc::clone(&script))),
        );
        assert_eq!(
            svc.session_status(id),
            Some(SessionStatus::Starting),
            "起始态 (存活未见事件)"
        );

        // 零字节 saw_event → Running (换源判别: 字节观测口径下不翻)
        script.lock().expect("script").saw_event = true;
        let out = svc.tick();
        assert!(out.changed, "liveness 位翻转必须推投影");
        assert_eq!(svc.session_status(id), Some(SessionStatus::Running));

        // 进程终止 → Exited (即便 saw_event 在场, 优先级最高)
        script.lock().expect("script").alive = false;
        assert!(svc.tick().changed, "进程终止必须翻转");
        assert_eq!(svc.session_status(id), Some(SessionStatus::Exited));

        // 位单调 → Exited 稳态
        assert!(!svc.tick().changed, "Exited 稳态不再翻转");
    }

    /// task 2.7 验证 (Manual session close 链路回归, spec: Manual session
    /// close): close → 配对表清理 → `io.shutdown()` 杀 pi → 投影推送 →
    /// GUI 按快照差量丢组件实体。本测钉服务侧三环一次贯通: 配对表条目
    /// 随 close 摘除、io shutdown 发生、投影快照已移除该会话。
    #[test]
    fn close_chain_cleans_pairing_table_and_shuts_io() {
        let script = Arc::new(Mutex::new(StubScript::default()));
        let mut svc = rig(Arc::clone(&script));
        let a = svc.insert_session(
            "pi-1".into(),
            PathBuf::from("/p1"),
            Box::new(StubSession::new(Arc::clone(&script))),
        );

        // 配对登记 (attach 成功路径的表效应; 桩后端 attach 不可 —— 直登)
        let sink = crate::pairing::spawn_sink(a);
        svc.attachments.register(a, &sink).expect("首挂登记");
        assert!(svc.attachments.is_live(a), "配对在场");

        // watch → 冷启动快照
        let got = recorder();
        watch(&svc, &got);
        assert_eq!(views(&got).len(), 1, "watch 冷启动快照");

        // close (链第 1 环)
        assert_eq!(svc.core_close(a), Ok(CloseOk), "close 回执");

        // 配对表清理 (链第 2 环)
        assert!(
            svc.attachments.is_empty(),
            "close 须摘除配对表条目 (无陈旧条目积压)"
        );

        // io.shutdown() 杀 pi (链第 3 环)
        assert!(
            script.lock().expect("script").shutdowns >= 1,
            "close 须 shutdown io"
        );

        // 投影推送 (链第 4 环) → 快照差量丢组件的输入 (链第 5 环,
        // GUI 侧 components/sinks retain —— 快照已无该行)
        let vs = views(&got);
        assert_eq!(vs.len(), 2, "close 推第 2 条投影");
        assert!(
            vs[1].sessions.iter().all(|s| s.id != a),
            "快照已无该会话 — GUI 按快照差量丢组件实体的输入"
        );

        drop(sink);
    }

    #[test]
    fn session_view_carries_full_snapshot_and_active() {
        let script = Arc::new(Mutex::new(StubScript::default()));
        let mut svc = rig(Arc::clone(&script));
        let a = svc.insert_session(
            "pi-1".into(),
            PathBuf::from("/p1"),
            Box::new(StubSession::new(Arc::clone(&script))),
        );
        let b = svc.insert_session(
            "pi-1".into(),
            PathBuf::from("/p2"),
            Box::new(StubSession::new(Arc::clone(&script))),
        );
        svc.active = Some(b);
        let view = svc.session_view();
        assert_eq!(view.sessions.len(), 2, "全量清单");
        assert_eq!(view.active, Some(b), "active 随快照携带");
        assert_eq!(view.sessions[0].name, "pi-1");
        assert_eq!(view.sessions[1].project_root, PathBuf::from("/p2"));
        let _ = a;
    }
}
