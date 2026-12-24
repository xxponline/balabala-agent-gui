//! VM actor 用例（clean-batch task 3.4 验收面）—— 无窗口、无 gpui。

use super::*;
use crate::contract::{IndexChanged, IndexSnapshot, LuaEvents};
use crate::service::LuaIndexService;
use crate::types::{IndexPhase, IndexStatus};
use app_core::kameo::actor::PreparedActor;
use app_core::kameo::mailbox;

fn temp_root(tag: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("lua-vm-{tag}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(dir.join("lib.lua"), "function vm_fn()\nend\n").unwrap();
    dir
}

fn service_actor() -> ActorRef<LuaIndexService> {
    let pair = mailbox::bounded::<LuaIndexService>(crate::service::SERVICE_MAILBOX_BOUND);
    let prepared = PreparedActor::new(pair);
    let me = prepared.actor_ref().clone();
    let svc = LuaIndexService::new().with_self_ref(me.clone());
    let _join = prepared.spawn(svc);
    me
}

fn bridged_domain() -> LuaDomain {
    let _guard = vm_runtime().enter();
    let svc = service_actor();
    let dom = LuaDomain::spawn(Some(svc));
    drop(_guard);
    dom
}

async fn wait_until(mut cond: impl FnMut() -> bool, secs: u64) -> bool {
    let deadline = std::time::Instant::now() + Duration::from_secs(secs);
    loop {
        if cond() {
            return true;
        }
        if std::time::Instant::now() >= deadline {
            return false;
        }
        app_core::tokio::time::sleep(Duration::from_millis(5)).await;
    }
}

fn snap(phase: IndexPhase) -> IndexChanged {
    IndexChanged(IndexSnapshot {
        status: IndexStatus {
            roots: vec![],
            file_count: 0,
            elapsed_ms: None,
            phase,
            error: None,
        },
        diagnostics: Arc::from(Vec::new().into_boxed_slice()),
    })
}

/// 注入命令 → 服务推送 → 快照版本递增、索引镜像落位。
#[app_core::tokio::test(crate = "app_core::tokio", flavor = "multi_thread", worker_threads = 2)]
async fn set_roots_command_lands_versioned_snapshot() {
    let dir = temp_root("roots");
    let dom = bridged_domain();
    assert!(dom.snapshot().is_none(), "起点无快照");
    assert!(dom.set_roots(vec![dir.clone()]), "命令受理");
    assert!(
        wait_until(|| dom.view().is_some(), 5).await,
        "注入后必有推送"
    );
    assert!(dom.version() >= 1);
    assert!(
        wait_until(
            || dom
                .view()
                .is_some_and(|v| v.status.phase == IndexPhase::Idle),
            30
        )
        .await,
        "索引落定经推送到达"
    );
    let _ = std::fs::remove_dir_all(&dir);
}

/// 搜索命令 → 命中落镜像（query 回显）。
#[app_core::tokio::test(crate = "app_core::tokio", flavor = "multi_thread", worker_threads = 2)]
async fn search_command_lands_hits() {
    let dir = temp_root("search");
    let dom = bridged_domain();
    dom.set_roots(vec![dir.clone()]);
    assert!(
        wait_until(
            || dom
                .view()
                .is_some_and(|v| v.status.phase == IndexPhase::Idle),
            30
        )
        .await
    );
    assert!(dom.search("vm_fn".into()));
    assert!(
        wait_until(
            || dom
                .hits()
                .is_some_and(|(q, h)| q == "vm_fn" && !h.is_empty()),
            5
        )
        .await,
        "搜索命中落镜像"
    );
    let _ = std::fs::remove_dir_all(&dir);
}

/// 注入超时 → 效果消息点名（spec: naming the operation）+ 观测计数。
#[app_core::tokio::test(crate = "app_core::tokio", flavor = "multi_thread", worker_threads = 2)]
async fn inject_timeout_emits_named_effect() {
    let _guard = vm_runtime().enter();
    let (svc, _gate) = LuaIndexService::spawn_bridged_gated();
    let dom = LuaDomain::spawn(Some(svc.clone()));
    drop(_guard);
    svc.tell(crate::service::Gate)
        .try_send()
        .expect("空信箱必达");
    *dom.shared.ask_timeout.lock().unwrap() = Some(Duration::ZERO);
    assert!(dom.set_roots(vec![temp_root("timeout")]));
    assert!(
        wait_until(
            || dom.take_effects().iter().any(|e| matches!(e, LuaEffect::Notice(t) if t.contains("注入失败") && t.contains("超时"))),
            5
        )
        .await,
        "超时必产生点名效果"
    );
    assert!(dom.counters().ask_timeouts >= 1);
}

/// 搜索失败静默（spec: no error is shown）：服务缺位 → 无命中、无效果。
#[app_core::tokio::test(crate = "app_core::tokio", flavor = "multi_thread", worker_threads = 2)]
async fn search_failure_is_silent() {
    let _guard = vm_runtime().enter();
    let dom = LuaDomain::spawn(None);
    drop(_guard);
    assert!(dom.search("anything".into()));
    app_core::tokio::time::sleep(Duration::from_millis(100)).await;
    assert!(dom.hits().is_none(), "缺位不落命中");
    assert!(dom.take_effects().is_empty(), "搜索失败不回显");
}

/// 注入服务缺位 → 点名效果（同步失败也可见）。
#[app_core::tokio::test(crate = "app_core::tokio", flavor = "multi_thread", worker_threads = 2)]
async fn inject_without_service_names_failure() {
    let _guard = vm_runtime().enter();
    let dom = LuaDomain::spawn(None);
    drop(_guard);
    assert!(dom.set_roots(vec![temp_root("nosvc")]));
    assert!(
        wait_until(
            || dom
                .take_effects()
                .iter()
                .any(|e| matches!(e, LuaEffect::Notice(t) if t.contains("注入失败"))),
            3
        )
        .await,
        "缺位必点名"
    );
}

/// wake 两道门：burst 推送皆发布；决策后再落版不丢。
#[app_core::tokio::test(crate = "app_core::tokio", flavor = "multi_thread", worker_threads = 2)]
async fn version_gates_coalesce_without_loss() {
    let dom = bridged_domain();
    LuaEvents::on_index_changed(
        &crate::vm::VmEvents(dom.vm.clone()),
        snap(IndexPhase::InProgress),
    );
    LuaEvents::on_index_changed(&crate::vm::VmEvents(dom.vm.clone()), snap(IndexPhase::Idle));
    assert!(
        wait_until(|| dom.version() >= 2, 5).await,
        "burst 两版皆发布"
    );
    let decided = dom.version();
    LuaEvents::on_index_changed(&crate::vm::VmEvents(dom.vm.clone()), snap(IndexPhase::Idle));
    assert!(wait_until(|| dom.version() > decided, 5).await);
    let painted = dom.snapshot().unwrap();
    assert!(painted.version >= decided);
    assert_eq!(dom.version(), painted.version);
}

/// fail-fast：VM 信箱满 → 命令立即失败、计数留痕。
#[app_core::tokio::test(crate = "app_core::tokio", flavor = "multi_thread", worker_threads = 2)]
async fn command_send_fails_fast_when_vm_mailbox_full() {
    let _guard = vm_runtime().enter();
    let (svc, _gate) = LuaIndexService::spawn_bridged_gated();
    let dom = LuaDomain::spawn(Some(svc.clone()));
    drop(_guard);
    svc.tell(crate::service::Gate)
        .try_send()
        .expect("空信箱必达");
    *dom.shared.ask_timeout.lock().unwrap() = Some(Duration::from_secs(60));
    let start = std::time::Instant::now();
    let mut accepted = 0;
    while accepted < 4096 {
        if dom.search("flood".into()) {
            accepted += 1;
        } else {
            break;
        }
    }
    assert!(
        accepted >= VM_MAILBOX_BOUND / 2,
        "容量内受理, 实收 {accepted}"
    );
    assert!(start.elapsed() < Duration::from_millis(200), "满即失败");
    assert!(dom.counters().failed_sends >= 1);
}
