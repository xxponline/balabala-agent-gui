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
    AssetEvents, AssetRegistration, AssetState, CrashProbe, GetState, ModuleRegistration,
    ProjectRegistration, TreeChanged, WatchReq,
};
use crate::service::{AssetService, Fill, Gate, spawn_service};
use app_core::kameo::actor::{ActorRef, PreparedActor};
use app_core::kameo::error::ActorStopReason;
use app_core::kameo::mailbox;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

/// 捕获型推口（同步断言面）。
struct Probe(Mutex<Vec<TreeChanged>>);

impl AssetEvents for Probe {
    fn push_tree(&self, event: TreeChanged) {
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
    app_core::tokio::task::JoinHandle<
        std::result::Result<(AssetService, ActorStopReason), app_core::kameo::error::PanicError>,
    >,
) {
    let pair = mailbox::bounded::<AssetService>(cap);
    let prepared = PreparedActor::new(pair);
    let me = prepared.actor_ref().clone();
    let svc = if wire_self {
        AssetService::with_bound_self(me.clone(), svc)
    } else {
        svc
    };
    (me, app_core::tokio::spawn(prepared.run(svc)))
}

// ---------------- task 1.1: fail-fast 有界信箱 ----------------

/// 信箱满 → **即刻失败**（不背压等待, design D4）；消息带回可重试；
/// 放行后积压照清（有界不是死锁）。
#[app_core::tokio::test(crate = "app_core::tokio")]
async fn bounded_mailbox_fails_fast_when_full() {
    let (tx, rx) = app_core::tokio::sync::oneshot::channel();
    let svc = AssetService::new().with_gate(rx);
    let (me, _run) = spawn_actor(4, false, svc);

    // handler park 在 Gate 上 → 后续消息全部积压
    me.tell(Gate).try_send().expect("首条必达");
    app_core::tokio::time::sleep(Duration::from_millis(20)).await;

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
        app_core::tokio::time::sleep(Duration::from_millis(5)).await;
    }
    assert!(me.is_alive(), "fail-fast 不得杀死 actor");
    let snap = me.ask(GetState).await.unwrap();
    assert_eq!(snap.state, AssetState::Empty);
}

/// 未启动/已停的 actor：try_send 同样立即失败（Disconnected）。
#[app_core::tokio::test(crate = "app_core::tokio")]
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
#[app_core::tokio::test(crate = "app_core::tokio")]
async fn actor_panic_is_terminal_not_restarted() {
    let (me, run) = spawn_actor(4, false, AssetService::new());
    me.ask(GetState).await.unwrap(); // 确认已 available
    me.tell(CrashProbe).try_send().unwrap();

    let out = app_core::tokio::time::timeout(Duration::from_secs(2), run)
        .await
        .expect("actor 任务应随 panic 收敛")
        .expect("tokio join");
    // 终态判据两路合一: kameo 收敛为 Ok(Panicked) 或任务级 panic 穿回 —
    // 两者都证明"崩溃即终态"且不会自动复活。
    let terminal = match out {
        Ok((_, reason)) => matches!(reason, ActorStopReason::Panicked(_)),
        Err(panic) => panic.is_panic(),
    };
    assert!(
        terminal,
        "handler panic 必须是终态 (Panicked 或任务级 panic)"
    );
    assert!(
        !me.is_alive(),
        "崩溃后不得自动复活 (D3: 恢复只经 Supervisor)"
    );
    assert!(
        me.tell(Fill(9)).try_send().is_err(),
        "死 actor 后续消息必须立即失败"
    );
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
#[app_core::tokio::test(crate = "app_core::tokio", flavor = "multi_thread", worker_threads = 2)]
async fn typed_watch_register_chain_end_to_end() {
    let dir = temp_project_dir("chain");
    let (me, _run) = spawn_actor(64, true, AssetService::new());
    let p = probe();
    me.tell(WatchReq { vm: p.clone() }).try_send().unwrap();
    // 握手即推当前快照 (旧 watch 臂逐字; bootstrap "订阅时序补给" 的等价物)
    app_core::tokio::time::timeout(Duration::from_secs(2), async {
        loop {
            if p.count() >= 1 {
                break;
            }
            app_core::tokio::time::sleep(Duration::from_millis(5)).await;
        }
    })
    .await
    .expect("握手即推当前快照");
    assert_eq!(
        p.last().unwrap().0.state,
        AssetState::Empty,
        "握手推的是当前态"
    );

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

    app_core::tokio::time::timeout(Duration::from_secs(5), async {
        loop {
            if matches!(p.last(), Some(c) if matches!(c.0.state, AssetState::Forest { .. })) {
                break;
            }
            app_core::tokio::time::sleep(Duration::from_millis(10)).await;
        }
    })
    .await
    .expect("枚举结果回投落地并推送");
    let landed = p.last().unwrap().0;
    assert_eq!(landed.generation, 2, "失效 +1 落地 +1");

    // 重复输入 → 零发布 (spec 逐字)
    let before = p.count();
    let again = me
        .ask(AssetRegistration {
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

// ---------------- change retire-router-vml 2.1: 直起面 ----------------

/// 直起成功 → 句柄可用（typed ask 往返）；未崩溃 → `on_crash` 不触发
/// （正常停 / kill 同样零动作）。
#[app_core::tokio::test(crate = "app_core::tokio")]
async fn spawn_service_yields_usable_handle() {
    let handle = app_core::tokio::runtime::Handle::current();
    let (tx, mut rx) = app_core::tokio::sync::oneshot::channel::<()>();
    let me = spawn_service(&handle, move || {
        let _ = tx.send(());
    })
    .expect("直起成功");
    me.ask(GetState).await.expect("句柄可用: typed ask 往返");
    assert!(rx.try_recv().is_err(), "正常运行不得触发 on_crash");

    me.kill(); // 正常停 (kill) —— 同样零动作
    app_core::tokio::time::sleep(Duration::from_millis(50)).await;
    assert!(rx.try_recv().is_err(), "正常停止不得触发 on_crash");
}

/// 崩溃注入 → `on_crash` 回调必达 + 终态不复活
/// （`Supervisor-only recovery`: 只上报不拉起, D4）。
#[app_core::tokio::test(crate = "app_core::tokio")]
async fn spawn_service_reports_crash_via_callback() {
    let handle = app_core::tokio::runtime::Handle::current();
    let (tx, rx) = app_core::tokio::sync::oneshot::channel::<()>();
    let me = spawn_service(&handle, move || {
        let _ = tx.send(());
    })
    .expect("直起成功");
    me.ask(GetState).await.expect("句柄可用");
    me.tell(CrashProbe).try_send().expect("崩溃注入受理");

    app_core::tokio::time::timeout(Duration::from_secs(2), rx)
        .await
        .expect("崩溃 → on_crash 必达")
        .expect("回调已发");
    assert!(
        !me.is_alive(),
        "崩溃即终态, 无自动复活 (Supervisor-only recovery)"
    );
}
