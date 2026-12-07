//! actor 通路验证（change asset-kameo-actor-pilot 组 1/2 的钉子）。
//!
//! - **fail-fast 信箱**（task 1.1 / design D4）：满即失败、不等待、消息
//!   带回；放行后积压照清 —— 有界 ≠ 死锁。
//! - **监督分工**（task 1.2 / design D3）：handler panic 是**终态**
//!   （`ActorStopReason::Panicked`），无自动复活；适配壳把死讯重放为
//!   driver 任务 panic（= 既有 monitor JoinErr → supervisor `Crash` 的入口）。
//! - **typed 链路端到端**（task 2.1/2.3）：真实 actor 上 watch 握手 →
//!   register ask → 事件落推口。

use crate::contract::{
    AssetRegistration, AssetState, GetState, ModuleRegistration, CrashProbe, ProjectRegistration,
    PushPort, TreeChanged, VmHandle, WatchReq,
};
use crate::service::{asset_actor_for, asset_service_factory, AssetService, Fill, Gate};
use kameo::actor::{ActorRef, PreparedActor};
use kameo::error::ActorStopReason;
use kameo::mailbox;
use service_core::{Address, Envelope, Payload, RuntimeToken, ServiceCtx};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

/// 捕获型推口（同步断言面）。
struct Probe(Mutex<Vec<TreeChanged>>);

impl PushPort for Probe {
    fn push(&self, event: TreeChanged) {
        self.0.lock().expect("probe poisoned").push(event);
    }
}

impl Probe {
    fn handle(self) -> Arc<Self> {
        Arc::new(self)
    }
    fn count(&self) -> usize {
        self.0.lock().expect("probe poisoned").len()
    }
    fn last(&self) -> Option<TreeChanged> {
        self.0.lock().expect("probe poisoned").last().cloned()
    }
}

fn probe() -> Arc<Probe> {
    Probe(Mutex::new(Vec::new())).handle()
}

/// 真实起一个 actor（工厂同款裸 prepare；`wire_self` 注入自身引用 ——
/// 枚举回投链在位）。
fn spawn_actor(
    cap: usize,
    wire_self: bool,
    svc: AssetService,
) -> (
    ActorRef<AssetService>,
    tokio::task::JoinHandle<std::result::Result<(AssetService, ActorStopReason), kameo::error::PanicError>>,
) {
    let pair = mailbox::bounded::<AssetService>(cap);
    let prepared = PreparedActor::new(pair);
    let me = prepared.actor_ref().clone();
    let svc = if wire_self {
        AssetService::with_bound_self(me.clone(), svc)
    } else {
        svc
    };
    (me, tokio::spawn(prepared.run(svc)))
}

// ---------------- task 1.1: fail-fast 有界信箱 ----------------

/// 信箱满 → **即刻失败**（不背压等待, design D4）；消息带回可重试；
/// 放行后积压照清（有界不是死锁）。
#[tokio::test]
async fn bounded_mailbox_fails_fast_when_full() {
    let (tx, rx) = tokio::sync::oneshot::channel();
    let svc = AssetService::new().with_gate(rx);
    let (me, _run) = spawn_actor(4, false, svc);

    // handler park 在 Gate 上 → 后续消息全部积压
    me.tell(Gate).try_send().expect("首条必达");
    tokio::time::sleep(Duration::from_millis(20)).await;

    let start = Instant::now();
    let mut accepted = 0;
    let err = loop {
        match me.tell(Fill(accepted)).try_send() {
            Ok(()) => {
                accepted += 1;
                assert!(accepted < 64, "有界信箱必须很快拒绝（cap=4）");
            }
            Err(e) => break e,
        }
    };
    let waited = start.elapsed();
    assert!(
        waited < Duration::from_millis(50),
        "满信箱不得等待: {waited:?} (fail-fast, design D4)"
    );
    assert!(accepted >= 2, "容量内必须收得下 (cap=4 实际收 {accepted})");
    let msg = err.msg().expect("MailboxFull 把消息带回（观测面可重试）");
    drop(msg);

    // 放行 gate: 积压清空、actor 存活、后续可达
    drop(tx);
    for _ in 0..200 {
        if me.ask(GetState).await.is_ok() {
            break;
        }
        tokio::time::sleep(Duration::from_millis(5)).await;
    }
    assert!(me.is_alive(), "fail-fast 不得杀死 actor");
    let snap = me.ask(GetState).await.unwrap();
    assert_eq!(snap.state, AssetState::Empty);
}

/// 未启动/已停的 actor：try_send 同样立即失败（Disconnected）。
#[tokio::test]
async fn stopped_actor_send_fails_immediately() {
    let (me, run) = spawn_actor(4, false, AssetService::new());
    // 先发一条让 actor 跑起来, 再优雅停止（消完积压）
    me.ask(GetState).await.unwrap();
    me.stop_gracefully().await.unwrap();
    let _ = run.await;
    let t = Instant::now();
    let err = me.tell(Fill(1)).try_send().expect_err("已停 actor 必拒");
    assert!(t.elapsed() < Duration::from_millis(50));
    assert!(!me.is_alive());
    let _ = err;
}

// ---------------- task 1.2: 监督分工 ----------------

/// handler panic = **终态**：`Panicked` 停止原因、无自动复活（kameo 不挂
/// supervision 链, design D3）。
#[tokio::test]
async fn actor_panic_is_terminal_not_restarted() {
    let (me, run) = spawn_actor(4, false, AssetService::new());
    me.ask(GetState).await.unwrap(); // 确认已 available
    me.tell(CrashProbe).try_send().unwrap();

    let out = tokio::time::timeout(Duration::from_secs(2), run)
        .await
        .expect("actor 任务应随 panic 收敛")
        .expect("tokio join");
    // 终态判据两路合一: kameo 收敛为 Ok(Panicked) 或任务级 panic 穿回 —
    // 两者都证明"崩溃即终态"且不会自动复活。
    let terminal = match out {
        Ok((_, reason)) => matches!(reason, ActorStopReason::Panicked(_)),
        Err(panic) => panic.is_panic(),
    };
    assert!(terminal, "handler panic 必须是终态 (Panicked 或任务级 panic)");
    assert!(!me.is_alive(), "崩溃后不得自动复活 (D3: 恢复只经 Supervisor)");
    assert!(
        me.tell(Fill(9)).try_send().is_err(),
        "死 actor 后续消息必须立即失败"
    );
}

/// 适配壳把 actor 死讯**重放**为 driver 任务 panic —— 即既有
/// **上报接缝**（task 1.2 的 asset 侧半边）：工厂把 actor 生命周期交
/// `Messaging::spawn_task` —— 该 future 在 actor panic 时**自身 panic**
/// （= 真实 `ServiceHandle::spawn_task` 里 `watch_for_crash` 观察的
/// JoinErr 入口；supervisor 落 `error` 的端到端半边由 service-manager
/// flow_tests 的 `task_1_2_*` 用真实 manager 钉死）。
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn factory_report_task_panics_on_actor_death() {
    let cap = Arc::new(Capture::default());
    let id = service_core::InstanceId(555);
    let ctx = ServiceCtx {
        instance: id,
        service: "asset".to_string().into(),
        messaging: cap.clone(),
        runtime_token: Arc::new(RtToken(tokio::runtime::Handle::current())),
        log: Default::default(),
    };
    let mut adapter = asset_service_factory(ctx);
    adapter.start().expect("start 即 ok (无外部依赖)");
    let actor = asset_actor_for(id).expect("工厂登记句柄");
    let report = cap.take_task().expect("工厂必须经 spawn_task 交 actor 生命周期");
    let join = tokio::spawn(report);

    // 崩溃注入 (typed tell, 零信封)
    actor.tell(CrashProbe).try_send().unwrap();

    let join_err = tokio::time::timeout(Duration::from_secs(5), join)
        .await
        .expect("上报臂应随 actor 死讯收敛")
        .expect_err("上报 future 必须 panic (→ watch_for_crash 的 JoinErr)");
    assert!(join_err.is_panic(), "须是 panic, 实为 {join_err:?}");
    assert!(!actor.is_alive(), "只上报, 不自动拉起 (D3/D7)");
}

/// 捕获 `spawn_task` 投递的 actor 生命周期 future（真实 ServiceHandle 的
/// spawn_task 会把它交给层 runtime + `watch_for_crash` 监视）。
#[derive(Default)]
struct Capture {
    tasks: Mutex<Vec<service_core::TaskFuture>>,
}

impl Capture {
    fn take_task(&self) -> Option<service_core::TaskFuture> {
        self.tasks.lock().expect("capture poisoned").pop()
    }
}

impl service_core::Messaging for Capture {
    fn instance_id(&self) -> service_core::InstanceId {
        service_core::InstanceId(0)
    }
    fn self_address(&self) -> Address {
        Address::instance(service_core::InstanceId(0))
    }
    fn tell(&self, _env: Envelope) -> Result<(), service_core::RouteError> {
        Ok(())
    }
    fn call(&self, _env: Envelope) -> service_core::CallFuture {
        Box::pin(std::future::ready(Err(service_core::RouteError::NoSuchRoute)))
    }
    fn reply(
        &self,
        _req: &Envelope,
        _kind: &'static str,
        _payload: Payload,
    ) -> Result<(), service_core::RouteError> {
        Ok(())
    }
    fn reject(&self, _env: &Envelope) -> Result<(), service_core::RouteError> {
        Ok(())
    }
    fn spawn_task(&self, fut: service_core::TaskFuture) {
        self.tasks.lock().expect("capture poisoned").push(fut);
    }
}

/// runtime_token 载体的真实句柄在位时工厂可用（旧
/// `factory_instance_starts_on_a_real_runtime` 的继任）。
#[tokio::test]
async fn factory_requires_and_uses_host_runtime() {
    let id = service_core::InstanceId(556);
    let cap = Arc::new(Capture::default());
    let ctx = ServiceCtx {
        instance: id,
        service: "asset".to_string().into(),
        messaging: cap.clone(),
        runtime_token: Arc::new(RtToken(tokio::runtime::Handle::current())),
        log: Default::default(),
    };
    let mut adapter = asset_service_factory(ctx);
    assert!(adapter.start().is_ok());
    // 真实 ServiceHandle 的 spawn_task 即"交层 runtime 驱动"; 这里手动代跑
    let _drive = tokio::spawn(cap.take_task().expect("actor 生命周期已交 spawn_task"));
    let actor = asset_actor_for(id).expect("装载期登记");
    let snap = actor.ask(GetState).await.unwrap();
    assert_eq!(snap.state, AssetState::Empty);
    // 适配壳 drop = 实例离场: 句柄摘除 + actor 停 (unload 语义, D8)
    drop(adapter);
    tokio::time::sleep(Duration::from_millis(30)).await;
    assert!(asset_actor_for(id).is_none(), "drop 即摘句柄");
    assert!(!actor.is_alive(), "适配壳离场不得留活 actor");
}

/// `ServiceCtx::runtime_token` 的 asset-service 侧载体（与
/// service-manager::HostHandle 同布局; core 不依赖 tokio 故走裸指针）。
struct RtToken(tokio::runtime::Handle);

impl RuntimeToken for RtToken {
    fn handle_ptr(&self) -> *const () {
        &self.0 as *const tokio::runtime::Handle as *const ()
    }
}

// ---------------- task 2.1/2.3: typed 链路端到端 ----------------

fn temp_project_dir(tag: &str) -> std::path::PathBuf {
    let dir = std::env::temp_dir().join(format!("asset-actor-{tag}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(dir.join("main.rs"), "fn main() {}").unwrap();
    dir
}

/// 真实 actor 上: watch 握手（typed `WatchReq` 携推口）→ 握手即推当前
/// 快照；register ask = future 直答（无 corr 台账）→ 枚举落地后推口收到
/// Forest。
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn typed_watch_register_chain_end_to_end() {
    let dir = temp_project_dir("chain");
    let (me, _run) = spawn_actor(64, true, AssetService::new());
    let p = probe();
    me.tell(WatchReq {
        vm: VmHandle(p.clone()),
    })
    .try_send()
    .unwrap();
    // 握手即推当前快照 (旧 watch 臂逐字; bootstrap "订阅时序补给" 的等价物)
    tokio::time::timeout(Duration::from_secs(2), async {
        loop {
            if p.count() >= 1 {
                break;
            }
            tokio::time::sleep(Duration::from_millis(5)).await;
        }
    })
    .await
    .expect("握手即推当前快照");
    assert_eq!(p.last().unwrap().0.state, AssetState::Empty, "握手推的是当前态");

    // register ask — 在途期间回执先行 (Empty + 失效), 枚举落地再推 Forest
    let reg = AssetRegistration {
        workspace_dir: dir.clone(),
        projects: vec![ProjectRegistration {
            name: "p".into(),
            root: dir.clone(),
            is_git: false,
            modules: vec![ModuleRegistration {
                name: "p".into(),
                root: dir.clone(),
                children: Vec::new(),
            }],
        }],
    };
    // ask = future 直答; OpError 经 SendError::HandlerError 扁平化回传
    let snap = me.ask(reg).await.expect("register 成功");
    assert_eq!(snap.state, AssetState::Empty, "回执时枚举尚在途");
    assert!(p.count() >= 2, "握手一条 + 失效一条");

    tokio::time::timeout(Duration::from_secs(5), async {
        loop {
            if matches!(p.last(), Some(c) if matches!(c.0.state, AssetState::Forest { .. })) {
                break;
            }
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
    })
    .await
    .expect("枚举结果回投落地并推送");
    let landed = p.last().unwrap().0;
    assert_eq!(landed.generation, 2, "失效 +1 落地 +1");

    // 重复输入 → 零发布 (spec 逐字)
    let before = p.count();
    let again = me.ask(AssetRegistration {
        workspace_dir: dir.clone(),
        projects: vec![ProjectRegistration {
            name: "p".into(),
            root: dir.clone(),
            is_git: false,
            modules: vec![ModuleRegistration {
                name: "p".into(),
                root: dir.clone(),
                children: Vec::new(),
            }],
        }],
    })
    .await
    .expect("重复注册也须回执 (跳过不等于不回)");
    assert_eq!(again.generation, landed.generation, "输入未动代数");
    assert_eq!(p.count(), before, "输入未变不得发布");

    let _ = std::fs::remove_dir_all(&dir);
}
