//! task 2.x 测试：entry 状态机、先开签、认领门、Dirty/重载、关签撤听。
//!
//! 两种驱动：
//! - **纯核直驱**（asset「无 runtime 纯核驱动」先例）：直接构造
//!   `DetailContentVM` 调 handler 方法 —— 状态机确定性断言；
//! - **真服务集成**：`file_service::spawn_service` + `DetailDomain::spawn`
//!   —— 开签/ask/推送全链路。

use super::*;
use crate::vm::{DetailCounters, EntryState};
use file_service::contract::{FileChanged, Progress, ReadComplete, ReadHandle};
use file_service::FileService;
use std::sync::Mutex;
use std::time::Instant;

/// 捕获型开签口（调用序 + 载荷断言面）。
struct ProbeOpener(Mutex<Vec<(PathBuf, FileViewKind)>>);

impl ProbeOpener {
    fn handle() -> Arc<Self> {
        Arc::new(ProbeOpener(Mutex::new(Vec::new())))
    }
    fn calls(&self) -> Vec<(PathBuf, FileViewKind)> {
        self.0.lock().expect("opener poisoned").clone()
    }
}

impl TabOpener for ProbeOpener {
    fn open_detail_tab(&self, path: &Path, view: FileViewKind) {
        self.0.lock().expect("opener poisoned").push((path.to_path_buf(), view));
    }
}

/// 纯核 VM（不起 actor；字段私有可及 —— 测试是 vm 的子模块）。
fn core_vm() -> (DetailContentVM, Arc<Shared>, Arc<ProbeOpener>) {
    let shared = Arc::new(Shared::default());
    let opener = ProbeOpener::handle();
    let vm = DetailContentVM {
        svc: None,
        opener: opener.clone(),
        shared: shared.clone(),
        entries: HashMap::new(),
        version: 0,
    };
    (vm, shared, opener)
}

/// 真服务 + 域 handle（须在 tokio 上下文内调用）。
fn wired_real() -> (DetailDomain, Arc<ProbeOpener>) {
    let svc: ActorRef<FileService> =
        file_service::spawn_service(&tokio::runtime::Handle::current(), || {})
            .expect("spawn file-service");
    let opener = ProbeOpener::handle();
    let domain = DetailDomain::spawn(Some(svc), opener.clone());
    (domain, opener)
}

/// 唯一临时文件（Drop 清理）。
struct TempFile(PathBuf);

impl TempFile {
    fn new(name: &str, bytes: &[u8]) -> Self {
        static N: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(0);
        // 扩展名 .rs：认领门（claim_file）只认 rs/lua/md —— 测试文件
        // 必须可认领，否则 on_open 零动作。
        let path = std::env::temp_dir().join(format!(
            "detailvm-{name}-{}-{}.rs",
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

/// 轮询等条件（域在另一 runtime 线程）。
async fn wait_for<F: FnMut() -> bool>(mut cond: F, within: Duration) -> bool {
    let deadline = Instant::now() + within;
    while Instant::now() < deadline {
        if cond() {
            return true;
        }
        tokio::time::sleep(Duration::from_millis(5)).await;
    }
    cond()
}

fn entry_of(domain: &DetailDomain, path: &Path) -> Option<EntryView> {
    domain.snapshot()?.entries.get(path).cloned()
}

// ---------------- 2.1 快照 ----------------

/// 打开 → 快照落 entry（Ready + 内容），版本单调递增。
#[tokio::test]
async fn snapshot_lands_entry_and_version_monotonic() {
    let f = TempFile::new("snap", "snapshot content\n".as_bytes());
    let (domain, _opener) = wired_real();
    assert_eq!(domain.version(), 0);
    domain.open(f.0.clone());
    let ok = wait_for(
        || {
            entry_of(&domain, &f.0)
                .map(|e| matches!(e.state, EntryState::Ready))
                .unwrap_or(false)
        },
        Duration::from_secs(3),
    )
    .await;
    assert!(ok, "entry must reach Ready; snap={:?}", domain.snapshot());
    let v1 = domain.version();
    assert!(v1 >= 1);
    let entry = entry_of(&domain, &f.0).expect("entry");
    assert_eq!(entry.content.as_deref(), Some("snapshot content\n"));
    assert_eq!(entry.view, FileViewKind::Text);
    // 再开一个文件 → 版本继续 +1
    let f2 = TempFile::new("snap2", "second\n".as_bytes());
    domain.open(f2.0.clone());
    let ok = wait_for(|| domain.version() > v1, Duration::from_secs(3)).await;
    assert!(ok, "version must bump for the second open");
}

// ---------------- 2.2 先开签 + 状态机 ----------------

/// 服务缺位也先开签：受理即调开签口，失败态随后落（spec: tab opens
/// before content arrives —— 开签不等内容）。
#[tokio::test]
async fn open_tab_before_service_result() {
    let (domain, opener) = {
        let opener = ProbeOpener::handle();
        let d = DetailDomain::spawn(None, opener.clone());
        (d, opener)
    };
    domain.open(PathBuf::from("/a/proj/README.md"));
    let ok = wait_for(|| !opener.calls().is_empty(), Duration::from_secs(2)).await;
    assert!(ok, "opener must be called on accept");
    assert_eq!(
        opener.calls(),
        vec![(PathBuf::from("/a/proj/README.md"), FileViewKind::Markdown)]
    );
    // 服务缺位 → Failed 点名（不是空内容）
    let ok = wait_for(
        || {
            entry_of(&domain, Path::new("/a/proj/README.md"))
                .map(|e| matches!(e.state, EntryState::Failed { .. }))
                .unwrap_or(false)
        },
        Duration::from_secs(2),
    )
    .await;
    assert!(ok, "must land Failed with reason; snap={:?}", domain.snapshot());
}

/// 状态机三态落地（纯核直驱 settle）：Pending → Loading、Ready → 内容、
/// Failed → 撤内容点名。
#[tokio::test]
async fn settle_drives_state_machine() {
    let (mut vm, shared, _opener) = core_vm();
    let path = PathBuf::from("/a/proj/main.rs");
    // 立 entry（先开签的 entry 面）
    vm.entries.insert(
        path.clone(),
        Entry {
            state: EntryState::Loading {
                handle: None,
                pct: 0,
            },
            content: None,
            view: FileViewKind::Text,
        },
    );
    // Pending → Loading{handle}
    vm.settle(&path, OpenReply::Pending {
        handle: ReadHandle(7),
    });
    let e = vm.entries.get(&path).expect("entry");
    assert_eq!(
        e.state,
        EntryState::Loading {
            handle: Some(ReadHandle(7)),
            pct: 0
        }
    );
    assert!(e.content.is_none());
    // Ready → 内容就位
    vm.settle(&path, OpenReply::Ready {
        content: Arc::from("fn main() {}\n"),
        handle: ReadHandle(7),
    });
    let e = vm.entries.get(&path).expect("entry");
    assert_eq!(e.state, EntryState::Ready);
    assert_eq!(e.content.as_deref(), Some("fn main() {}\n"));
    // Failed → 撤内容点名
    vm.settle(&path, OpenReply::Failed {
        reason: "file not found: x".to_string(),
    });
    let e = vm.entries.get(&path).expect("entry");
    assert_eq!(e.state, EntryState::Failed { reason: "file not found: x".to_string() });
    assert!(e.content.is_none(), "failed must drop content");
    // 晚到结果（entry 已被关签移除）→ 直接丢
    vm.entries.clear();
    vm.settle(&path, OpenReply::Ready {
        content: Arc::from("late"),
        handle: ReadHandle(8),
    });
    assert!(vm.entries.is_empty(), "late settle for closed path must drop");
    assert!(shared.published.load().is_some());
}

/// Loading 期间重复 open：只 select，不起第二读（spec: Repeated intent
/// during load is deduplicated）。
#[tokio::test]
async fn duplicate_open_starts_no_second_read() {
    let f = TempFile::new("dup", "one read\n".as_bytes());
    let (domain, opener) = wired_real();
    domain.open(f.0.clone());
    let ok = wait_for(
        || {
            entry_of(&domain, &f.0)
                .map(|e| matches!(e.state, EntryState::Ready))
                .unwrap_or(false)
        },
        Duration::from_secs(3),
    )
    .await;
    assert!(ok, "first open must reach Ready");
    let asks_after_first = domain.counters().open_asks;
    // 再开两次（已 Ready）：opener 再被调（select），但服务 ask 不 +1
    domain.open(f.0.clone());
    domain.open(f.0.clone());
    tokio::time::sleep(Duration::from_millis(50)).await;
    let c = domain.counters();
    assert_eq!(c.open_asks, asks_after_first, "no second read for live entry");
    assert_eq!(opener.calls().len(), 3, "each intent selects the tab");
}

/// 进度推送：仅 Loading 且句柄匹配才更新，pct 单调（纯核直驱）。
#[tokio::test]
async fn progress_updates_pct_with_guards() {
    let (mut vm, _shared, _opener) = core_vm();
    let path = PathBuf::from("/a/proj/big.rs");
    vm.entries.insert(
        path.clone(),
        Entry {
            state: EntryState::Loading {
                handle: Some(ReadHandle(3)),
                pct: 10,
            },
            content: None,
            view: FileViewKind::Text,
        },
    );
    let v0 = vm.version;
    // 匹配 + 更大 → 更新
    vm.on_event(FileEvent::Progress(Progress {
        handle: ReadHandle(3),
        pct: 55,
    }));
    let e = vm.entries.get(&path).expect("entry");
    assert_eq!(e.state, EntryState::Loading { handle: Some(ReadHandle(3)), pct: 55 });
    assert!(vm.version > v0, "bump on real progress");
    // 回退 → 不动（单调）
    let v1 = vm.version;
    vm.on_event(FileEvent::Progress(Progress {
        handle: ReadHandle(3),
        pct: 20,
    }));
    assert_eq!(vm.version, v1, "regressed pct must not publish");
    // 句柄不匹配 → 不动
    vm.on_event(FileEvent::Progress(Progress {
        handle: ReadHandle(99),
        pct: 90,
    }));
    let e = vm.entries.get(&path).expect("entry");
    assert_eq!(e.state, EntryState::Loading { handle: Some(ReadHandle(3)), pct: 55 });
}

// ---------------- 2.3 认领门 + 分派 ----------------

/// 认领分派纯函数（spec 场景逐条）。
#[test]
fn claim_gate_dispatches_by_extension() {
    assert_eq!(claim_file(Path::new("/a/main.rs")), Some(FileViewKind::Text));
    assert_eq!(claim_file(Path::new("/a/net.lua")), Some(FileViewKind::Text));
    assert_eq!(claim_file(Path::new("/a/README.md")), Some(FileViewKind::Markdown));
    assert_eq!(claim_file(Path::new("/a/Cargo.toml")), None);
    assert_eq!(claim_file(Path::new("/a")), None);
    assert_eq!(claim_file(Path::new("/a/noext")), None);
    assert_eq!(claim_file(Path::new("/a/x.MD")), None, "spec: lowercase exact");
}

/// 未认领 = 无任何可见变化（不开签、不问服务、不立 entry）。
#[tokio::test]
async fn unclaimed_object_opens_nothing() {
    let (domain, opener) = wired_real();
    domain.open(PathBuf::from("/a/proj/Cargo.toml"));
    domain.open(PathBuf::from("/a/proj"));
    tokio::time::sleep(Duration::from_millis(80)).await;
    assert!(opener.calls().is_empty(), "no tab for unclaimed");
    let c = domain.counters();
    assert_eq!(c.opens, 0, "unclaimed must not even be受理");
    assert_eq!(c.open_asks, 0, "no service ask");
    let snap = domain.snapshot();
    assert!(
        snap.as_ref().map(|s| s.entries.is_empty()).unwrap_or(true),
        "no entry: {snap:?}"
    );
}

// ---------------- 2.4 Dirty / 重载 ----------------

/// 变更推送 → Ready 置 Dirty；重复变更幂等（不再 bump 版本）。
#[tokio::test]
async fn file_changed_marks_dirty_idempotently() {
    let f = TempFile::new("dirty", "v1\n".as_bytes());
    let (domain, _opener) = wired_real();
    domain.open(f.0.clone());
    let ok = wait_for(
        || {
            entry_of(&domain, &f.0)
                .map(|e| matches!(e.state, EntryState::Ready))
                .unwrap_or(false)
        },
        Duration::from_secs(3),
    )
    .await;
    assert!(ok, "must be Ready first");
    // 变更 → Dirty
    domain.vm
        .tell(FileEvent::FileChanged(FileChanged {
            path: f.0.clone(),
        }))
        .try_send()
        .expect("push");
    let ok = wait_for(
        || {
            entry_of(&domain, &f.0)
                .map(|e| matches!(e.state, EntryState::Dirty))
                .unwrap_or(false)
        },
        Duration::from_secs(2),
    )
    .await;
    assert!(ok, "must be Dirty; snap={:?}", domain.snapshot());
    let v_dirty = domain.version();
    // 重复变更 → 幂等（Dirty 不再发布）
    domain.vm
        .tell(FileEvent::FileChanged(FileChanged {
            path: f.0.clone(),
        }))
        .try_send()
        .expect("push2");
    domain.vm
        .tell(FileEvent::FileChanged(FileChanged {
            path: f.0.clone(),
        }))
        .try_send()
        .expect("push3");
    tokio::time::sleep(Duration::from_millis(80)).await;
    assert_eq!(domain.version(), v_dirty, "Dirty must be idempotent");
}

/// 重载：Dirty → 新读 → Ready 换新内容、chrome 消（state 回 Ready）。
#[tokio::test]
async fn reload_replaces_content_with_fresh_read() {
    let f = TempFile::new("reload", "version one\n".as_bytes());
    let (domain, _opener) = wired_real();
    domain.open(f.0.clone());
    let ok = wait_for(
        || {
            entry_of(&domain, &f.0)
                .map(|e| matches!(e.state, EntryState::Ready))
                .unwrap_or(false)
        },
        Duration::from_secs(3),
    )
    .await;
    assert!(ok);
    // 磁盘改动 + 置脏
    std::fs::write(&f.0, "version two\n").expect("edit");
    domain.vm
        .tell(FileEvent::FileChanged(FileChanged {
            path: f.0.clone(),
        }))
        .try_send()
        .expect("push");
    let ok = wait_for(
        || {
            entry_of(&domain, &f.0)
                .map(|e| matches!(e.state, EntryState::Dirty))
                .unwrap_or(false)
        },
        Duration::from_secs(2),
    )
    .await;
    assert!(ok, "must be Dirty before reload");
    // 重载 → 新内容
    domain.reload(f.0.clone());
    let ok = wait_for(
        || {
            entry_of(&domain, &f.0)
                .map(|e| matches!(e.state, EntryState::Ready)
                    && e.content.as_deref() == Some("version two\n"))
                .unwrap_or(false)
        },
        Duration::from_secs(3),
    )
    .await;
    assert!(ok, "reload must land new content; snap={:?}", domain.snapshot());
    assert!(domain.counters().reloads >= 1);
}

/// 重载失败（文件已删）→ Failed 点名，不是空内容（spec: Reload failure
/// shows the error）。
#[tokio::test]
async fn reload_failure_shows_reason() {
    let f = TempFile::new("reload-fail", "here\n".as_bytes());
    let (domain, _opener) = wired_real();
    domain.open(f.0.clone());
    let ok = wait_for(
        || {
            entry_of(&domain, &f.0)
                .map(|e| matches!(e.state, EntryState::Ready))
                .unwrap_or(false)
        },
        Duration::from_secs(3),
    )
    .await;
    assert!(ok);
    std::fs::remove_file(&f.0).expect("delete");
    domain.reload(f.0.clone());
    let ok = wait_for(
        || {
            entry_of(&domain, &f.0)
                .map(|e| matches!(&e.state, EntryState::Failed { reason } if reason.contains("file not found")))
                .unwrap_or(false)
        },
        Duration::from_secs(3),
    )
    .await;
    assert!(ok, "reload failure must name the reason; snap={:?}", domain.snapshot());
    let entry = entry_of(&domain, &f.0).expect("entry");
    assert!(entry.content.is_none(), "failed reload drops content");
}

// ---------------- 2.5 关签 → 撤内容/停听 ----------------

/// 关签：entry 撤除（内容丢）、服务停听 —— 此后外部变更不再产生可见状态。
#[tokio::test]
async fn close_drops_content_and_stops_watch() {
    let f = TempFile::new("close", "to be dropped\n".as_bytes());
    let (domain, _opener) = wired_real();
    domain.open(f.0.clone());
    let ok = wait_for(
        || {
            entry_of(&domain, &f.0)
                .map(|e| matches!(e.state, EntryState::Ready))
                .unwrap_or(false)
        },
        Duration::from_secs(3),
    )
    .await;
    assert!(ok);
    assert!(entry_of(&domain, &f.0).expect("entry").content.is_some());
    // 关签（账本回边的转发面）
    domain.close(f.0.clone());
    let ok = wait_for(
        || entry_of(&domain, &f.0).is_none(),
        Duration::from_secs(2),
    )
    .await;
    assert!(ok, "entry must be dropped on close; snap={:?}", domain.snapshot());
    assert_eq!(domain.counters().closes, 1);
    // 重复关签幂等
    domain.close(f.0.clone());
    tokio::time::sleep(Duration::from_millis(30)).await;
    assert_eq!(domain.counters().closes, 1, "close must be idempotent");
    // 停听后外部改动 → 无任何状态复活（worker 已 unwatch；即便有迟到
    // 推送，entry 已撤 → 忽略）
    std::fs::write(&f.0, "changed after close\n").expect("edit");
    tokio::time::sleep(Duration::from_millis(350)).await;
    assert!(
        entry_of(&domain, &f.0).is_none(),
        "no resurrection after close; snap={:?}", domain.snapshot()
    );
}

/// 关签后迟到的完成推送被丢弃（纯核直驱）。
#[tokio::test]
async fn late_completion_after_close_is_ignored() {
    let (mut vm, _shared, _opener) = core_vm();
    let path = PathBuf::from("/a/proj/slow.rs");
    vm.entries.insert(
        path.clone(),
        Entry {
            state: EntryState::Loading {
                handle: Some(ReadHandle(5)),
                pct: 40,
            },
            content: None,
            view: FileViewKind::Text,
        },
    );
    vm.on_close(&path);
    assert!(vm.entries.is_empty());
    let v = vm.version;
    vm.on_event(FileEvent::ReadComplete(ReadComplete {
        handle: ReadHandle(5),
        path: path.clone(),
        result: Ok(Arc::from("late content")),
    }));
    assert!(vm.entries.is_empty(), "late completion must not resurrect");
    assert_eq!(vm.version, v, "no publish for dropped completion");
}

/// 计数器读口形状（薄观测面）。
#[test]
fn counters_default_zero() {
    let (_vm, shared, _opener) = core_vm();
    assert_eq!(
        shared.counters(),
        DetailCounters {
            opens: 0,
            open_asks: 0,
            reloads: 0,
            closes: 0,
            failed_sends: 0,
        }
    );
}
