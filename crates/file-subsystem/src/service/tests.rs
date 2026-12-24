//! task 1.3 测试：Open 三态回执、句柄取消、同路径去重（kameo actor 面）。
//!
//! - 快路：小文件 → `Ready{content, handle}`；缺失 → `Failed{reason}`
//! - 慢路（ZERO 缝强制）：`Pending{handle}` → 推送 `ReadComplete`
//! - Cancel：在途取消抑制完成；已完句柄取消幂等无害
//! - 同路径在读：复用句柄，不起第二读

use crate::contract::{
    Cancel, FileEvent, FileEvents, Open, OpenReply, ReadComplete, Unwatch, Watch,
};
use crate::service::{FileService, spawn_for_test};
use app_core::kameo::actor::ActorRef;
use std::path::PathBuf;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

/// 捕获型推口（同步断言面）。
struct Probe(Mutex<Vec<FileEvent>>);

impl FileEvents for Probe {
    fn on_file_event(&self, event: FileEvent) {
        self.0.lock().expect("probe poisoned").push(event);
    }
}

impl Probe {
    fn handle() -> Arc<Self> {
        Arc::new(Probe(Mutex::new(Vec::new())))
    }
    fn events(&self) -> Vec<FileEvent> {
        self.0.lock().expect("probe poisoned").clone()
    }
    fn completes(&self) -> Vec<ReadComplete> {
        self.events()
            .into_iter()
            .filter_map(|e| match e {
                FileEvent::ReadComplete(c) => Some(c),
                _ => None,
            })
            .collect()
    }
    fn has_complete_for(&self, handle: crate::contract::ReadHandle) -> bool {
        self.completes().iter().any(|c| c.handle == handle)
    }
}

/// 唯一临时文件（Drop 清理）。
struct TempFile(PathBuf);

impl TempFile {
    fn new(name: &str, bytes: &[u8]) -> Self {
        static N: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(0);
        let path = std::env::temp_dir().join(format!(
            "filesvc-actor-{name}-{}-{}",
            std::process::id(),
            N.fetch_add(1, std::sync::atomic::Ordering::Relaxed)
        ));
        std::fs::write(&path, bytes).expect("write temp file");
        Self(path)
    }
}

impl Drop for TempFile {
    fn drop(&mut self) {
        let _ = std::fs::remove_file(&self.0);
    }
}

/// 起 actor + 握手订阅者（默认快路 deadline）。
async fn wired(default_deadline: Duration) -> (ActorRef<FileService>, Arc<Probe>) {
    let me = spawn_for_test(default_deadline);
    let probe = Probe::handle();
    me.tell(Watch {
        subscriber: probe.clone(),
    })
    .try_send()
    .expect("watch handshake");
    (me, probe)
}

/// 轮询等推送（至多 `within`）。
async fn wait_for<F: FnMut() -> bool>(mut cond: F, within: Duration) -> bool {
    let deadline = Instant::now() + within;
    while Instant::now() < deadline {
        if cond() {
            return true;
        }
        app_core::tokio::time::sleep(Duration::from_millis(5)).await;
    }
    cond()
}

// ---------------- 快路 ----------------

/// 小文件 → `Ready`（spec: Small file replies ready）。
#[app_core::tokio::test(crate = "app_core::tokio")]
async fn small_file_replies_ready() {
    let f = TempFile::new("small", "hello ready\n".as_bytes());
    let (me, _probe) = wired(OPEN).await;
    let reply = me.ask(Open { path: f.0.clone() }).await.expect("ask");
    match reply {
        OpenReply::Ready { content, handle } => {
            assert_eq!(&*content, "hello ready\n");
            assert!(handle.0 >= 1);
        }
        other => panic!("expected Ready, got {other:?}"),
    }
}

/// 缺失文件 → `Failed{reason}`（spec: Invalid file replies failed）。
#[app_core::tokio::test(crate = "app_core::tokio")]
async fn missing_file_replies_failed() {
    let path = std::env::temp_dir().join("filesvc-actor-missing-xyz");
    let (me, _probe) = wired(OPEN).await;
    let reply = me.ask(Open { path }).await.expect("ask");
    match reply {
        OpenReply::Failed { reason } => assert!(reason.contains("file not found"), "{reason}"),
        other => panic!("expected Failed, got {other:?}"),
    }
}

// ---------------- 慢路（ZERO 缝强制） ----------------

/// 大文件 + ZERO 缝 → `Pending{handle}`，完成经 `ReadComplete` 推送
/// （spec: Large file replies pending with progress）。
#[app_core::tokio::test(crate = "app_core::tokio")]
async fn slow_read_replies_pending_then_completes() {
    let payload = vec![b'x'; 300 * 1024];
    let f = TempFile::new("slow", &payload);
    let (me, probe) = wired(Duration::ZERO).await;
    let reply = me.ask(Open { path: f.0.clone() }).await.expect("ask");
    let handle = match reply {
        OpenReply::Pending { handle } => handle,
        other => panic!("expected Pending, got {other:?}"),
    };
    // 完成推送（内容整份送达）
    let ok = wait_for(|| probe.has_complete_for(handle), Duration::from_secs(5)).await;
    assert!(ok, "ReadComplete must arrive; got {:?}", probe.events());
    let c = probe
        .completes()
        .into_iter()
        .find(|c| c.handle == handle)
        .expect("complete");
    assert_eq!(c.result.as_ref().expect("content").len(), 300 * 1024);
    // 慢路在途期间应有进度推送（分块读真实进度）
    let has_progress = probe
        .events()
        .iter()
        .any(|e| matches!(e, FileEvent::Progress(p) if p.handle == handle));
    assert!(
        has_progress,
        "progress must be pushed during pending; got {:?}",
        probe.events()
    );
}

/// 同路径在读 → 复用句柄直答，不起第二读（service 侧去重）。
#[app_core::tokio::test(crate = "app_core::tokio")]
async fn duplicate_open_reuses_handle() {
    let payload = vec![b'y'; 300 * 1024];
    let f = TempFile::new("dup", &payload);
    let (me, probe) = wired(Duration::ZERO).await;
    let r1 = me.ask(Open { path: f.0.clone() }).await.expect("ask1");
    let h1 = match r1 {
        OpenReply::Pending { handle } => handle,
        other => panic!("expected Pending, got {other:?}"),
    };
    let r2 = me.ask(Open { path: f.0.clone() }).await.expect("ask2");
    match r2 {
        OpenReply::Pending { handle } => assert_eq!(handle, h1, "must reuse in-flight handle"),
        other => panic!("expected Pending(reused), got {other:?}"),
    }
    // 只完成一次
    let ok = wait_for(|| probe.has_complete_for(h1), Duration::from_secs(5)).await;
    assert!(ok, "first read must complete");
    app_core::tokio::time::sleep(Duration::from_millis(50)).await;
    assert_eq!(probe.completes().len(), 1, "exactly one completion");
}

// ---------------- Cancel ----------------

/// 在途取消 → 完成被抑制（spec: Cancel aborts an in-flight read）。
#[app_core::tokio::test(crate = "app_core::tokio")]
async fn cancel_aborts_inflight_read() {
    let payload = vec![b'z'; 300 * 1024];
    let f = TempFile::new("cancel", &payload);
    let (me, probe) = wired(Duration::ZERO).await;
    let reply = me.ask(Open { path: f.0.clone() }).await.expect("ask");
    let handle = match reply {
        OpenReply::Pending { handle } => handle,
        other => panic!("expected Pending, got {other:?}"),
    };
    me.tell(Cancel { handle }).try_send().expect("cancel");
    // 给完成回投留足窗口：永远不应出现该句柄的完成
    app_core::tokio::time::sleep(Duration::from_millis(200)).await;
    assert!(
        !probe.has_complete_for(handle),
        "cancelled read must not deliver; got {:?}",
        probe.events()
    );
}

/// 已完成句柄的取消 = 无害 no-op，后续 Open 照常（spec: Cancel of a
/// finished handle is harmless）。
#[app_core::tokio::test(crate = "app_core::tokio")]
async fn cancel_of_finished_handle_is_harmless() {
    let f = TempFile::new("cancel-done", b"done\n");
    let (me, _probe) = wired(OPEN).await;
    let reply = me.ask(Open { path: f.0.clone() }).await.expect("ask");
    let handle = match reply {
        OpenReply::Ready { handle, .. } => handle,
        other => panic!("expected Ready, got {other:?}"),
    };
    // 取消已完句柄：无 panic、无状态破坏
    me.tell(Cancel { handle }).try_send().expect("cancel");
    app_core::tokio::time::sleep(Duration::from_millis(20)).await;
    // 仍可再次 Open（状态未被污染）
    let again = me.ask(Open { path: f.0.clone() }).await.expect("ask2");
    assert!(
        matches!(again, OpenReply::Ready { .. }),
        "state must stay healthy, got {again:?}"
    );
}

/// 未知句柄取消 = 幂等 no-op。
#[app_core::tokio::test(crate = "app_core::tokio")]
async fn cancel_unknown_handle_is_noop() {
    let (me, _probe) = wired(OPEN).await;
    me.tell(Cancel {
        handle: crate::contract::ReadHandle(9999),
    })
    .try_send()
    .expect("cancel");
    app_core::tokio::time::sleep(Duration::from_millis(10)).await;
    // 服务仍可用
    let f = TempFile::new("after-unknown", b"ok\n");
    let reply = me.ask(Open { path: f.0.clone() }).await.expect("ask");
    assert!(matches!(reply, OpenReply::Ready { .. }));
}

/// Unwatch 未知文件 = 幂等 no-op（spec: Unwatch for a file not watched
/// SHALL be a harmless no-op）。
#[app_core::tokio::test(crate = "app_core::tokio")]
async fn unwatch_unknown_file_is_noop() {
    let (me, _probe) = wired(OPEN).await;
    me.tell(Unwatch {
        path: PathBuf::from("/definitely/not/watched"),
    })
    .try_send()
    .expect("unwatch");
    app_core::tokio::time::sleep(Duration::from_millis(10)).await;
    let f = TempFile::new("after-unwatch", b"still ok\n");
    let reply = me.ask(Open { path: f.0.clone() }).await.expect("ask");
    assert!(matches!(reply, OpenReply::Ready { .. }));
}

/// 快路 deadline 常量语义：默认 32ms 窗口（生产值不进测试断言 ——
/// 仅钉「非零」这一契约面）。
#[test]
fn fast_deadline_is_nonzero_in_production() {
    assert!(!crate::service::OPEN_FAST_DEADLINE.is_zero());
}

use crate::service::OPEN_FAST_DEADLINE as OPEN;

// ---------------- task 1.4: Watch/Unwatch（监听生命周期） ----------------

/// 读成功自动挂监听 → 外部改文件 → `FileChanged` 推送（只带 path）
/// （spec: Disk edit notifies the domain / Notifications carry no content）。
#[app_core::tokio::test(crate = "app_core::tokio")]
async fn successful_read_installs_watch_and_notifies() {
    let f = TempFile::new("watch", b"v1\n");
    let (me, probe) = wired(OPEN).await;
    let reply = me.ask(Open { path: f.0.clone() }).await.expect("ask");
    assert!(matches!(reply, OpenReply::Ready { .. }), "{reply:?}");
    // 读成功后才动文件（监听基线 = 读成时的 mtime）
    app_core::tokio::time::sleep(Duration::from_millis(15)).await;
    std::fs::write(&f.0, b"v2 externally edited\n").expect("edit");
    let ok = wait_for(
        || {
            probe
                .events()
                .iter()
                .any(|e| matches!(e, FileEvent::FileChanged(c) if c.path == f.0))
        },
        Duration::from_secs(3),
    )
    .await;
    assert!(ok, "FileChanged must arrive; got {:?}", probe.events());
    // 载荷只带 path —— 类型面已钉（FileChanged { path }），再钉运行面：
    // 推送事件中不含任何文件内容字节
    let dumped = format!("{:?}", probe.events());
    assert!(
        !dumped.contains("v2 externally edited"),
        "notification must not carry content: {dumped}"
    );
}

/// Unwatch 后外部改文件 → 不再有 `FileChanged`（spec: Watching stops
/// on demand）。
#[app_core::tokio::test(crate = "app_core::tokio")]
async fn unwatch_stops_notifications() {
    let f = TempFile::new("unwatch", b"v1\n");
    let (me, probe) = wired(OPEN).await;
    let reply = me.ask(Open { path: f.0.clone() }).await.expect("ask");
    assert!(matches!(reply, OpenReply::Ready { .. }), "{reply:?}");
    me.tell(Unwatch { path: f.0.clone() })
        .try_send()
        .expect("unwatch");
    app_core::tokio::time::sleep(Duration::from_millis(10)).await;
    std::fs::write(&f.0, b"v2 after unwatch\n").expect("edit");
    // 跨越多个轮询拍（100ms/拍）仍应静默
    app_core::tokio::time::sleep(Duration::from_millis(350)).await;
    let changed = probe
        .events()
        .iter()
        .any(|e| matches!(e, FileEvent::FileChanged(_)));
    assert!(
        !changed,
        "must be silent after unwatch; got {:?}",
        probe.events()
    );
}

/// Unwatch 取消该文件在途读（spec: Unwatch … cancel that file's
/// in-flight read）。
#[app_core::tokio::test(crate = "app_core::tokio")]
async fn unwatch_cancels_inflight_read() {
    let payload = vec![b'q'; 300 * 1024];
    let f = TempFile::new("unwatch-inflight", &payload);
    let (me, probe) = wired(Duration::ZERO).await;
    let reply = me.ask(Open { path: f.0.clone() }).await.expect("ask");
    let handle = match reply {
        OpenReply::Pending { handle } => handle,
        other => panic!("expected Pending, got {other:?}"),
    };
    me.tell(Unwatch { path: f.0.clone() })
        .try_send()
        .expect("unwatch");
    app_core::tokio::time::sleep(Duration::from_millis(200)).await;
    assert!(
        !probe.has_complete_for(handle),
        "unwatch must cancel the in-flight read; got {:?}",
        probe.events()
    );
}

// ---------------- task 1.5: 数据主权自证 ----------------

/// 交付后服务不持有内容（spec: The service does not retain file
/// content）—— 长期状态只有「在读/在听」标志与句柄，无任何可取回
/// 已交付内容的口。worker 侧监听表按类型构造即 `(path, mtime)`，
/// 同样无内容位。
#[app_core::tokio::test(crate = "app_core::tokio")]
async fn delivered_content_is_not_retained() {
    const MARKER: &str = "CONTENT-MARKER-sovereignty-xyz789";
    let f = TempFile::new("sovereignty", MARKER.as_bytes());
    let (me, probe) = wired(OPEN).await;
    let reply = me.ask(Open { path: f.0.clone() }).await.expect("ask");
    let content = match reply {
        OpenReply::Ready { content, .. } => content,
        other => panic!("expected Ready, got {other:?}"),
    };
    // 交付面确有内容（回执携带 = 过路即弃的「过路」）
    assert!(content.contains(MARKER));
    // 探针：actor 长期状态不含内容（但含路径 = 读/听状态在位）
    let state = me.ask(crate::service::StateProbe).await.expect("probe");
    assert!(
        !state.contains(MARKER),
        "service state must not retain content: {state}"
    );
    assert!(
        state.contains("subscriber=true"),
        "watch state must be present: {state}"
    );
    // 推口事件里的完成推送是「交付」本身，此后服务侧无回读口
    let _ = probe.events();
}
