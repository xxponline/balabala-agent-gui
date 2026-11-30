//! `AgentService`：进程内会话薄服务（design D1/D2/D3）。
//!
//! task 1.2 = 骨架；2.1 = 会话注册表 + 三态状态观测；2.2-2.6 递进接入
//! 控制/观察/投影。embed group4：ANSI 帧/输入/尺寸/配色族已随旧渲染层
//! 删除 —— 本服务只留控制面（create/select/close/attach/watch）与状态
//! 轮询（三态徽章）。

use crate::contract::{
    AttachOk, AttachReq, CloseOk, ControlErr, ControlResult, CreateOk, KIND_ATTACH, KIND_CLOSE,
    KIND_CONTROL_REPLY, KIND_CREATE, KIND_SELECT, KIND_WATCH, SelectOk, WatchReq,
};
use crate::contract::{SessionId, SessionInfo, SessionStatus, SessionView};
use crate::session::{SessionFactory, SessionHandle, SessionIo};
use service_core::{
    Address, DeadLetterReason, Envelope, InstanceId, Payload, RouteError, Service, ServiceCtx,
    ServiceFuture, TaskFuture,
};
use std::any::Any;
use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::Duration;

/// 状态轮询拍距。**25ms** (三次回改, 长文滚动验收驱动): 补采窗 (48ms)
/// 关闭后的遗留帧原本要等 50ms 主 tick — 单次刻意滚动 (滚一下停一下)
/// 恰好落这档, 实测滚动 52-77ms 里最多 50ms 是在等相位; 减半到 25ms。
/// 成本: 每秒 40 次 µs 级空轮询 <0.1% CPU。
const STATUS_INTERVAL_MS: u64 = 25;
/// 循环自寻址 kind (service 内部, GUI 不发)。
const KIND_STATUS_TICK: &str = "status.tick";
/// 循环自寻址载荷 (空; dispatch 按 kind 分发)。
struct StatusTick;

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
    /// 测试观测（生产 dispatch 忽略返回值 — 轮询只在状态变化时推投影）。
    #[allow(dead_code)]
    pub changed: bool,
}

/// 服务实例状态。
#[allow(dead_code)] // factory/next_id/watcher/theme 随 task 2.2-2.6 handler 接线读取
pub struct AgentService {
    ctx: ServiceCtx,
    factory: SessionFactory,
    /// 注册表（driver 单线程顺序访问；规模 = 会话数，线性足够）。
    sessions: Vec<SessionHandle>,
    next_id: u64,
    /// active 归服务唯一权威（design D4）。
    active: Option<SessionId>,
    /// watch 握手存下的订阅者地址（2.4/2.5 推送目标）。
    watcher: Option<InstanceId>,
    /// per-project `pi-N` 名额计数（spec: N 每项目从 1 起、**永不复用**——
    /// 计数存服务侧，关闭不回退；创建失败也已消耗，与原 claim-then-spawn 一致）。
    counters: HashMap<PathBuf, u64>,
    /// attach 配对表（task 2.3, design D4）：表内存 Weak、强引用在 GUI
    /// 映射表（S2 RAII）；陈旧判定 attach 时惰性 upgrade（S1）。
    attachments: crate::pairing::PairingTable,
}

impl AgentService {
    pub fn new(ctx: ServiceCtx) -> Self {
        Self::with_factory(ctx, default_factory())
    }

    pub fn with_factory(ctx: ServiceCtx, factory: SessionFactory) -> Self {
        Self {
            ctx,
            factory,
            sessions: Vec::new(),
            next_id: 0,
            active: None,
            watcher: None,
            counters: HashMap::new(),
            attachments: crate::pairing::PairingTable::new(),
        }
    }

    /// 本服务实例 id（观测/测试用）。
    pub fn instance_id(&self) -> InstanceId {
        self.ctx.instance
    }

    // ---------- task 2.1: 注册表 ----------

    /// 登记新会话（`create` handler 的底层；测试直插用）。
    #[allow(dead_code)] // task 2.2 create handler 接线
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

    /// 全量快照（投影事件载荷 / 测试断言）。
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

    // ---------- task 2.1: 三态状态观测 ----------

    /// 一次状态 tick：各会话读 `liveness().derive()`（task 2.6, design D6
    /// 徽章换源）——`Starting` 未见事件 → `Running` 已见事件 → `Exited`
    /// 已关闭或进程终止；变化即推投影事件。embed group4：字节/帧通路已
    /// 删，本 tick 纯状态。
    pub(crate) fn tick(&mut self) -> TickOutcome {
        let mut changed = false;
        for h in &mut self.sessions {
            let new_status = h.io.liveness().derive();
            if new_status != h.status {
                h.status = new_status;
                changed = true;
            }
        }
        // 状态变化 → 投影事件 (task 2.5)
        if changed {
            self.emit_sessions();
        }
        TickOutcome { changed }
    }

    /// 50ms 状态轮询（design D5）：宿主 runtime 上定时**自寻址** ——
    /// 循环只发 `status.tick` 信封给本实例，tick 执行仍在 driver 顺序上下文
    /// （`&mut self` 不跨线程，无锁）。首 tick 是 interval 的立即触发，
    /// 先跳过（此刻 start 尚未转 available，自投会被 fail-fast 拒）。
    ///
    /// 轮询面：进程存活位由上游事件泵线程置/清 —— 无轮询则后台退出
    /// 不被观察（spec: Subprocess exits on its own → badge becomes exited）。
    fn spawn_status_loop(&self) {
        let messaging = Arc::clone(&self.ctx.messaging);
        let id = self.ctx.instance;
        let fut: TaskFuture = Box::pin(async move {
            let mut interval = tokio::time::interval(Duration::from_millis(STATUS_INTERVAL_MS));
            interval.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Delay);
            interval.tick().await; // 跳过立即首 tick
            loop {
                interval.tick().await;
                let env = Envelope::new(
                    service_core::Route::Instance(id),
                    Address::instance(id),
                    KIND_STATUS_TICK,
                    Payload::new(StatusTick),
                );
                match messaging.tell(env) {
                    Ok(()) => {}
                    // 瞬时出口满: 不杀循环, 下拍再试 (状态自含, 丢拍无害)
                    Err(RouteError::DeadLetter(DeadLetterReason::ChannelFull)) => continue,
                    // 实例不可达 (stopping): 循环自退出
                    Err(_) => break,
                }
            }
        });
        self.ctx.messaging.spawn_task(fut);
    }

    /// `watch` 握手：订阅身份取信封 `from`（D5 受限地址恰为此设，D3）。
    fn on_watch(&mut self, env: &Envelope) {
        let Ok(_) = env.downcast::<WatchReq>() else {
            let _ = self.ctx.messaging.reject(env);
            return;
        };
        match *env.from.route() {
            service_core::Route::Instance(id) => {
                self.watcher = Some(id);
                // 首次订阅即推全量快照 (GUI 镜像冷启动零回程)
                self.emit_sessions();
            }
            _ => {
                let _ = self.ctx.messaging.reject(env);
            }
        }
    }

    /// `attach`（task 2.3, design D4）：配对登记 + 回执三件。
    /// - 会话不存在 → `no such session`；会话不可 attach（桩/未接 rpc，
    ///   `attach_handles = None`）→ 显式 Err——两条 Err 路径**不动配对表**；
    /// - 表：首挂/陈旧替换 → `Ok(AttachOk)`（全 Clone）；活配对 →
    ///   拒绝并点名占用者 actor id（S1 惰性 upgrade 判活）。
    ///
    /// 顺序：先取三件后登记——取不到不污染表（pairing_tests 钉三路径）。
    fn on_attach(&mut self, env: &Envelope) {
        let Ok(req) = env.downcast::<AttachReq>() else {
            let _ = self.ctx.messaging.reject(env);
            return;
        };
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
            self.reply_to::<AttachOk>(env, Err(ControlErr(msg)));
            return;
        };
        if let Err(crate::pairing::AttachConflict::Occupied(who)) =
            self.attachments.register(req.id, &req.sink)
        {
            self.reply_to::<AttachOk>(
                env,
                Err(ControlErr(format!(
                    "session {} already attached (sink {who})",
                    req.id.0
                ))),
            );
            return;
        }
        self.reply_to(env, Ok(handles));
    }

    /// 投影事件：注册表/状态/active 任何变化 → 全量快照推 watcher
    /// （事件自带快照，D10 零回程）。
    fn emit_sessions(&self) {
        let Some(watcher) = self.watcher else {
            return;
        };
        let _ = self.ctx.messaging.tell(Envelope::new(
            service_core::Route::Instance(watcher),
            Address::instance(self.ctx.instance),
            crate::contract::KIND_SESSIONS_CHANGED,
            Payload::new(crate::contract::SessionsChanged(self.session_view())),
        ));
    }
}

/// 默认工厂：会话 spawn 尚未接线（生产工厂由 change task 3.2 注入）。
fn default_factory() -> SessionFactory {
    Arc::new(|_, _| Err("agent: session spawn 未接线 (change task 3.2)".into()))
}

impl Service for AgentService {
    fn start(&mut self) -> Result<(), String> {
        // task 2.6: 装载即起状态轮询 (宿主 runtime, spawn_task 代跑)
        self.spawn_status_loop();
        Ok(())
    }

    fn handle(&mut self, env: Envelope) -> ServiceFuture<'_> {
        self.dispatch(env);
        Box::pin(std::future::ready(()))
    }
}

impl AgentService {
    /// 信封分发（driver 单线程顺序调用；同步处理 + 同步回执，CoreFake 同款形状）。
    fn dispatch(&mut self, env: Envelope) {
        match env.kind {
            KIND_SELECT => self.on_select(&env),
            KIND_CREATE => self.on_create(&env),
            KIND_CLOSE => self.on_close(&env),
            KIND_WATCH => self.on_watch(&env),
            // task 2.3: attach 配对登记 (ask → AttachOk 回执, design D4)
            KIND_ATTACH => self.on_attach(&env),
            // task 2.6: 状态轮询自寻址 — tick 执行仍在 driver 顺序上下文
            KIND_STATUS_TICK => {
                self.tick();
            }
            // 未知 kind → 拒收落死信 (spec R1)
            _ => {
                let _ = self.ctx.messaging.reject(&env);
            }
        }
    }

    /// 控制回执（仅 ask：`corr` 存在才回，D6）。
    fn reply_to<T: Any + Send + Sync>(&self, env: &Envelope, result: ControlResult<T>) {
        if env.corr.is_some() {
            let _ = self
                .ctx
                .messaging
                .reply(env, KIND_CONTROL_REPLY, Payload::new(result));
        }
    }

    /// `select`：id 存在 → active 归属（D4 唯一权威）；未知 id → Err 回执。
    fn on_select(&mut self, env: &Envelope) {
        let Ok(req) = env.downcast::<crate::contract::SelectReq>() else {
            let _ = self.ctx.messaging.reject(env);
            return;
        };
        let id = req.0;
        if self.sessions.iter().any(|h| h.id == id) {
            let changed = self.active != Some(id);
            self.active = Some(id);
            self.reply_to(env, Ok(SelectOk));
            if changed {
                self.emit_sessions(); // active 变化 → 投影 (task 2.5)
            }
        } else {
            self.reply_to::<SelectOk>(env, Err(ControlErr(format!("no such session: {}", id.0))));
        }
    }

    /// `create`：名额计数 → 工厂产会话 → 登记 + 置 active；工厂 Err →
    /// 无新行、无投影、Err 回执（spec delta 场景 3）。
    fn on_create(&mut self, env: &Envelope) {
        let Ok(req) = env.downcast::<crate::contract::CreateReq>() else {
            let _ = self.ctx.messaging.reject(env);
            return;
        };
        let root = req.root.clone();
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
                self.reply_to(env, Ok(CreateOk(id)));
                self.emit_sessions(); // 注册表 + active 变化 (task 2.5)
            }
            Err(e) => self.reply_to::<CreateOk>(env, Err(ControlErr(e))),
        }
    }

    /// `close`：配对表清理 + 关 io + 移除；关的是 active → 退位剩余最后一个/无则 None
    /// （spec: Manual session close —— 立即杀 pi、清单行消失、active 退位；
    /// task 2.7 链序：close ask → 配对表清理 → `io.shutdown()` 杀 pi →
    /// `sessions_changed` → GUI 按快照差量丢组件实体）。
    /// （spec: the next remaining session）；未知/重复 id → 幂等 Err。
    fn on_close(&mut self, env: &Envelope) {
        let Ok(req) = env.downcast::<crate::contract::CloseReq>() else {
            let _ = self.ctx.messaging.reject(env);
            return;
        };
        let id = req.0;
        let Some(idx) = self.sessions.iter().position(|h| h.id == id) else {
            self.reply_to::<CloseOk>(env, Err(ControlErr(format!("no such session: {}", id.0))));
            return;
        };
        let mut handle = self.sessions.remove(idx);
        // 配对表清理 (task 2.7 链第 2 环): 会话 id 消失即摘 sink 身份条目 —
        // 防陈旧条目积压 (GUI 侧强引用随快照差量脱落 = actor 自停, S2)。
        self.attachments.remove(id);
        handle.io.shutdown();
        if self.active == Some(id) {
            self.active = self.sessions.last().map(|h| h.id);
        }
        self.reply_to(env, Ok(CloseOk));
        self.emit_sessions(); // 注册表 (+ active退位) 变化 (task 2.5)
    }

}

/// 内部服务工厂（`ServiceOrigin::Internal`；GUI bootstrap
/// `register_internal("agent", agent_service_factory, ContractId::of::<AgentContract>())`
/// 装载）。
pub fn agent_service_factory(ctx: ServiceCtx) -> Box<dyn Service> {
    Box::new(AgentService::new(ctx))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::contract::{CloseReq, CreateReq, SelectReq};
    use crate::testkit::{stub_factory, test_ctx, test_ctx_with, StubScript, StubSession, TestMessaging};
    use service_core::{Address, Corr, Envelope, Route};
    use std::sync::Mutex;

    /// 丢帧计数是进程级全局 (task 3.1) — 并行测试共享同一计数,
    /// 触碰它的测试持此锁 + delta 断言, 避免绝对值互扰。
    static DROP_LOCK: Mutex<()> = Mutex::new(());

    /// 构造 ask 形态的控制信封（to 任意 — dispatch 是直调不查路由）。
    fn ctrl_env(kind: &'static str, payload: Payload, corr: u64) -> Envelope {
        Envelope::new(
            Route::Instance(InstanceId(1)),
            Address::instance(InstanceId(99)),
            kind,
            payload,
        )
        .with_corr(Corr(corr))
    }

    /// 取指定 corr 的控制回执并按类型拆。
    fn last_reply<T: Any + Send + Sync + Clone + std::fmt::Debug>(
        msg: &TestMessaging,
        corr: u64,
    ) -> ControlResult<T> {
        let envs = msg.sent();
        let env = envs
            .iter()
            .find(|e| e.kind == KIND_CONTROL_REPLY && e.corr == Some(Corr(corr)))
            .expect("回执必须存在");
        env.downcast::<ControlResult<T>>()
            .expect("回执载荷类型匹配")
            .clone()
    }

    /// task 1.2 验证: 空注册表 start 返回 Ok。
    #[test]
    fn start_returns_ok_on_empty_registry() {
        let mut svc = AgentService::new(test_ctx(InstanceId(7)));
        assert!(svc.start().is_ok(), "空骨架 start 必须 Ok");
        assert!(svc.session_view().sessions.is_empty(), "无会话");
    }

    #[test]
    fn factory_yields_startable_service() {
        let mut boxed: Box<dyn Service> = agent_service_factory(test_ctx(InstanceId(9)));
        assert!(boxed.start().is_ok(), "工厂出厂即可 start");
    }

    /// 构造 tell 形态信封（无 corr — 输入/尺寸/主题均 D6 静默）。
    fn tell_env(kind: &'static str, payload: Payload) -> Envelope {
        Envelope::new(
            Route::Instance(InstanceId(1)),
            Address::instance(InstanceId(99)),
            kind,
            payload,
        )
    }

    /// task 2.3 胶水：未知会话 / 不可 attach（桩）→ 显式 Err 回执且
    /// 配对表零写入；首挂 Ok 全路径需 RpcSession 后端（task 2.4 e2e），
    /// 三路径语义已在 `pairing_tests::attach_three_paths` 钉死。
    #[test]
    fn attach_rejects_unknown_and_non_attachable() {
        use crate::contract::{AttachOk, AttachReq, KIND_ATTACH};
        use crate::pairing::TerminalSink;
        use kameo::actor::Spawn;

        let script = Arc::new(Mutex::new(StubScript::default()));
        let msg = Arc::new(TestMessaging::new(InstanceId(11)));
        let mut svc = AgentService::with_factory(
            test_ctx_with(Arc::clone(&msg)),
            stub_factory(Arc::clone(&script)),
        );
        let sid = svc.insert_session(
            "pi-1".into(),
            PathBuf::from("/p1"),
            Box::new(StubSession::new(Arc::clone(&script))),
        );

        let rt = tokio::runtime::Builder::new_multi_thread()
            .enable_all()
            .build()
            .unwrap();
        let sink = rt.block_on(async {
            let prepared = TerminalSink::prepare();
            let r = prepared.actor_ref().clone();
            prepared.spawn("s-glue".to_string());
            r
        });

        // 未知 id → no such
        svc.dispatch(ctrl_env(
            KIND_ATTACH,
            Payload::new(AttachReq {
                id: SessionId(999),
                sink: sink.clone(),
            }),
            1,
        ));
        assert!(matches!(
            last_reply::<AttachOk>(&msg, 1),
            Err(e) if e.0.contains("no such")
        ));

        // 桩会话不可 attach → 显式 Err
        svc.dispatch(ctrl_env(
            KIND_ATTACH,
            Payload::new(AttachReq { id: sid, sink: sink.clone() }),
            2,
        ));
        assert!(matches!(
            last_reply::<AttachOk>(&msg, 2),
            Err(e) if e.0.contains("not attachable")
        ));

        // Err 路径零写入配对表
        assert!(!svc.attachments.is_live(sid), "Err 路径不动表");
        assert!(svc.attachments.is_empty(), "表保持空");

        drop(sink);
        drop(rt); // runtime 收摊 → sink actor 停
    }

    /// task 2.2 验证: 成功三支回执 + active 退位 + 未知/重复 id 幂等 Err。
    #[test]
    fn control_select_create_close_replies_and_fallback() {
        let script = Arc::new(Mutex::new(StubScript::default()));
        let msg = Arc::new(TestMessaging::new(InstanceId(5)));
        let mut svc = AgentService::with_factory(
            test_ctx_with(Arc::clone(&msg)),
            stub_factory(Arc::clone(&script)),
        );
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
        svc.dispatch(ctrl_env(KIND_SELECT, Payload::new(SelectReq(a)), 1));
        assert_eq!(svc.active(), Some(a));
        assert_eq!(last_reply::<SelectOk>(&msg, 1), Ok(SelectOk));

        // select 未知 id → Err 回执 (状态不变)
        svc.dispatch(ctrl_env(
            KIND_SELECT,
            Payload::new(SelectReq(SessionId(999))),
            2,
        ));
        assert!(matches!(
            last_reply::<SelectOk>(&msg, 2),
            Err(e) if e.0.contains("no such")
        ));
        assert_eq!(svc.active(), Some(a), "失败 select 不动 active");

        // create 成功 → 新 id + 置 active + 入清单
        svc.dispatch(ctrl_env(
            KIND_CREATE,
            Payload::new(CreateReq {
                root: PathBuf::from("/p3"),
            }),
            3,
        ));
        let created = last_reply::<CreateOk>(&msg, 3).expect("create ok").0;
        assert_eq!(svc.active(), Some(created), "新建即 active");
        assert_eq!(svc.session_view().sessions.len(), 3, "新行入清单");
        assert_eq!(
            svc.session_view().sessions[2].name, "p3/pi-1",
            "/p3 首个名额 `<project>/pi-1` (spec)"
        );

        // close 非 active → 不动 active; io 必须 shutdown
        svc.dispatch(ctrl_env(KIND_CLOSE, Payload::new(CloseReq(a)), 4));
        assert_eq!(last_reply::<CloseOk>(&msg, 4), Ok(CloseOk));
        assert!(script.lock().expect("script").shutdowns >= 1, "close 须 shutdown io");
        assert_eq!(svc.active(), Some(created));

        // close active → 退位剩余最后一个 (b)
        svc.dispatch(ctrl_env(KIND_CLOSE, Payload::new(CloseReq(created)), 5));
        assert_eq!(last_reply::<CloseOk>(&msg, 5), Ok(CloseOk));
        assert_eq!(svc.active(), Some(b), "退位剩余最后一个");

        // close b → 无剩余 → None
        svc.dispatch(ctrl_env(KIND_CLOSE, Payload::new(CloseReq(b)), 6));
        assert_eq!(last_reply::<CloseOk>(&msg, 6), Ok(CloseOk));
        assert_eq!(svc.active(), None, "无剩余 → None");

        // 重复 close → 幂等 Err
        svc.dispatch(ctrl_env(KIND_CLOSE, Payload::new(CloseReq(b)), 7));
        assert!(matches!(
            last_reply::<CloseOk>(&msg, 7),
            Err(e) if e.0.contains("no such")
        ));

        // 全部关完再建同 root → p3/pi-2: 名额计数不随关闭回退
        // (N 每项目起 1, 同项目内不复用 — spec)
        svc.dispatch(ctrl_env(
            KIND_CREATE,
            Payload::new(CreateReq {
                root: PathBuf::from("/p3"),
            }),
            8,
        ));
        last_reply::<CreateOk>(&msg, 8).expect("second create ok");
        let view = svc.session_view();
        assert_eq!(view.sessions.len(), 1, "只剩新会话");
        assert_eq!(view.sessions[0].name, "p3/pi-2", "名额递增不复用 (spec)");
    }

    /// task 2.2 验证: create 失败 → Err(String)、无新行、active 不动。
    #[test]
    fn create_failure_returns_err_without_session() {
        let msg = Arc::new(TestMessaging::new(InstanceId(6)));
        let failing: crate::session::SessionFactory =
            Arc::new(|_, _| Err("spawn failed: pi missing".into()));
        let mut svc = AgentService::with_factory(test_ctx_with(Arc::clone(&msg)), failing);

        svc.dispatch(ctrl_env(
            KIND_CREATE,
            Payload::new(CreateReq {
                root: PathBuf::from("/p"),
            }),
            1,
        ));
        assert!(matches!(
            last_reply::<CreateOk>(&msg, 1),
            Err(e) if e.0.contains("pi missing")
        ));
        assert!(svc.session_view().sessions.is_empty(), "失败无新行");
        assert_eq!(svc.active(), None, "失败不动 active");
    }

    /// task 2.5 验证: select/create/close/status 变化 → 全量快照投影且
    /// active 正确；无变化零事件（同 id select / idle tick）。
    #[test]
    fn projection_events_carry_full_snapshot_and_active() {
        use crate::contract::{KIND_SESSIONS_CHANGED, SessionsChanged};

        let script = Arc::new(Mutex::new(StubScript::default()));
        let msg = Arc::new(TestMessaging::new(InstanceId(9)));
        let mut svc = AgentService::with_factory(
            test_ctx_with(Arc::clone(&msg)),
            stub_factory(Arc::clone(&script)),
        );
        let a = svc.insert_session(
            "pi-1".into(),
            PathBuf::from("/p1"),
            Box::new(StubSession::new(Arc::clone(&script))),
        );

        let changes = |msg: &TestMessaging| -> Vec<Envelope> {
            msg.sent()
                .into_iter()
                .filter(|e| e.kind == KIND_SESSIONS_CHANGED)
                .collect()
        };
        let last_view = |evs: &[Envelope]| -> SessionView {
            evs.last()
                .expect("必须有投影事件")
                .downcast::<SessionsChanged>()
                .expect("SessionsChanged 载荷")
                .0
                .clone()
        };

        // watch → 冷启动全量快照 (1 条, active None)
        svc.dispatch(Envelope::new(
            Route::Instance(InstanceId(1)),
            Address::instance(InstanceId(77)),
            KIND_WATCH,
            Payload::new(WatchReq),
        ));
        let evs = changes(&msg);
        assert_eq!(evs.len(), 1, "watch 即推冷启动快照");
        let view = last_view(&evs);
        assert_eq!(view.sessions.len(), 1, "全量清单");
        assert_eq!(view.active, None, "初始无 active");

        // select → active 变化 → 新事件
        svc.dispatch(ctrl_env(KIND_SELECT, Payload::new(SelectReq(a)), 1));
        let evs = changes(&msg);
        assert_eq!(evs.len(), 2, "select 变化推投影");
        assert_eq!(last_view(&evs).active, Some(a));

        // select 同 id → 无变化 → 零新事件
        svc.dispatch(ctrl_env(KIND_SELECT, Payload::new(SelectReq(a)), 2));
        assert_eq!(changes(&msg).len(), 2, "同 id select 零事件");

        // create → 注册表 + active 变化
        svc.dispatch(ctrl_env(
            KIND_CREATE,
            Payload::new(CreateReq {
                root: PathBuf::from("/p2"),
            }),
            3,
        ));
        let evs = changes(&msg);
        assert_eq!(evs.len(), 3, "create 推投影");
        let view = last_view(&evs);
        assert_eq!(view.sessions.len(), 2, "快照含新会话");
        let created = view.active.expect("create 置 active");
        assert_eq!(Some(created), svc.active());

        // close 非 active → 注册表变化
        svc.dispatch(ctrl_env(KIND_CLOSE, Payload::new(CloseReq(a)), 4));
        let evs = changes(&msg);
        assert_eq!(evs.len(), 4, "close 推投影");
        let view = last_view(&evs);
        assert_eq!(view.sessions.len(), 1, "快照移除已关");
        assert_eq!(view.active, Some(created), "非 active 关闭不动 active");

        // status 变化 → 快照携带新状态
        script.lock().expect("script").inject_output();
        svc.tick();
        let evs = changes(&msg);
        assert_eq!(evs.len(), 5, "状态翻转推投影");
        assert_eq!(
            last_view(&evs).sessions[0].status,
            SessionStatus::Running,
            "快照携带 Running"
        );

        // idle tick → 零事件
        svc.tick();
        assert_eq!(changes(&msg).len(), 5, "idle 零投影");
    }

    /// task 2.6b 验证: 状态轮询真实上宿主 runtime 按拍自寻址；
    /// 回注一拍（投递职责归 manager, 此处直调）→ tick → 状态推导。
    #[test]
    fn status_loop_emits_ticks_on_host_runtime() {
        let rt = tokio::runtime::Builder::new_current_thread()
            .enable_time()
            .build()
            .expect("test runtime");
        let script = Arc::new(Mutex::new(StubScript::default()));
        let msg = Arc::new(TestMessaging::new(InstanceId(11)));
        msg.set_runtime(rt.handle().clone());
        let mut svc = AgentService::with_factory(
            test_ctx_with(Arc::clone(&msg)),
            stub_factory(Arc::clone(&script)),
        );
        let a = svc.insert_session(
            "pi-1".into(),
            PathBuf::from("/p"),
            Box::new(StubSession::new(Arc::clone(&script))),
        );
        svc.dispatch(Envelope::new(
            Route::Instance(InstanceId(1)),
            Address::instance(InstanceId(77)),
            KIND_WATCH,
            Payload::new(WatchReq),
        ));
        script.lock().expect("script").inject_output();

        assert!(svc.start().is_ok(), "start 起状态轮询");
        // 驱动 runtime 130ms: 首拍(立即)已跳过, 50/100ms 两拍应已发
        rt.block_on(async { tokio::time::sleep(Duration::from_millis(130)).await });

        let ticks: Vec<Envelope> = msg
            .sent()
            .into_iter()
            .filter(|e| e.kind == KIND_STATUS_TICK)
            .collect();
        assert!(!ticks.is_empty(), "循环在 50ms 拍点自寻址 (130ms ≥1 拍)");

        let env = ticks[0].clone();
        {
            let fut = svc.handle(env); // handle 内同步 dispatch → tick
            drop(fut);
        }
        assert_eq!(
            svc.session_status(a),
            Some(SessionStatus::Running),
            "status.tick 驱动状态推导 (saw_event 经注入置位)"
        );
    }

    /// task 2.1 验证: Starting → Running (首帧字节) → Exited (io 终止)，
    /// 且 tick 产出帧字节、无字节时零帧零变化。
    #[test]
    fn status_transitions_on_output_and_io_end() {
        let script = Arc::new(Mutex::new(StubScript::default()));
        let mut svc = AgentService::with_factory(
            test_ctx(InstanceId(3)),
            stub_factory(Arc::clone(&script)),
        );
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
        let mut svc = AgentService::with_factory(
            test_ctx(InstanceId(13)),
            stub_factory(Arc::clone(&script)),
        );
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
    /// close): close ask → 配对表清理 → `io.shutdown()` 杀 pi →
    /// `sessions_changed` → GUI 按快照差量丢组件实体。本测钉服务侧三环
    /// 一次贯通: 配对表条目随 close 摘除、io shutdown 发生、投影快照
    /// 已移除该会话 (GUI retain 的输入)。
    #[test]
    fn close_chain_cleans_pairing_table_and_shuts_io() {
        use crate::contract::{KIND_SESSIONS_CHANGED, SessionsChanged};
        use crate::pairing;

        let script = Arc::new(Mutex::new(StubScript::default()));
        let msg = Arc::new(TestMessaging::new(InstanceId(13)));
        let mut svc = AgentService::with_factory(
            test_ctx_with(Arc::clone(&msg)),
            stub_factory(Arc::clone(&script)),
        );
        let a = svc.insert_session(
            "pi-1".into(),
            PathBuf::from("/p1"),
            Box::new(StubSession::new(Arc::clone(&script))),
        );

        // 配对登记 (attach 成功路径的表效应; 桩后端 attach 不可 —— 直登)
        let sink = pairing::spawn_sink(a);
        svc.attachments.register(a, &sink).expect("首挂登记");
        assert!(svc.attachments.is_live(a), "配对在场");

        // watch → 冷启动快照
        svc.dispatch(Envelope::new(
            Route::Instance(InstanceId(1)),
            Address::instance(InstanceId(77)),
            KIND_WATCH,
            Payload::new(WatchReq),
        ));
        let count_changes = |msg: &TestMessaging| {
            msg.sent()
                .iter()
                .filter(|e| e.kind == KIND_SESSIONS_CHANGED)
                .count()
        };
        assert_eq!(count_changes(&msg), 1, "watch 冷启动快照");

        // close ask (链第 1 环)
        svc.dispatch(ctrl_env(KIND_CLOSE, Payload::new(CloseReq(a)), 1));
        assert_eq!(last_reply::<CloseOk>(&msg, 1), Ok(CloseOk), "close 回执");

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

        // sessions_changed (链第 4 环) → 快照差量丢组件的输入 (链第 5 环,
        // GUI 侧 components/sinks retain —— 快照已无该行)
        assert_eq!(count_changes(&msg), 2, "close 推第 2 条投影");
        let envs = msg.sent();
        let view = envs
            .iter()
            .filter(|e| e.kind == KIND_SESSIONS_CHANGED)
            .last()
            .expect("最后一条投影")
            .downcast::<SessionsChanged>()
            .expect("SessionsChanged 载荷")
            .0
            .clone();
        assert!(
            view.sessions.iter().all(|s| s.id != a),
            "快照已无该会话 — GUI 按快照差量丢组件实体的输入"
        );

        drop(sink);
    }

    #[test]
    fn session_view_carries_full_snapshot_and_active() {
        let script = Arc::new(Mutex::new(StubScript::default()));
        let mut svc = AgentService::with_factory(
            test_ctx(InstanceId(4)),
            stub_factory(Arc::clone(&script)),
        );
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
