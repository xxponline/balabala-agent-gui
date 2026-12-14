//! VM actor 用例（clean-batch task 2.3 验收面）—— 无窗口、无 gpui：
//! "喂消息、推时钟、断快照" 形态（spec: Domain logic is testable without
//! a window）。服务侧裸起真 actor（同 crate `cfg(test)` 缝）。

use super::*;
use crate::contract::{MissiveSnapshot, PushPort};
use crate::service::MissiveService;
use crate::store::sqlite::SqliteStore;
use kameo::actor::PreparedActor;
use kameo::mailbox;

fn temp_ws(tag: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!(
        "missive-vm-{tag}-{}-{}",
        std::process::id(),
        crate::store::now_ms()
    ));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    dir
}

/// 裸起一个已装内存库的服务 actor（VM 集成用例用）。
fn service_with_store() -> ActorRef<MissiveService> {
    let pair = mailbox::bounded::<MissiveService>(crate::service::SERVICE_MAILBOX_BOUND);
    let prepared = PreparedActor::new(pair);
    let me = prepared.actor_ref().clone();
    let mut svc = MissiveService::new().with_self_ref(me.clone());
    svc.install_store(Box::new(SqliteStore::open_in_memory().expect("memory db")));
    let _join = prepared.spawn(svc);
    me
}

fn bridged_domain() -> MissiveDomain {
    // 服务 actor 与 VM actor 同宿主 runtime（1-worker, 定时器可用）。
    let _guard = vm_runtime().enter();
    let svc = service_with_store();
    let dom = MissiveDomain::spawn(Some(svc));
    drop(_guard);
    dom
}

fn create_op(title: &str) -> ParsedRequest {
    ParsedRequest::Create(crate::contract::CreateReq {
        title: title.into(),
        content: "c".into(),
        missive_type: Default::default(),
        from_session: None,
        to_session: None,
        from: crate::contract::Actor {
            kind: crate::contract::ActorType::Agent,
            id: "agent-1".into(),
        },
        to: crate::contract::Actor {
            kind: crate::contract::ActorType::User,
            id: "operator".into(),
        },
        solution: None,
        project: None,
        prev: None,
    })
}

/// 轮询断言（跨 runtime 观察; 上限即失败, 不挂死）。
async fn wait_until(mut cond: impl FnMut() -> bool, secs: u64) -> bool {
    let deadline = std::time::Instant::now() + Duration::from_secs(secs);
    loop {
        if cond() {
            return true;
        }
        if std::time::Instant::now() >= deadline {
            return false;
        }
        tokio::time::sleep(Duration::from_millis(5)).await;
    }
}

/// 绑定命令 → 服务清场/开库推送 → 快照版本递增、视图镜像落位。
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn bind_command_lands_versioned_snapshot() {
    let dir = temp_ws("bind");
    let dom = bridged_domain();
    assert!(dom.snapshot().is_none(), "起点无快照");
    assert!(dom.bind_workspace(dir.clone()), "命令受理");
    assert!(
        wait_until(|| dom.view().is_some(), 5).await,
        "绑定后必有推送落快照"
    );
    assert!(dom.version() >= 1, "版本单调");
    let _ = std::fs::remove_dir_all(&dir);
}

/// 同值重绑 → VM 零动作（不重复 tell 服务、不新版本）。
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn unchanged_bind_is_noop() {
    let dir = temp_ws("noop");
    let dom = bridged_domain();
    dom.bind_workspace(dir.clone());
    assert!(wait_until(|| dom.view().is_some(), 5).await);
    let v = dom.version();
    let c = dom.counters().bind_sends;
    // GUI 每泵拍重调同值 bind（headed 实拍发现的回归钉）：handle 侧
    // 去重 ⇒ 零冗余消息、零计数增长。
    for _ in 0..5 {
        assert!(dom.bind_workspace(dir.clone()), "同值去重返回 true");
    }
    tokio::time::sleep(Duration::from_millis(100)).await;
    assert_eq!(dom.version(), v, "同值绑定不得发布");
    assert_eq!(dom.counters().bind_sends, c, "同值重调不得投命令/计数");
    let _ = std::fs::remove_dir_all(&dir);
}

/// debug 操作 → 回执落 debug_result（序号 +1）+ 视图镜像同帧更新。
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn debug_op_lands_sequenced_result() {
    let dom = bridged_domain();
    assert!(dom.debug_op(create_op("first")));
    assert!(
        wait_until(|| dom.debug_result().is_some(), 5).await,
        "操作回执必落位"
    );
    let (seq, result) = dom.debug_result().unwrap();
    assert_eq!(seq, 1, "首条回执序号 1");
    let snap = result.expect("create accepted");
    assert_eq!(snap.missives.len(), 1);
    assert!(
        wait_until(|| dom.view().is_some_and(|v| v.missives.len() == 1), 5).await,
        "视图镜像随推送落地"
    );

    // 第二条回执序号单调。
    dom.debug_op(create_op("second"));
    assert!(wait_until(|| dom.debug_result().is_some_and(|(s, _)| s == 2), 5).await);
}

/// 服务停摆 → 操作截止命中 → debug 回执点名超时 + 观测计数。
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn op_timeout_lands_named_error() {
    let _guard = vm_runtime().enter();
    let (svc, _gate) = MissiveService::spawn_bridged_gated();
    let dom = MissiveDomain::spawn(Some(svc.clone()));
    drop(_guard);
    svc.tell(crate::service::Gate).try_send().expect("空信箱必达");
    // 逐实例 0 时长截止覆写缝 ⇒ 必超时（确定性, 与调度无关）。
    *dom.shared.ask_timeout.lock().unwrap() = Some(Duration::ZERO);
    assert!(dom.debug_op(create_op("timeout")));
    assert!(
        wait_until(
            || dom.debug_result().is_some_and(|(_, r)| r
                .as_ref()
                .is_err_and(|e| matches!(e, OpError::Store(m) if m.contains("timed out")))),
            5
        )
        .await,
        "超时必须落点名回执"
    );
    assert!(dom.counters().ask_timeouts >= 1, "超时计入观测口");
}

/// 服务缺位 → 绑定自愈：set_service 补给后重试拍自动绑定。
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn bind_self_heals_after_service_arrives() {
    let dir = temp_ws("heal");
    let _guard = vm_runtime().enter();
    let dom = MissiveDomain::spawn(None); // 句柄缺位
    drop(_guard);
    assert!(dom.bind_workspace(dir.clone()));
    tokio::time::sleep(Duration::from_millis(80)).await;
    assert!(dom.view().is_none(), "缺位期不得有推送");

    let _guard = vm_runtime().enter();
    let svc = service_with_store();
    dom.set_service(Some(svc));
    drop(_guard);
    assert!(
        wait_until(|| dom.view().is_some(), 5).await,
        "补给后重试拍必须完成绑定"
    );
    let _ = std::fs::remove_dir_all(&dir);
}

/// 服务缺位 → debug 操作立即落可见错误（不静默丢）。
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn op_without_service_lands_visible_error() {
    let _guard = vm_runtime().enter();
    let dom = MissiveDomain::spawn(None);
    drop(_guard);
    assert!(dom.debug_op(create_op("orphan")));
    assert!(
        wait_until(
            || dom.debug_result().is_some_and(|(_, r)| r.is_err()),
            3
        )
        .await,
        "缺位必须落可见回执"
    );
}

/// wake 竞态（两道门）：burst 推送皆发布；决策后再落版不丢 —— render
/// 读当下最新并记其版本（asset 同款钉）。
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn version_gates_coalesce_without_loss() {
    let dom = bridged_domain();
    let snap1 = MissivesChanged(MissiveSnapshot {
        generation: 1,
        ..MissiveSnapshot::default()
    });
    let snap2 = MissivesChanged(MissiveSnapshot {
        generation: 2,
        ..MissiveSnapshot::default()
    });
    PushPort::push(&dom.vm, snap1);
    PushPort::push(&dom.vm, snap2);
    assert!(wait_until(|| dom.version() >= 2, 5).await, "burst 两版皆发布");

    let decided = dom.version();
    PushPort::push(
        &dom.vm,
        MissivesChanged(MissiveSnapshot {
            generation: 3,
            ..MissiveSnapshot::default()
        }),
    );
    assert!(wait_until(|| dom.version() > decided, 5).await);
    let painted = dom.snapshot().unwrap();
    assert!(painted.version >= decided, "读到的是所绘时刻的最新版本");
    assert_eq!(dom.version(), painted.version, "同间隔内多版本合并为一次重绘");
}

/// fail-fast 受理面：VM 信箱满 → 命令立即失败（不等待）, 计数留痕。
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn command_send_fails_fast_when_vm_mailbox_full() {
    let _guard = vm_runtime().enter();
    let (svc, _gate) = MissiveService::spawn_bridged_gated();
    let dom = MissiveDomain::spawn(Some(svc.clone()));
    drop(_guard);
    svc.tell(crate::service::Gate).try_send().expect("空信箱必达");
    // 大截止 ⇒ 首条 debug_op 的 handler 挂在回执 await 上, 信箱积压。
    *dom.shared.ask_timeout.lock().unwrap() = Some(Duration::from_secs(60));

    let start = std::time::Instant::now();
    let mut accepted = 0;
    while accepted < 4096 {
        if dom.debug_op(create_op("flood")) {
            accepted += 1;
        } else {
            break;
        }
    }
    let waited = start.elapsed();
    assert!(accepted >= VM_MAILBOX_BOUND / 2, "容量内照常受理, 实收 {accepted}");
    assert!(waited < Duration::from_millis(200), "满即失败, 不背压等待: {waited:?}");
    assert!(dom.counters().failed_sends >= 1, "投递失败计入观测口");
}