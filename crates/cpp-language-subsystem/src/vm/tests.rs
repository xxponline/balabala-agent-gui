//! VM actor 用例（clean-batch task 4.4 验收面）—— 无窗口、无 gpui。

use super::*;
use crate::contract::{CppEvents, IndexChanged, IndexSnapshot};
use crate::service::CppIndexService;
use crate::types::{ClangdSource, IndexPhase, IndexStatus};

fn service_actor(path_override: Option<String>) -> ActorRef<CppIndexService> {
    CppIndexService::spawn_bridged(path_override)
}

fn bridged_domain(path_override: Option<String>) -> CppDomain {
    let _guard = vm_runtime().enter();
    let svc = service_actor(path_override);
    let dom = CppDomain::spawn(Some(svc));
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
            clangd_source: ClangdSource::Unresolved,
            resolution_hint: None,
            configured_dir: None,
        },
        diagnostics: Arc::from(Vec::new().into_boxed_slice()),
    })
}

/// 注入超时 → 效果点名（spec: naming the operation）+ 计数。
#[app_core::tokio::test(crate = "app_core::tokio", flavor = "multi_thread", worker_threads = 2)]
async fn inject_timeout_emits_named_effect() {
    let _guard = vm_runtime().enter();
    let (svc, _gate) = CppIndexService::spawn_bridged_gated();
    let dom = CppDomain::spawn(Some(svc.clone()));
    drop(_guard);
    svc.tell(crate::service::Gate)
        .try_send()
        .expect("空信箱必达");
    *dom.shared.ask_timeout.lock().unwrap() = Some(Duration::ZERO);
    assert!(dom.set_roots(vec![PathBuf::from("/tmp")], None));
    assert!(
        wait_until(
            || dom.take_effects().iter().any(|e| matches!(e, CppEffect::Notice(t) if t.contains("C++ 注入失败") && t.contains("超时"))),
            5
        ).await,
        "超时必点名"
    );
    assert!(dom.counters().ask_timeouts >= 1);
}

/// 配置失败点名（服务缺位）。
#[app_core::tokio::test(crate = "app_core::tokio", flavor = "multi_thread", worker_threads = 2)]
async fn config_without_service_names_failure() {
    let _guard = vm_runtime().enter();
    let dom = CppDomain::spawn(None);
    drop(_guard);
    assert!(dom.set_clangd_path(PathBuf::from("/tmp"), PathBuf::from("/nowhere")));
    assert!(
        wait_until(
            || dom
                .take_effects()
                .iter()
                .any(|e| matches!(e, CppEffect::Notice(t) if t.contains("clangd 配置失败"))),
            3
        )
        .await,
        "缺位必点名"
    );
}

/// 搜索失败静默（spec: no error is shown）。
#[app_core::tokio::test(crate = "app_core::tokio", flavor = "multi_thread", worker_threads = 2)]
async fn search_failure_is_silent() {
    let _guard = vm_runtime().enter();
    let dom = CppDomain::spawn(None);
    drop(_guard);
    assert!(dom.search("anything".into()));
    app_core::tokio::time::sleep(Duration::from_millis(100)).await;
    assert!(dom.hits().is_none(), "缺位不落命中");
    assert!(dom.take_effects().is_empty(), "搜索失败不回显");
}

/// wake 两道门：burst 皆发布；决策后再落版不丢。
#[app_core::tokio::test(crate = "app_core::tokio", flavor = "multi_thread", worker_threads = 2)]
async fn version_gates_coalesce_without_loss() {
    let dom = bridged_domain(None);
    CppEvents::on_index_changed(
        &crate::vm::VmEvents(dom.vm.clone()),
        snap(IndexPhase::InProgress),
    );
    CppEvents::on_index_changed(&crate::vm::VmEvents(dom.vm.clone()), snap(IndexPhase::Idle));
    assert!(
        wait_until(|| dom.version() >= 2, 5).await,
        "burst 两版皆发布"
    );
    let decided = dom.version();
    CppEvents::on_index_changed(&crate::vm::VmEvents(dom.vm.clone()), snap(IndexPhase::Idle));
    assert!(wait_until(|| dom.version() > decided, 5).await);
    let painted = dom.snapshot().unwrap();
    assert!(painted.version >= decided);
    assert_eq!(dom.version(), painted.version);
}

/// fail-fast：VM 信箱满 → 命令立即失败、计数留痕。
#[app_core::tokio::test(crate = "app_core::tokio", flavor = "multi_thread", worker_threads = 2)]
async fn command_send_fails_fast_when_vm_mailbox_full() {
    let _guard = vm_runtime().enter();
    let (svc, _gate) = CppIndexService::spawn_bridged_gated();
    let dom = CppDomain::spawn(Some(svc.clone()));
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

/// 真桩链路：注入 → Idle 镜像 → 搜索命中（cfg unix）。
#[cfg(unix)]
#[app_core::tokio::test(crate = "app_core::tokio", flavor = "multi_thread", worker_threads = 2)]
async fn stub_inject_and_search_land() {
    let stub = crate::test_support::write_stub_clangd(
        &std::env::temp_dir().join(format!("cpp-vm-stub-{}", std::process::id())),
    );
    let fx = std::env::temp_dir().join(format!("cpp-vm-fx-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&fx);
    std::fs::create_dir_all(&fx).unwrap();
    std::fs::write(fx.join("x.cpp"), "int x;\n").unwrap();
    let ws = std::env::temp_dir().join(format!("cpp-vm-ws-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&ws);
    std::fs::create_dir_all(&ws).unwrap();

    let dom = bridged_domain(None);
    assert!(dom.set_clangd_path(ws.clone(), stub.clone()));
    assert!(dom.set_roots(vec![fx.clone()], Some(ws.clone())));
    assert!(
        wait_until(
            || dom
                .view()
                .is_some_and(|v| v.status.phase == IndexPhase::Idle),
            10
        )
        .await,
        "Idle 镜像经推送落地"
    );
    assert!(dom.search("stub".into()));
    assert!(
        wait_until(|| dom.hits().is_some_and(|(_, h)| !h.is_empty()), 5).await,
        "搜索命中落镜像"
    );
    let _ = std::fs::remove_dir_all(&fx);
    let _ = std::fs::remove_dir_all(&ws);
    let _ = std::fs::remove_dir_all(&stub);
}
