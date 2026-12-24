//! task 2.x 测试：entry 状态机、先开签、认领门、Dirty/重载、关签撤听。
//!
//! 两种驱动：
//! - **纯核直驱**（asset「无 runtime 纯核驱动」先例）：直接构造
//!   `DetailContentVM` 调 handler 方法 —— 状态机确定性断言；
//! - **真服务集成**：`file_subsystem::spawn_service` + `DetailDomain::spawn`
//!   —— 开签/ask/推送全链路。

use super::*;
use crate::testkit::{TempWorkspace, chain_of, complete_missive, create_missive};
use crate::vm::{DetailCounters, EntryState};
use file_subsystem::FileService;
use file_subsystem::contract::{FileChanged, Progress, ReadComplete, ReadHandle};
use file_subsystem::service::FileServiceAdapter;
use missive_subsystem::service::MissiveServiceAdapter;
use std::sync::Mutex;
use std::time::Instant;

/// 效果探针：从 Shared 效果队列排水并按历史累积（开签载荷断言面）。
struct ProbeOpener {
    shared: Arc<Shared>,
    files: Mutex<Vec<(PathBuf, FileViewKind)>>,
    missives: Mutex<Vec<i64>>,
}

impl ProbeOpener {
    fn attach(shared: Arc<Shared>) -> Arc<Self> {
        Arc::new(Self {
            shared,
            files: Mutex::new(Vec::new()),
            missives: Mutex::new(Vec::new()),
        })
    }

    fn drain(&self) {
        for effect in self.shared.take_effects() {
            match effect {
                app_core::contract::detail::Effect::OpenTab(key) => {
                    if key.kind == app_core::vocab::PanelKind::File {
                        let path = PathBuf::from(&key.key);
                        let view = claim_file(&path).unwrap_or(FileViewKind::Text);
                        self.files
                            .lock()
                            .expect("probe poisoned")
                            .push((path, view));
                    } else if key.kind == app_core::vocab::PanelKind::MissiveChain {
                        if let Ok(anchor) = key.key.parse::<i64>() {
                            self.missives.lock().expect("probe poisoned").push(anchor);
                        }
                    }
                }
            }
        }
    }

    fn calls(&self) -> Vec<(PathBuf, FileViewKind)> {
        self.drain();
        self.files.lock().expect("probe poisoned").clone()
    }

    fn missive_calls(&self) -> Vec<i64> {
        self.drain();
        self.missives.lock().expect("probe poisoned").clone()
    }
}

/// 纯核 VM（不起 actor；字段私有可及 —— 测试是 vm 的子模块）。
fn core_vm() -> (DetailContentVM, Arc<Shared>) {
    let shared = Arc::new(Shared::default());
    let vm = DetailContentVM {
        svc: None,
        missive_svc: None,
        answer: inert_answer_port(),
        shared: shared.clone(),
        entries: HashMap::new(),
        version: 0,
    };
    (vm, shared)
}

/// 真服务 + 域 handle（须在 tokio 上下文内调用）。
fn wired_real() -> (DetailDomain, Arc<ProbeOpener>) {
    let svc: ActorRef<FileService> =
        file_subsystem::spawn_service(&app_core::tokio::runtime::Handle::current(), || {})
            .expect("spawn file-subsystem");
    let domain = DetailDomain::spawn(
        Some(Arc::new(FileServiceAdapter(svc))),
        None,
        inert_answer_port(),
    );
    let opener = ProbeOpener::attach(domain.shared.clone());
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
        app_core::tokio::time::sleep(Duration::from_millis(5)).await;
    }
    cond()
}

fn entry_of(domain: &DetailDomain, path: &Path) -> Option<EntryView> {
    domain.snapshot()?.file_entry(path).cloned()
}

/// 测试读口：文件形态的内容（`Entry` 是 vm 私有真值）。
fn content_of(entry: &Entry) -> Option<Arc<str>> {
    match &entry.body {
        EntryBody::File { content, .. } => content.clone(),
        EntryBody::Missive { .. } => None,
    }
}

// ---------------- 2.1 快照 ----------------

/// 打开 → 快照落 entry（Ready + 内容），版本单调递增。
#[app_core::tokio::test(crate = "app_core::tokio")]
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
    assert_eq!(entry.file_content().as_deref(), Some("snapshot content\n"));
    assert_eq!(entry.file_kind(), Some(FileViewKind::Text));
    // 再开一个文件 → 版本继续 +1
    let f2 = TempFile::new("snap2", "second\n".as_bytes());
    domain.open(f2.0.clone());
    let ok = wait_for(|| domain.version() > v1, Duration::from_secs(3)).await;
    assert!(ok, "version must bump for the second open");
}

// ---------------- 2.2 先开签 + 状态机 ----------------

/// 服务缺位也先开签：受理即调开签口，失败态随后落（spec: tab opens
/// before content arrives —— 开签不等内容）。
#[app_core::tokio::test(crate = "app_core::tokio")]
async fn open_tab_before_service_result() {
    let domain = DetailDomain::spawn(None, None, inert_answer_port());
    let opener = ProbeOpener::attach(domain.shared.clone());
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
    assert!(
        ok,
        "must land Failed with reason; snap={:?}",
        domain.snapshot()
    );
}

/// 状态机三态落地（纯核直驱 settle）：Pending → Loading、Ready → 内容、
/// Failed → 撤内容点名。
#[app_core::tokio::test(crate = "app_core::tokio")]
async fn settle_drives_state_machine() {
    let (mut vm, shared) = core_vm();
    let path = PathBuf::from("/a/proj/main.rs");
    // 立 entry（先开签的 entry 面）
    vm.entries.insert(
        ObjectKey::File(path.clone()),
        Entry {
            state: EntryState::Loading {
                handle: None,
                pct: 0,
            },
            body: EntryBody::File {
                content: None,
                view: FileViewKind::Text,
            },
        },
    );
    // Pending → Loading{handle}
    vm.settle(
        &path,
        OpenReply::Pending {
            handle: ReadHandle(7),
        },
    );
    let e = vm
        .entries
        .get(&ObjectKey::File(path.clone()))
        .expect("entry");
    assert_eq!(
        e.state,
        EntryState::Loading {
            handle: Some(ReadHandle(7)),
            pct: 0
        }
    );
    assert!(content_of(e).is_none());
    // Ready → 内容就位
    vm.settle(
        &path,
        OpenReply::Ready {
            content: Arc::from("fn main() {}\n"),
            handle: ReadHandle(7),
        },
    );
    let e = vm
        .entries
        .get(&ObjectKey::File(path.clone()))
        .expect("entry");
    assert_eq!(e.state, EntryState::Ready);
    assert_eq!(content_of(e).as_deref(), Some("fn main() {}\n"));
    // Failed → 撤内容点名
    vm.settle(
        &path,
        OpenReply::Failed {
            reason: "file not found: x".to_string(),
        },
    );
    let e = vm
        .entries
        .get(&ObjectKey::File(path.clone()))
        .expect("entry");
    assert_eq!(
        e.state,
        EntryState::Failed {
            reason: "file not found: x".to_string()
        }
    );
    assert!(content_of(e).is_none(), "failed must drop content");
    // 晚到结果（entry 已被关签移除）→ 直接丢
    vm.entries.clear();
    vm.settle(
        &path,
        OpenReply::Ready {
            content: Arc::from("late"),
            handle: ReadHandle(8),
        },
    );
    assert!(
        vm.entries.is_empty(),
        "late settle for closed path must drop"
    );
    assert!(shared.published.load().is_some());
}

/// Loading 期间重复 open：只 select，不起第二读（spec: Repeated intent
/// during load is deduplicated）。
#[app_core::tokio::test(crate = "app_core::tokio")]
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
    app_core::tokio::time::sleep(Duration::from_millis(50)).await;
    let c = domain.counters();
    assert_eq!(
        c.open_asks, asks_after_first,
        "no second read for live entry"
    );
    assert_eq!(opener.calls().len(), 3, "each intent selects the tab");
}

/// 进度推送：仅 Loading 且句柄匹配才更新，pct 单调（纯核直驱）。
#[app_core::tokio::test(crate = "app_core::tokio")]
async fn progress_updates_pct_with_guards() {
    let (mut vm, _shared) = core_vm();
    let path = PathBuf::from("/a/proj/big.rs");
    vm.entries.insert(
        ObjectKey::File(path.clone()),
        Entry {
            state: EntryState::Loading {
                handle: Some(ReadHandle(3)),
                pct: 10,
            },
            body: EntryBody::File {
                content: None,
                view: FileViewKind::Text,
            },
        },
    );
    let v0 = vm.version;
    // 匹配 + 更大 → 更新
    vm.on_event(FileEvent::Progress(Progress {
        handle: ReadHandle(3),
        pct: 55,
    }));
    let e = vm
        .entries
        .get(&ObjectKey::File(path.clone()))
        .expect("entry");
    assert_eq!(
        e.state,
        EntryState::Loading {
            handle: Some(ReadHandle(3)),
            pct: 55
        }
    );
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
    let e = vm
        .entries
        .get(&ObjectKey::File(path.clone()))
        .expect("entry");
    assert_eq!(
        e.state,
        EntryState::Loading {
            handle: Some(ReadHandle(3)),
            pct: 55
        }
    );
}

// ---------------- 2.3 认领门 + 分派 ----------------

/// 认领分派纯函数（spec 场景逐条）。
#[test]
fn claim_gate_dispatches_by_extension() {
    assert_eq!(
        claim_file(Path::new("/a/main.rs")),
        Some(FileViewKind::Text)
    );
    assert_eq!(
        claim_file(Path::new("/a/net.lua")),
        Some(FileViewKind::Text)
    );
    assert_eq!(
        claim_file(Path::new("/a/README.md")),
        Some(FileViewKind::Markdown)
    );
    assert_eq!(claim_file(Path::new("/a/Cargo.toml")), None);
    assert_eq!(claim_file(Path::new("/a")), None);
    assert_eq!(claim_file(Path::new("/a/noext")), None);
    assert_eq!(
        claim_file(Path::new("/a/x.MD")),
        None,
        "spec: lowercase exact"
    );
}

/// 未认领 = 无任何可见变化（不开签、不问服务、不立 entry）。
#[app_core::tokio::test(crate = "app_core::tokio")]
async fn unclaimed_object_opens_nothing() {
    let (domain, opener) = wired_real();
    domain.open(PathBuf::from("/a/proj/Cargo.toml"));
    domain.open(PathBuf::from("/a/proj"));
    app_core::tokio::time::sleep(Duration::from_millis(80)).await;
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
#[app_core::tokio::test(crate = "app_core::tokio")]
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
    domain
        .vm
        .tell(FileEvent::FileChanged(FileChanged { path: f.0.clone() }))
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
    domain
        .vm
        .tell(FileEvent::FileChanged(FileChanged { path: f.0.clone() }))
        .try_send()
        .expect("push2");
    domain
        .vm
        .tell(FileEvent::FileChanged(FileChanged { path: f.0.clone() }))
        .try_send()
        .expect("push3");
    app_core::tokio::time::sleep(Duration::from_millis(80)).await;
    assert_eq!(domain.version(), v_dirty, "Dirty must be idempotent");
}

/// 重载：Dirty → 新读 → Ready 换新内容、chrome 消（state 回 Ready）。
#[app_core::tokio::test(crate = "app_core::tokio")]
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
    domain
        .vm
        .tell(FileEvent::FileChanged(FileChanged { path: f.0.clone() }))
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
                .map(|e| {
                    matches!(e.state, EntryState::Ready)
                        && e.file_content().as_deref() == Some("version two\n")
                })
                .unwrap_or(false)
        },
        Duration::from_secs(3),
    )
    .await;
    assert!(
        ok,
        "reload must land new content; snap={:?}",
        domain.snapshot()
    );
    assert!(domain.counters().reloads >= 1);
}

/// 重载失败（文件已删）→ Failed 点名，不是空内容（spec: Reload failure
/// shows the error）。
#[app_core::tokio::test(crate = "app_core::tokio")]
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
    assert!(
        ok,
        "reload failure must name the reason; snap={:?}",
        domain.snapshot()
    );
    let entry = entry_of(&domain, &f.0).expect("entry");
    assert!(
        entry.file_content().is_none(),
        "failed reload drops content"
    );
}

// ---------------- 2.5 关签 → 撤内容/停听 ----------------

/// 关签：entry 撤除（内容丢）、服务停听 —— 此后外部变更不再产生可见状态。
#[app_core::tokio::test(crate = "app_core::tokio")]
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
    assert!(
        entry_of(&domain, &f.0)
            .expect("entry")
            .file_content()
            .is_some()
    );
    // 关签（账本回边的转发面）
    domain.close(f.0.clone());
    let ok = wait_for(|| entry_of(&domain, &f.0).is_none(), Duration::from_secs(2)).await;
    assert!(
        ok,
        "entry must be dropped on close; snap={:?}",
        domain.snapshot()
    );
    assert_eq!(domain.counters().closes, 1);
    // 重复关签幂等
    domain.close(f.0.clone());
    app_core::tokio::time::sleep(Duration::from_millis(30)).await;
    assert_eq!(domain.counters().closes, 1, "close must be idempotent");
    // 停听后外部改动 → 无任何状态复活（worker 已 unwatch；即便有迟到
    // 推送，entry 已撤 → 忽略）
    std::fs::write(&f.0, "changed after close\n").expect("edit");
    app_core::tokio::time::sleep(Duration::from_millis(350)).await;
    assert!(
        entry_of(&domain, &f.0).is_none(),
        "no resurrection after close; snap={:?}",
        domain.snapshot()
    );
}

/// 关签后迟到的完成推送被丢弃（纯核直驱）。
#[app_core::tokio::test(crate = "app_core::tokio")]
async fn late_completion_after_close_is_ignored() {
    let (mut vm, _shared) = core_vm();
    let path = PathBuf::from("/a/proj/slow.rs");
    vm.entries.insert(
        ObjectKey::File(path.clone()),
        Entry {
            state: EntryState::Loading {
                handle: Some(ReadHandle(5)),
                pct: 40,
            },
            body: EntryBody::File {
                content: None,
                view: FileViewKind::Text,
            },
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
    let (_vm, shared) = core_vm();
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

// ---------------- 2.2 书信链：开签先于链、链落地 ----------------

/// 书信形态 entry 读口（快照断言用）。
fn missive_entry(domain: &DetailDomain, anchor: i64) -> Option<EntryView> {
    domain
        .snapshot()?
        .entries
        .get(&ObjectKey::Missive(anchor))
        .cloned()
}

/// 服务缺位也先开签：受理即调开签口（锚 id），失败态随后落（spec:
/// The chain tab opens before the chain arrives —— 开签不等链）。
#[app_core::tokio::test(crate = "app_core::tokio")]
async fn missive_opens_tab_before_chain_arrives() {
    let domain = DetailDomain::spawn(None, None, inert_answer_port());
    let opener = ProbeOpener::attach(domain.shared.clone());
    domain.open_missive(42);
    let ok = wait_for(
        || !opener.missive_calls().is_empty(),
        Duration::from_secs(2),
    )
    .await;
    assert!(ok, "开签必须先于链到达");
    assert_eq!(opener.missive_calls(), vec![42], "开签载荷 = 锚 id");
    // 服务缺位 → Failed 点名（不是空内容）
    let ok = wait_for(
        || {
            missive_entry(&domain, 42)
                .map(|e| matches!(e.state, EntryState::Failed { .. }))
                .unwrap_or(false)
        },
        Duration::from_secs(2),
    )
    .await;
    assert!(
        ok,
        "must land Failed with reason; snap={:?}",
        domain.snapshot()
    );
    let entry = missive_entry(&domain, 42).expect("entry");
    assert!(
        matches!(&entry.state, EntryState::Failed { reason } if reason.contains("书信服务未就绪")),
        "失败必须点名原因: {:?}",
        entry.state
    );
}

/// 真服务链落地：从中间成员开签 → 链 head→tail 有序、selected = 锚
/// （spec: Chain reads reply the whole chain in order / selection cursor）。
#[app_core::tokio::test(crate = "app_core::tokio")]
async fn missive_chain_lands_ordered_with_selection() {
    let svc = missive_subsystem::service::spawn_service(
        &app_core::tokio::runtime::Handle::current(),
        || {},
    )
    .expect("spawn missive-subsystem");
    // 绑定临时工作区，造三链：A(PhaseDone) → B(PhaseDone) → C(new)
    let dir = std::env::temp_dir().join(format!(
        "detail-chain-{}-{}",
        std::process::id(),
        missive_subsystem::store::now_ms()
    ));
    std::fs::create_dir_all(&dir).expect("temp ws");
    svc.tell(missive_subsystem::contract::SetWorkspaceReq {
        workspace_dir: dir.clone(),
    })
    .try_send()
    .expect("bind tell 必达");
    let a = create_missive(&svc, None, "head").await;
    complete_missive(&svc, a).await;
    let b = create_missive(&svc, Some(a), "mid").await;
    complete_missive(&svc, b).await;
    let c = create_missive(&svc, Some(b), "tail").await;

    let domain = DetailDomain::spawn(
        None,
        Some(Arc::new(MissiveServiceAdapter(svc))),
        inert_answer_port(),
    );
    let opener = ProbeOpener::attach(domain.shared.clone());
    domain.open_missive(b); // 中间成员开签（链读不从链头起）
    let ok = wait_for(
        || {
            missive_entry(&domain, b)
                .map(|e| matches!(e.state, EntryState::Ready))
                .unwrap_or(false)
        },
        Duration::from_secs(5),
    )
    .await;
    assert!(ok, "链必须落地; snap={:?}", domain.snapshot());
    assert_eq!(opener.missive_calls(), vec![b], "开签锚 = 首点 id");

    let entry = missive_entry(&domain, b).expect("entry");
    match &entry.body {
        EntryBody::Missive {
            chain, selected, ..
        } => {
            assert_eq!(
                chain.iter().map(|m| m.id).collect::<Vec<_>>(),
                vec![a, b, c],
                "head→tail 有序（从中间成员取回整链）"
            );
            assert_eq!(chain[0].title, "head", "全字段保留");
            assert_eq!(chain[2].title, "tail", "全字段保留");
            assert_eq!(*selected, b, "selected = 锚 id");
        }
        EntryBody::File { .. } => panic!("必须是书信形态"),
    }

    let _ = std::fs::remove_dir_all(&dir);
}

// ---------------- add-agent-ask-tool 3.1: 回答口缝 ----------------

/// 记录型回答口：捕获 `(id, text)`，回执恒 `Ok`（送达/记录编排另测）。
struct RecordingPort(Mutex<Vec<(i64, String)>>);

impl RecordingPort {
    fn handle() -> Arc<Self> {
        Arc::new(RecordingPort(Mutex::new(Vec::new())))
    }
    fn calls(&self) -> Vec<(i64, String)> {
        self.0.lock().expect("recording port").clone()
    }
}

impl AnswerPort for RecordingPort {
    fn submit(&self, id: i64, text: String) -> app_core::contract::PortFuture<Result<(), String>> {
        self.0.lock().expect("recording port").push((id, text));
        Box::pin(async { Ok(()) })
    }
}

/// task 3.1 (spec: submit dispatches … viewer SHALL NOT record/deliver)：
/// 回答经 `AnswerPort` 出域（原样携带 id + 文本），持链内容零改动 ——
/// InFlight 只动回答位；整轮往返（提交 → 回执 → 刷新）后链成员逐字段不变。
#[app_core::tokio::test(crate = "app_core::tokio")]
async fn answer_submit_dispatches_through_port_without_touching_content() {
    let svc = missive_subsystem::service::spawn_service(
        &app_core::tokio::runtime::Handle::current(),
        || {},
    )
    .expect("spawn missive-subsystem");
    let dir = std::env::temp_dir().join(format!(
        "detail-answer-{}-{}",
        std::process::id(),
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .expect("clock")
            .as_nanos()
    ));
    std::fs::create_dir_all(&dir).expect("temp ws");
    svc.tell(missive_subsystem::contract::SetWorkspaceReq {
        workspace_dir: dir.clone(),
    })
    .try_send()
    .expect("bind tell 必达");
    let q = create_missive(&svc, None, "question").await; // `new` 待答

    let recording = RecordingPort::handle();
    let domain = DetailDomain::spawn(
        None,
        Some(Arc::new(MissiveServiceAdapter(svc))),
        recording.clone(),
    );
    domain.open_missive(q);
    let ok = wait_for(
        || {
            missive_entry(&domain, q)
                .map(|e| matches!(e.state, EntryState::Ready))
                .unwrap_or(false)
        },
        Duration::from_secs(5),
    )
    .await;
    assert!(ok, "链必须落地; snap={:?}", domain.snapshot());

    let chain_fields =
        |domain: &DetailDomain| -> Vec<(i64, String, missive_subsystem::contract::Status)> {
            match &missive_entry(domain, q).expect("entry").body {
                EntryBody::Missive { chain, .. } => chain
                    .iter()
                    .map(|m| (m.id, m.title.clone(), m.status))
                    .collect(),
                EntryBody::File { .. } => panic!("书信形态"),
            }
        };
    let before = chain_fields(&domain);

    domain.answer(q, "答：用 A");

    // 出域：原样携带 id + 文本
    let dispatched = wait_for(
        || recording.calls() == vec![(q, "答：用 A".to_string())],
        Duration::from_secs(5),
    )
    .await;
    assert!(dispatched, "回答必须经口出域: {:?}", recording.calls());

    // 回执闭环：单飞位回到 Idle（settle 翻位 = 刷新已跑）
    let settled = wait_for(
        || {
            missive_entry(&domain, q)
                .map(|e| matches!(&e.body, EntryBody::Missive { answer, .. } if *answer == AnswerFlow::Idle))
                .unwrap_or(false)
        },
        Duration::from_secs(5),
    )
    .await;
    assert!(settled, "回执必须闭环; snap={:?}", domain.snapshot());

    // 持链内容零改动（stub 不记录 → 刷新拉回同一条链）
    assert_eq!(
        chain_fields(&domain),
        before,
        "提交与刷新都不得改动持链内容"
    );
    let _ = std::fs::remove_dir_all(&dir);
}

// ---------------- 2.3 一链一签去重（design D3） ----------------

/// 立一条已落地的书信 entry（纯核直驱的落地面）。
fn insert_landed(vm: &mut DetailContentVM, anchor: i64, chain: Vec<MissiveInfo>) {
    vm.entries.insert(
        ObjectKey::Missive(anchor),
        Entry {
            state: EntryState::Ready,
            body: EntryBody::Missive {
                chain,
                selected: anchor,
                answer: AnswerFlow::Idle,
            },
        },
    );
}

/// spec: Clicking another node of an open chain selects it —— 链含目标 id
/// = 激活既有签 + 光标翻转；不另开签、不重取链。
#[app_core::tokio::test(crate = "app_core::tokio")]
async fn chain_member_click_selects_existing_tab_without_refetch() {
    let (mut vm, shared) = core_vm();
    let opener = ProbeOpener::attach(shared.clone());
    insert_landed(&mut vm, 1, chain_of(&[1, 2, 3]));

    vm.on_open_missive(3).await; // 点已落地链内的另一成员

    assert_eq!(vm.entries.len(), 1, "不另开签");
    assert!(
        vm.entries.contains_key(&ObjectKey::Missive(1)),
        "键 = 首点锚，终身不变"
    );
    let e = vm.entries.get(&ObjectKey::Missive(1)).expect("entry");
    match &e.body {
        EntryBody::Missive { selected, .. } => assert_eq!(*selected, 3, "光标翻到目标"),
        EntryBody::File { .. } => panic!("书信形态"),
    }
    assert_eq!(opener.missive_calls(), vec![1], "激活的是既有签（锚 1）");
    assert_eq!(shared.counters().open_asks, 0, "不重取链");
    assert_eq!(shared.counters().opens, 1, "一次受理");
}

/// spec: Repeated intent for the same missive selects the tab —— 同锚重复
/// （已落地）= 选签、零二读、零新签。
#[app_core::tokio::test(crate = "app_core::tokio")]
async fn repeated_anchor_intent_selects_without_second_request() {
    let (mut vm, shared) = core_vm();
    let opener = ProbeOpener::attach(shared.clone());
    insert_landed(&mut vm, 1, chain_of(&[1, 2, 3]));

    vm.on_open_missive(1).await;

    assert_eq!(vm.entries.len(), 1, "零新签");
    assert_eq!(opener.missive_calls(), vec![1], "选中既有签");
    assert_eq!(shared.counters().open_asks, 0, "零二读");
    let e = vm.entries.get(&ObjectKey::Missive(1)).expect("entry");
    match &e.body {
        EntryBody::Missive {
            selected, chain, ..
        } => {
            assert_eq!(*selected, 1, "光标不动（本来就是锚）");
            assert_eq!(chain.len(), 3, "链不动");
        }
        EntryBody::File { .. } => panic!("书信形态"),
    }
}

/// spec: Intents racing an in-flight load open separate tabs —— 链在途
/// （成员关系未知）点另一 id = 各开各签，不合并、不干扰在途签。
#[app_core::tokio::test(crate = "app_core::tokio")]
async fn racing_intent_during_inflight_load_opens_separate_tab() {
    let (mut vm, shared) = core_vm();
    let opener = ProbeOpener::attach(shared.clone());
    // 签 1 的链在途：Loading、链位空（无从判 2 是否同链）
    vm.entries.insert(
        ObjectKey::Missive(1),
        Entry {
            state: EntryState::Loading {
                handle: None,
                pct: 0,
            },
            body: EntryBody::Missive {
                chain: Vec::new(),
                selected: 1,
                answer: AnswerFlow::Idle,
            },
        },
    );

    vm.on_open_missive(2).await;

    assert_eq!(vm.entries.len(), 2, "各开各签、不合并");
    assert!(
        vm.entries.contains_key(&ObjectKey::Missive(1)),
        "在途签保留"
    );
    assert!(vm.entries.contains_key(&ObjectKey::Missive(2)), "新签独立");
    let first = vm.entries.get(&ObjectKey::Missive(1)).expect("entry");
    assert!(
        matches!(first.state, EntryState::Loading { .. }),
        "在途签不受干扰"
    );
    assert_eq!(opener.missive_calls(), vec![2], "只开新签");
    assert_eq!(shared.counters().open_asks, 1, "只有新签取链");
}

// ---------------- 2.4 错误与关闭生命周期 ----------------

/// spec: A failed chain request shows the reason —— 未知 id 点名原因、
/// 不返回部分链。
#[app_core::tokio::test(crate = "app_core::tokio")]
async fn unknown_missive_fails_with_named_reason() {
    let ws = TempWorkspace::new(&app_core::tokio::runtime::Handle::current()).await;
    let domain = DetailDomain::spawn(
        None,
        Some(Arc::new(MissiveServiceAdapter(ws.svc.clone()))),
        inert_answer_port(),
    );

    domain.open_missive(999_999);

    let ok = wait_for(
        || {
            missive_entry(&domain, 999_999)
                .map(|e| {
                    matches!(&e.state, EntryState::Failed { reason }
                    if reason.contains("不存在"))
                })
                .unwrap_or(false)
        },
        Duration::from_secs(3),
    )
    .await;
    assert!(ok, "未知 id 必须点名原因; snap={:?}", domain.snapshot());
}

/// spec: A failed chain request shows the reason —— 未绑工作区点名原因
/// （服务在、库未开 —— 与句柄缺席（task 2.2 用例）区分）。
#[app_core::tokio::test(crate = "app_core::tokio")]
async fn unbound_workspace_fails_with_named_reason() {
    let svc = missive_subsystem::service::spawn_service(
        &app_core::tokio::runtime::Handle::current(),
        || {},
    )
    .expect("spawn missive-subsystem"); // 不绑工作区
    let domain = DetailDomain::spawn(
        None,
        Some(Arc::new(MissiveServiceAdapter(svc))),
        inert_answer_port(),
    );

    domain.open_missive(7);

    let ok = wait_for(
        || {
            missive_entry(&domain, 7)
                .map(|e| {
                    matches!(&e.state, EntryState::Failed { reason }
                    if reason.contains("工作区未绑定"))
                })
                .unwrap_or(false)
        },
        Duration::from_secs(3),
    )
    .await;
    assert!(ok, "未绑工作区必须点名原因; snap={:?}", domain.snapshot());
}

/// spec: A failed chain request shows the reason —— 超时点名原因（seam 缩
/// 截止 + 大链走链必超窗；走链在阻塞池，信箱不受累）。
#[app_core::tokio::test(crate = "app_core::tokio")]
async fn chain_read_timeout_fails_with_named_reason() {
    let ws = TempWorkspace::new(&app_core::tokio::runtime::Handle::current()).await;
    // 第二连接直插 5000 节点线性链：walk ≈ 1.5 万条语句 ≫ 2ms 窗
    {
        use missive_subsystem::store::MissiveStore;
        let mut store = missive_subsystem::store::sqlite::SqliteStore::open(
            &missive_subsystem::store::store_path(&ws.dir),
        )
        .expect("second connection");
        let mut prev: Option<i64> = None;
        for i in 0..5000 {
            let node = store
                .create(missive_subsystem::store::NewMissive {
                    title: format!("n{i}"),
                    content: "c".into(),
                    missive_type: Default::default(),
                    from_session: None,
                    to_session: None,
                    from: missive_subsystem::contract::Actor {
                        kind: missive_subsystem::contract::ActorType::Agent,
                        id: "agent-1".into(),
                    },
                    to: missive_subsystem::contract::Actor {
                        kind: missive_subsystem::contract::ActorType::User,
                        id: "user-1".into(),
                    },
                    solution: None,
                    project: None,
                    prev,
                })
                .expect("insert");
            prev = Some(node.id);
        }
    }

    let domain = DetailDomain::spawn(
        None,
        Some(Arc::new(MissiveServiceAdapter(ws.svc.clone()))),
        inert_answer_port(),
    );
    *domain.shared.ask_timeout.lock().expect("seam") = Some(Duration::from_millis(2));

    domain.open_missive(2500);

    let ok = wait_for(
        || {
            missive_entry(&domain, 2500)
                .map(|e| {
                    matches!(&e.state, EntryState::Failed { reason }
                    if reason.contains("超时"))
                })
                .unwrap_or(false)
        },
        Duration::from_secs(5),
    )
    .await;
    assert!(ok, "超时必须点名原因; snap={:?}", domain.snapshot());
}

/// spec: Closing a chain tab drops the chain / A late chain reply is
/// discarded —— 关签即丢、晚到回执静默弃、重开重新取。
#[app_core::tokio::test(crate = "app_core::tokio")]
async fn close_drops_chain_late_reply_discarded_and_reopen_refetches() {
    let (mut vm, shared) = core_vm();
    let opener = ProbeOpener::attach(shared.clone());
    insert_landed(&mut vm, 1, chain_of(&[1, 2]));

    // 关签即丢（账本回边 → close_missive）
    vm.on_close_missive(1);
    assert!(vm.entries.is_empty(), "关签即丢链");
    assert_eq!(shared.counters().closes, 1);
    // 重复关签幂等
    vm.on_close_missive(1);
    assert_eq!(shared.counters().closes, 1, "close 幂等");

    // 在途回执落已关条目 → 静默弃（零复活、零发布）
    let v = vm.version;
    vm.settle_chain(1, Ok(chain_of(&[1, 2])));
    assert!(vm.entries.is_empty(), "晚到回执不复活状态");
    assert_eq!(vm.version, v, "零发布");

    // 重开 = 全新取链（新 entry、新 ask）
    vm.on_open_missive(1).await;
    assert!(
        vm.entries.contains_key(&ObjectKey::Missive(1)),
        "重开立新 entry"
    );
    assert_eq!(shared.counters().open_asks, 1, "重开重新取链");
    assert_eq!(opener.missive_calls(), vec![1]);
}
