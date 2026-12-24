//! actor 通路验证（clean-batch 组 3 的钉子，形态对齐 asset/missive）：
//!
//! - **建库离载不阻塞信箱**（spec: Analysis runs off the UI thread）：
//!   真 actor 上注入后立即 ask 得到 InProgress 直答（建库在阻塞池）。
//! - **fail-fast 有界信箱**：满即失败、不等待、消息带回。
//! - **typed 链路端到端**：watch → 注入 → 推送落推口 → 搜索 ask 直答。

use std::path::PathBuf;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use crate::contract::{GetState, IndexChanged, LuaEvents, SearchReq, SetRootsReq, WatchReq};
use crate::service::{Fill, Gate, LuaIndexService, SERVICE_MAILBOX_BOUND};
use crate::types::IndexPhase;
use app_core::kameo::actor::{ActorRef, PreparedActor};
use app_core::kameo::mailbox;

struct Probe(Mutex<Vec<IndexChanged>>);

impl LuaEvents for Probe {
    fn on_index_changed(&self, event: IndexChanged) {
        self.0.lock().expect("probe poisoned").push(event);
    }
}

fn probe() -> Arc<Probe> {
    Arc::new(Probe(Mutex::new(Vec::new())))
}

fn probe_count(p: &Probe) -> usize {
    p.0.lock().expect("probe poisoned").len()
}

fn spawn_actor() -> ActorRef<LuaIndexService> {
    let pair = mailbox::bounded::<LuaIndexService>(SERVICE_MAILBOX_BOUND);
    let prepared = PreparedActor::new(pair);
    let me = prepared.actor_ref().clone();
    let svc = LuaIndexService::new().with_self_ref(me.clone());
    let _join = prepared.spawn(svc);
    me
}

fn write_fixture_many(tag: &str, n: usize) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("lua-actor-{tag}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(dir.join("m")).expect("mkdir");
    for i in 0..n {
        std::fs::write(
            dir.join(format!("m/f{i:04}.lua")),
            format!("local function bus_actor_sym_{i}()\nend\n"),
        )
        .expect("write");
    }
    dir
}

async fn wait_until(mut cond: impl FnMut() -> bool, secs: u64) -> bool {
    let deadline = Instant::now() + Duration::from_secs(secs);
    loop {
        if cond() {
            return true;
        }
        if Instant::now() >= deadline {
            return false;
        }
        app_core::tokio::time::sleep(Duration::from_millis(5)).await;
    }
}

/// 轮询等待索引落定 Idle（真 actor, 限时）。
async fn wait_idle(me: &ActorRef<LuaIndexService>) -> bool {
    for _ in 0..6000 {
        if let Ok(Ok(snap)) =
            app_core::tokio::time::timeout(Duration::from_millis(50), me.ask(GetState)).await
        {
            if snap.status.phase == IndexPhase::Idle {
                return true;
            }
        }
        app_core::tokio::time::sleep(Duration::from_millis(5)).await;
    }
    false
}

/// spec: Analysis runs off the UI thread —— 注入后建库在阻塞池，
/// 无关 ask 立即直答 InProgress（信箱没被建库独占）。
#[app_core::tokio::test(crate = "app_core::tokio", flavor = "multi_thread", worker_threads = 2)]
async fn build_offload_does_not_stall_mailbox() {
    let me = spawn_actor();
    let dir = write_fixture_many("offload", 200);
    me.ask(SetRootsReq {
        roots: vec![dir.clone()],
    })
    .await
    .expect("注入受理");

    // 建库 ≥ms 级；立即 ask 须直答（非等整轮）。
    let start = Instant::now();
    let snap = me.ask(GetState).await.expect("get_state 直答");
    assert!(
        start.elapsed() < Duration::from_millis(500),
        "get_state 不得等建库: {:?}",
        start.elapsed()
    );
    assert_eq!(
        snap.status.phase,
        IndexPhase::InProgress,
        "建库在途: {snap:?}"
    );

    // 最终落定 Idle + 全量计入。
    assert!(wait_idle(&me).await, "索引须落定");
    let snap = me.ask(GetState).await.unwrap();
    assert_eq!(snap.status.file_count, 200);
    let _ = std::fs::remove_dir_all(&dir);
}

/// 信箱满 → 即刻失败（不背压等待）；消息带回；放行后恢复。
#[app_core::tokio::test(crate = "app_core::tokio")]
async fn bounded_mailbox_fails_fast_when_full() {
    let (tx, rx) = app_core::tokio::sync::oneshot::channel();
    let pair = mailbox::bounded::<LuaIndexService>(4);
    let prepared = PreparedActor::new(pair);
    let me = prepared.actor_ref().clone();
    let svc = LuaIndexService::new().with_gate(rx);
    let _join = prepared.spawn(svc);

    me.tell(Gate).try_send().expect("首条必达");
    app_core::tokio::time::sleep(Duration::from_millis(20)).await;

    let start = Instant::now();
    let mut accepted = 0u32;
    let err = loop {
        match me.tell(Fill(accepted)).try_send() {
            Ok(()) => {
                accepted += 1;
                assert!(accepted < 64, "有界信箱必须很快拒绝 (cap=4)");
            }
            Err(e) => break e,
        }
    };
    assert!(
        start.elapsed() < Duration::from_millis(50),
        "满信箱不得等待"
    );
    assert!(accepted >= 2, "容量内收得下");
    drop(err.msg().expect("MailboxFull 带回消息"));

    drop(tx);
    let mut recovered = false;
    for _ in 0..200 {
        if app_core::tokio::time::timeout(Duration::from_millis(50), me.ask(GetState))
            .await
            .is_ok_and(|r| r.is_ok())
        {
            recovered = true;
            break;
        }
    }
    assert!(recovered, "放行后 ask 恢复");
    assert!(me.is_alive(), "fail-fast 不杀 actor");
}

/// typed 链路：watch → 注入 → 推送落推口 → 搜索 ask 直答命中。
#[app_core::tokio::test(crate = "app_core::tokio", flavor = "multi_thread", worker_threads = 2)]
async fn watch_inject_push_search_end_to_end() {
    let me = spawn_actor();
    let p = probe();
    me.tell(WatchReq { vm: p.clone() })
        .try_send()
        .expect("握手必达");

    let dir = std::env::temp_dir().join(format!("lua-actor-e2e-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(dir.join("lib.lua"), "function e2e_fn()\nend\n").unwrap();

    me.ask(SetRootsReq {
        roots: vec![dir.clone()],
    })
    .await
    .expect("受理");
    assert!(wait_until(|| probe_count(&p) >= 1, 5).await, "注入即推");

    assert!(wait_idle(&me).await, "落定");
    let hits = me
        .ask(SearchReq {
            query: "e2e".into(),
        })
        .await
        .expect("搜索直答");
    assert_eq!(hits.query, "e2e", "query 回显");
    assert!(hits.hits.iter().any(|h| h.name == "e2e_fn"), "命中");
    let _ = std::fs::remove_dir_all(&dir);
}
