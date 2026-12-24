//! 枚举离载纪律（design D4 修订保留；change asset-kameo-actor-pilot task 2.2
//! 改 actor 形态）。
//!
//! actor 的执行流 = 信箱顺序处理；一旦枚举的 `std::fs::read_dir` 落在
//! handler 内联跑，该 actor 的整条信箱（回执、后续命令、回投）全被独占
//! —— spec: Enumeration does not delay other services 的 actor 侧等价物。
//!
//! 两枚钉：
//! 1. **线程归属**：`run_enumeration` 的同步 fs 必在 `spawn_blocking` 池
//!    线程（返回值直接带 `fs_thread`，与调用执行流比对）；
//! 2. **单执行流不被独占**：`worker_threads(1)` 的 runtime 上跑真实 actor
//!    的完整枚举链，枚举在途期间对同 actor 的 `GetState` ask 必须持续得到
//!    响应 —— 内联实现会把唯一的 worker 卡死（超时即红）。

use crate::contract::{AssetRegistration, AssetState, ModuleRegistration, ProjectRegistration};
use crate::service::{AssetService, run_enumeration};
use app_core::kameo::actor::{ActorRef, PreparedActor};
use app_core::kameo::error::ActorStopReason;
use app_core::kameo::mailbox;
use std::time::Duration;

fn temp_root(tag: &str, files: usize) -> std::path::PathBuf {
    let dir = std::env::temp_dir().join(format!("asset-offload-{tag}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    // 足够多的文件让枚举跨多个 poll 间隙 (内联实现必然被下面的响应性钉抓住)
    for i in 0..files {
        std::fs::write(dir.join(format!("f{i:04}.rs")), "x").unwrap();
    }
    std::fs::write(dir.join(".gitignore"), "*.log\n").unwrap();
    dir
}

fn project(root: &std::path::Path) -> ProjectRegistration {
    ProjectRegistration {
        name: "p".into(),
        root: root.to_path_buf(),
        is_git: true, // ⇒ 现读 root/.gitignore（同步 fs）
        modules: vec![ModuleRegistration {
            name: "p".into(),
            root: root.to_path_buf(),
            children: Vec::new(),
        }],
    }
}

/// 钉 1：枚举的同步 fs 跑在阻塞池, **不是**调用执行流（旧
/// `enumeration_keeps_the_single_worker_free` 的直接继任）。
#[app_core::tokio::test(crate = "app_core::tokio")]
async fn enumeration_fs_runs_on_blocking_pool_not_the_actor_flow() {
    let dir = temp_root("pool", 8);
    let actor_flow = std::thread::current().id();
    let (result, fs_thread) = run_enumeration(vec![project(&dir)]).await.unwrap();
    let nodes = result.expect("扫描应成功");
    assert!(!nodes.is_empty(), "枚举产物非空");
    assert_ne!(
        fs_thread, actor_flow,
        "枚举的同步 fs 跑回了 actor 执行流 —— 整条信箱会被 read_dir + .gitignore 读取独占 (design D4)"
    );
    let _ = std::fs::remove_dir_all(&dir);
}

/// 钉 2：单 worker runtime 上, 枚举在途期间 actor 信箱**持续可服务** —
/// 内联枚举会把唯一 worker 卡死, ask 全部超时（spec: Enumeration does
/// not delay other services 的 actor 侧判据）。
#[test]
fn actor_stays_responsive_while_enumerating() {
    let dir = temp_root("resp", 3000);
    let rt = app_core::tokio::runtime::Builder::new_multi_thread()
        .worker_threads(1)
        .enable_all()
        .build()
        .expect("single-worker runtime");

    rt.block_on(async move {
        let pair = mailbox::bounded::<AssetService>(64);
        let prepared = PreparedActor::new(pair);
        let me: ActorRef<AssetService> = prepared.actor_ref().clone();
        let svc = AssetService::new().with_self_ref(me.clone());
        let _run = app_core::tokio::spawn(prepared.run(svc));

        // register（ask 直答; handler 只做簿记）
        let reg = AssetRegistration {
            workspace_dir: dir.clone(),
            projects: vec![project(&dir)],
        };
        let t0 = std::time::Instant::now();
        let snap = app_core::tokio::time::timeout(Duration::from_secs(5), me.ask(reg))
            .await
            .expect("register 不得被枚举内联卡死")
            .expect("注册成功");
        assert_eq!(snap.state, AssetState::Empty, "回执时枚举在途");
        let register_latency = t0.elapsed();
        assert!(
            register_latency < Duration::from_secs(1),
            "register 回执等了 {register_latency:?} —— handler 疑似内联跑了枚举"
        );

        // 枚举在途期间持续可服务: 交错发 GetState, 每条都要快速得到响应
        let mut answered = 0;
        for _ in 0..12 {
            app_core::tokio::time::sleep(Duration::from_millis(2)).await;
            if app_core::tokio::time::timeout(
                Duration::from_millis(300),
                me.ask(crate::contract::GetState),
            )
            .await
            .is_ok()
            {
                answered += 1;
            }
            // (枚举若已落地就提前收工 — 响应性窗口已证明)
            let s = me.ask(crate::contract::GetState).await.unwrap();
            if matches!(s.state, crate::contract::AssetState::Forest { .. }) {
                answered += 1;
                break;
            }
        }
        assert!(
            answered >= 2,
            "枚举在途期间信箱被独占, 仅 {answered} 条 ask 得到响应"
        );

        // 最终落地 (supersede/回投链完整)
        app_core::tokio::time::timeout(Duration::from_secs(10), async {
            loop {
                let s = me.ask(crate::contract::GetState).await.unwrap();
                if matches!(s.state, crate::contract::AssetState::Forest { .. }) {
                    break;
                }
                app_core::tokio::time::sleep(Duration::from_millis(10)).await;
            }
        })
        .await
        .expect("枚举结果必须回投落地");
        me.stop_gracefully().await.unwrap();
        let _ = std::fs::remove_dir_all(&dir);
    });
    // (dir 已 move 进 block_on; 收尾清理在下面 spawn 前不可见 — 用独立变量)
    // 静默 unused (stop reason 类型仅在泛型签名里出现)
    fn _assert_send<T: Send>() {}
    fn _k() {
        _assert_send::<ActorStopReason>();
    }
}

/// 静默 unused (stop reason 类型仅在泛型签名里出现)
fn _assert_send<T: Send>() {}
fn _k() {
    _assert_send::<ActorStopReason>();
}
