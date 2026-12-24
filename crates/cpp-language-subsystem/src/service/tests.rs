//! 实例态契约（tasks 2.2/2.3/3.2/3.3；clean-batch 改 **真 actor 直驱**）：
//! 假 clangd 桩（真实子进程）+ tokio runtime + 捕获型推口。fixture/桩以
//! `cpp-` 前缀 pid 隔离。**spawn 类测试 `#[cfg(unix)]`**；解析/配置类跨平台
//! （PATH 经 `path_override` 注入, 不碰进程环境）。
// add-core-logging 3.3: 测试模块豁免 — smoke 输出是验收信息
#![allow(clippy::print_stdout)]

use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use super::CppIndexService;
use crate::contract::{
    CppEvents, GetState, IndexChanged, IndexSnapshot, SearchCall, SearchHits, SetClangdPathReq,
    SetRootsReq, WatchReq,
};
use crate::test_support::write_stub_clangd;
use crate::types::{ClangdSource, DiagnosticSeverity, IndexPhase, IndexStatus};
use app_core::kameo::actor::ActorRef;

/// 捕获型推口。
#[derive(Clone, Default)]
struct PushCapture(Arc<Mutex<Vec<IndexChanged>>>);

impl CppEvents for PushCapture {
    fn on_index_changed(&self, event: IndexChanged) {
        self.0.lock().expect("capture poisoned").push(event);
    }
}

impl PushCapture {
    fn snapshots(&self) -> Vec<IndexSnapshot> {
        self.0
            .lock()
            .expect("capture poisoned")
            .iter()
            .map(|e| e.0.clone())
            .collect()
    }
    fn len(&self) -> usize {
        self.0.lock().expect("capture poisoned").len()
    }
}

fn spawn(path_override: Option<String>) -> ActorRef<CppIndexService> {
    CppIndexService::spawn_bridged(path_override)
}

fn watch(me: &ActorRef<CppIndexService>, cap: &PushCapture, ws: Option<PathBuf>) {
    me.tell(WatchReq {
        vm: Arc::new(cap.clone()),
        workspace_dir: ws,
    })
    .try_send()
    .expect("watch 必达");
}

async fn inject(
    me: &ActorRef<CppIndexService>,
    roots: Vec<PathBuf>,
    ws: Option<PathBuf>,
) -> Result<(), String> {
    me.ask(SetRootsReq {
        roots,
        workspace_dir: ws,
    })
    .await
    .map_err(|e| match e {
        app_core::kameo::error::SendError::HandlerError(s) => s,
        other => format!("{other:?}"),
    })
}

async fn configure(me: &ActorRef<CppIndexService>, ws: &Path, dir: &Path) -> Result<(), String> {
    me.ask(SetClangdPathReq {
        workspace_dir: ws.to_path_buf(),
        clangd_dir: dir.to_path_buf(),
    })
    .await
    .map_err(|e| match e {
        app_core::kameo::error::SendError::HandlerError(s) => s,
        other => format!("{other:?}"),
    })
}

async fn search(me: &ActorRef<CppIndexService>, query: &str) -> SearchHits {
    let (tx, rx) = app_core::tokio::sync::oneshot::channel();
    me.tell(SearchCall {
        query: query.to_string(),
        reply: tx,
    })
    .try_send()
    .expect("search 必达");
    let hits = app_core::tokio::time::timeout(Duration::from_secs(5), rx)
        .await
        .expect("搜索回执须 5s 内到达")
        .expect("回执通道在");
    assert_eq!(hits.query, query, "回执回显 query (design D7)");
    hits
}

async fn state(me: &ActorRef<CppIndexService>) -> IndexStatus {
    me.ask(GetState).await.expect("get_state").status
}

async fn diagnostics(me: &ActorRef<CppIndexService>) -> Vec<crate::types::CppDiagnostic> {
    me.ask(GetState)
        .await
        .expect("get_state")
        .diagnostics
        .to_vec()
}

async fn wait_until(mut cond: impl FnMut() -> bool, timeout: Duration) -> bool {
    let deadline = Instant::now() + timeout;
    while !cond() {
        if Instant::now() >= deadline {
            return false;
        }
        app_core::tokio::time::sleep(Duration::from_millis(2)).await;
    }
    true
}

/// 轮询等待分析终点（Idle/Failed）。
async fn wait_settled(me: &ActorRef<CppIndexService>) -> IndexStatus {
    let deadline = Instant::now() + Duration::from_secs(10);
    loop {
        let st = state(me).await;
        match st.phase {
            IndexPhase::Idle | IndexPhase::Failed => return st,
            IndexPhase::Empty => panic!("等待中出现 Empty (未注入?): {st:?}"),
            IndexPhase::InProgress => {
                assert!(Instant::now() < deadline, "等待落定超时: {st:?}");
                app_core::tokio::time::sleep(Duration::from_millis(2)).await;
            }
        }
    }
}

/// 轮询等待诊断非空。
async fn wait_diags(me: &ActorRef<CppIndexService>) -> bool {
    let deadline = Instant::now() + Duration::from_secs(5);
    loop {
        if !diagnostics(me).await.is_empty() {
            return true;
        }
        if Instant::now() >= deadline {
            return false;
        }
        app_core::tokio::time::sleep(Duration::from_millis(5)).await;
    }
}

/// 轮询等待状态谓词。
async fn wait_state(me: &ActorRef<CppIndexService>, pred: impl Fn(&IndexStatus) -> bool) -> bool {
    let deadline = Instant::now() + Duration::from_secs(5);
    loop {
        if pred(&state(me).await) {
            return true;
        }
        if Instant::now() >= deadline {
            return false;
        }
        app_core::tokio::time::sleep(Duration::from_millis(5)).await;
    }
}

fn write_fixture(tag: &str, files: &[(&str, &str)]) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("cpp-fx-{tag}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    for (rel, content) in files {
        let path = dir.join(rel);
        std::fs::create_dir_all(path.parent().expect("fixture parent")).expect("mkdir fixture");
        std::fs::write(&path, content).expect("write fixture");
    }
    dir
}

fn temp_ws(tag: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("cpp-ws-{tag}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).expect("mkdir ws");
    dir
}

fn stub_dir(tag: &str) -> PathBuf {
    write_stub_clangd(&std::env::temp_dir().join(format!("cpp-stub-{tag}-{}", std::process::id())))
}

fn cleanup(dir: &Path) {
    let _ = std::fs::remove_dir_all(dir);
}

// ---------- 注入 → 搜索 → 快照 → 清空 ----------

#[cfg(unix)]
#[app_core::tokio::test(crate = "app_core::tokio", flavor = "multi_thread", worker_threads = 2)]
async fn set_roots_acks_searches_and_clears() {
    let me = spawn(None);
    let cap = PushCapture::default();
    watch(&me, &cap, None);
    let ws = temp_ws("main");
    let stub = stub_dir("main");
    let fx = write_fixture(
        "main",
        &[("src/a.cpp", "int a;\n"), ("src/b.h", "#pragma once\n")],
    );

    assert_eq!(configure(&me, &ws, &stub).await, Ok(()), "合法目录受理");
    assert_eq!(
        state(&me).await.configured_dir,
        Some(stub.clone()),
        "配置即刻进状态"
    );

    assert_eq!(
        inject(&me, vec![fx.clone()], Some(ws.clone())).await,
        Ok(())
    );
    let st = wait_settled(&me).await;
    assert_eq!(st.phase, IndexPhase::Idle, "{st:?}");
    assert_eq!(st.roots, vec![fx.clone()]);
    assert_eq!(st.clangd_source, ClangdSource::Configured, "配置目录命中");
    assert_eq!(st.file_count, 2, "握手后清点源文件");
    assert!(st.elapsed_ms.is_some(), "Idle 含耗时");

    let hits = search(&me, "stub").await.hits;
    assert_eq!(hits.len(), 1, "桩固定一命中: {hits:?}");
    let h = &hits[0];
    assert_eq!(h.name, "stub_connect");
    assert_eq!(h.kind, crate::types::SymbolKind::Function);
    assert!(
        h.file.starts_with(&fx),
        "uri 解码回注入 root 下: {:?}",
        h.file
    );
    assert_eq!((h.line, h.col), (5, 10), "LSP 0-based → 1-based");

    assert!(wait_diags(&me).await, "诊断到达");
    let diags = diagnostics(&me).await;
    assert!(!diags.is_empty(), "诊断到达: {:?}", state(&me).await);
    let d = &diags[0];
    assert!(d.file.starts_with(&fx), "诊断 uri 解码: {:?}", d.file);
    assert_eq!((d.line, d.col), (1, 1));
    assert_eq!(d.severity, DiagnosticSeverity::Error);
    assert_eq!(d.message, "stub diagnostic");

    assert_eq!(inject(&me, vec![], Some(ws.clone())).await, Ok(()));
    let st = state(&me).await;
    assert_eq!(st.phase, IndexPhase::Empty, "空注入即刻 Empty");
    assert!(st.roots.is_empty());
    assert!(search(&me, "stub").await.hits.is_empty());
    assert!(diagnostics(&me).await.is_empty(), "清空后诊断为空");

    cleanup(&fx);
    cleanup(&ws);
    cleanup(&stub);
}

#[app_core::tokio::test(crate = "app_core::tokio", flavor = "multi_thread", worker_threads = 2)]
async fn search_without_workspace_is_empty() {
    let me = spawn(None);
    assert!(
        search(&me, "anything").await.hits.is_empty(),
        "无 workspace → 空列表"
    );
}

// ---------- EOF → Failed + pending 配对 ----------

#[cfg(unix)]
#[app_core::tokio::test(crate = "app_core::tokio", flavor = "multi_thread", worker_threads = 2)]
async fn process_exit_fails_and_drains_pending() {
    let me = spawn(None);
    let ws = temp_ws("eof");
    let stub = stub_dir("eof");
    let fx = write_fixture("eof", &[("x.cpp", "int x;\n")]);
    assert_eq!(configure(&me, &ws, &stub).await, Ok(()));
    assert_eq!(
        inject(&me, vec![fx.clone()], Some(ws.clone())).await,
        Ok(())
    );
    assert_eq!(wait_settled(&me).await.phase, IndexPhase::Idle);

    // 查询触发自杀 → 在途回执空表 (不悬挂) + 状态 Failed。
    let hits = search(&me, "die").await;
    assert!(hits.hits.is_empty(), "进程死后的在途查询回空表: {hits:?}");
    assert!(
        wait_state(&me, |s| s.phase == IndexPhase::Failed).await,
        "EOF → Failed: {:?}",
        state(&me).await
    );
    let st = state(&me).await;
    let err = st.error.expect("Failed 带原因");
    assert!(err.contains("clangd exited"), "EOF 原因: {err}");

    assert!(
        search(&me, "anything").await.hits.is_empty(),
        "Failed 后查询仍答空表"
    );

    cleanup(&fx);
    cleanup(&ws);
    cleanup(&stub);
}

// ---------- 代际丢弃陈旧应答 ----------

#[cfg(unix)]
#[app_core::tokio::test(crate = "app_core::tokio", flavor = "multi_thread", worker_threads = 2)]
async fn stale_generation_never_lands() {
    let me = spawn(None);
    let ws = temp_ws("stale");
    let stub = stub_dir("stale");
    let a = write_fixture("stale-a", &[("a.cpp", "int a;\n")]);
    let b = write_fixture("stale-b", &[("b.cpp", "int b;\n")]);
    assert_eq!(configure(&me, &ws, &stub).await, Ok(()));

    assert_eq!(inject(&me, vec![a.clone()], Some(ws.clone())).await, Ok(()));
    assert_eq!(wait_settled(&me).await.phase, IndexPhase::Idle);
    assert!(wait_diags(&me).await, "A 诊断到达");

    // 接管: begin 清诊断 + 代际递增 → 旧线程任何后续写点被丢。
    assert_eq!(inject(&me, vec![b.clone()], Some(ws.clone())).await, Ok(()));
    let deadline = Instant::now() + Duration::from_secs(10);
    loop {
        for d in diagnostics(&me).await {
            assert!(d.file.starts_with(&b), "陈旧诊断落地 (代际守卫失效): {d:?}");
        }
        let st = state(&me).await;
        if matches!(st.phase, IndexPhase::Idle | IndexPhase::Failed) {
            break;
        }
        assert!(Instant::now() < deadline, "等 B 落定超时: {st:?}");
        app_core::tokio::time::sleep(Duration::from_millis(2)).await;
    }
    assert!(wait_diags(&me).await, "B 诊断到达");
    for d in diagnostics(&me).await {
        assert!(d.file.starts_with(&b), "诊断只属 B: {d:?}");
    }
    let hits = search(&me, "stub").await.hits;
    assert!(hits.iter().all(|h| h.file.starts_with(&b)), "{hits:?}");

    cleanup(&a);
    cleanup(&b);
    cleanup(&ws);
    cleanup(&stub);
}

// ---------- watch / 推送纪律 ----------

#[app_core::tokio::test(crate = "app_core::tokio", flavor = "multi_thread", worker_threads = 2)]
async fn watch_pushes_current_state() {
    let me = spawn(None);
    let cap = PushCapture::default();
    watch(&me, &cap, None);
    assert!(
        wait_until(|| cap.len() >= 1, Duration::from_secs(3)).await,
        "握手即推现状"
    );
    let snaps = cap.snapshots();
    assert_eq!(snaps[0].status.phase, IndexPhase::Empty, "现状 = 空态");
}

#[test]
fn push_due_respects_interval_and_force() {
    let t0 = Instant::now();
    assert!(CppIndexService::push_due(None, false, t0));
    assert!(!CppIndexService::push_due(
        Some(t0),
        false,
        t0 + Duration::from_millis(999)
    ));
    assert!(CppIndexService::push_due(
        Some(t0),
        false,
        t0 + Duration::from_secs(1)
    ));
    assert!(CppIndexService::push_due(
        Some(t0),
        true,
        t0 + Duration::from_millis(1)
    ));
}

#[cfg(unix)]
#[app_core::tokio::test(crate = "app_core::tokio", flavor = "multi_thread", worker_threads = 2)]
async fn pushes_transitions_throttles_and_flushes_trailing() {
    let me = spawn(None);
    let cap = PushCapture::default();
    watch(&me, &cap, None);
    let ws = temp_ws("push");
    let stub = stub_dir("push");
    let fx = write_fixture("push", &[("x.cpp", "int x;\n")]);
    assert_eq!(configure(&me, &ws, &stub).await, Ok(()));

    assert!(wait_until(|| cap.len() >= 1, Duration::from_secs(3)).await);
    let base = cap.len();
    assert_eq!(
        inject(&me, vec![fx.clone()], Some(ws.clone())).await,
        Ok(())
    );
    assert!(
        wait_until(|| cap.len() >= base + 1, Duration::from_secs(3)).await,
        "注入即推"
    );
    let snaps = cap.snapshots();
    assert_eq!(snaps.last().unwrap().status.phase, IndexPhase::InProgress);
    assert!(
        snaps.last().unwrap().diagnostics.is_empty(),
        "InProgress 封无诊断"
    );

    assert_eq!(wait_settled(&me).await.phase, IndexPhase::Idle);
    // Idle 翻转推 + 尾推带诊断 (节流跳过 → 1s 尾推必达)。
    assert!(
        wait_until(
            || cap
                .snapshots()
                .iter()
                .any(|s| s.status.phase == IndexPhase::Idle && !s.diagnostics.is_empty()),
            Duration::from_secs(5)
        )
        .await,
        "Idle 封最终携带诊断 (尾推必达): {} 封",
        cap.len()
    );

    cleanup(&fx);
    cleanup(&ws);
    cleanup(&stub);
}

#[cfg(unix)]
#[app_core::tokio::test(crate = "app_core::tokio", flavor = "multi_thread", worker_threads = 2)]
async fn no_watcher_means_zero_pushes() {
    let me = spawn(None); // 不握手
    let cap = PushCapture::default();
    let ws = temp_ws("nopush");
    let stub = stub_dir("nopush");
    let fx = write_fixture("nopush", &[("x.cpp", "int x;\n")]);
    assert_eq!(configure(&me, &ws, &stub).await, Ok(()));
    assert_eq!(
        inject(&me, vec![fx.clone()], Some(ws.clone())).await,
        Ok(())
    );
    assert_eq!(wait_settled(&me).await.phase, IndexPhase::Idle);
    // 无 watcher: 推口未注册 → 零推送 (cap 未 watch)。
    assert_eq!(cap.len(), 0, "无 watcher 零推送");
    cleanup(&fx);
    cleanup(&ws);
    cleanup(&stub);
}

// ---------- 配置写路径 ----------

#[app_core::tokio::test(crate = "app_core::tokio", flavor = "multi_thread", worker_threads = 2)]
async fn set_clangd_path_rejects_without_writing() {
    let me = spawn(None);
    let ws = temp_ws("reject");
    let err = configure(&me, Path::new(""), Path::new("/nowhere"))
        .await
        .expect_err("无 workspace 拒绝");
    assert!(err.contains("no workspace"), "{err}");

    let empty_dir = temp_ws("reject-dir");
    let err = configure(&me, &ws, &empty_dir)
        .await
        .expect_err("无产物拒绝");
    assert!(
        err.contains("does not contain a clangd executable"),
        "{err}"
    );
    assert!(
        !app_core::config::path(&ws, "clangd").exists(),
        "拒绝零写入"
    );
    assert_eq!(state(&me).await.configured_dir, None, "拒绝不改状态");

    cleanup(&ws);
    cleanup(&empty_dir);
}

#[app_core::tokio::test(crate = "app_core::tokio", flavor = "multi_thread", worker_threads = 2)]
async fn set_clangd_path_accepts_and_persists_once() {
    let me = spawn(None);
    let ws = temp_ws("accept");
    let stub = stub_dir("accept");

    assert_eq!(configure(&me, &ws, &stub).await, Ok(()), "合法目录受理");
    let file = app_core::config::path(&ws, "clangd");
    assert!(file.exists(), "配置文件由服务写出");
    assert_eq!(
        app_core::config::load::<String>(&file).as_deref(),
        Some(stub.to_str().unwrap()),
        "内容 = 提交目录"
    );
    assert_eq!(state(&me).await.configured_dir, Some(stub.clone()));

    assert_eq!(configure(&me, &ws, &stub).await, Ok(()));
    let files: Vec<_> = std::fs::read_dir(&ws)
        .unwrap()
        .flatten()
        .map(|e| e.file_name())
        .collect();
    assert_eq!(files.len(), 1, "只有一份配置文件: {files:?}");

    cleanup(&ws);
    cleanup(&stub);
}

#[app_core::tokio::test(crate = "app_core::tokio", flavor = "multi_thread", worker_threads = 2)]
async fn corrupt_config_resolves_to_defaults() {
    let me = spawn(Some(String::new())); // PATH 缝 = 空 → 解析必失败
    let ws = temp_ws("corrupt");
    std::fs::write(app_core::config::path(&ws, "clangd"), "{oops").expect("写坏配置");
    let fx = write_fixture("corrupt", &[("x.cpp", "int x;\n")]);
    let err = inject(&me, vec![fx.clone()], Some(ws.clone()))
        .await
        .expect_err("无 clangd 失败");
    assert!(err.contains("clangd not found"), "{err}");
    let st = state(&me).await;
    assert_eq!(st.configured_dir, None, "坏配置回落默认");
    assert_eq!(st.phase, IndexPhase::Failed, "失败可见: {st:?}");
    assert!(
        st.error
            .as_deref()
            .is_some_and(|e| e.contains("clangd not found"))
    );

    cleanup(&fx);
    cleanup(&ws);
}

#[app_core::tokio::test(crate = "app_core::tokio", flavor = "multi_thread", worker_threads = 2)]
async fn missing_config_starts_clean() {
    let me = spawn(Some(String::new()));
    let ws = temp_ws("missing");
    let fx = write_fixture("missing", &[("x.cpp", "int x;\n")]);
    assert!(
        inject(&me, vec![fx.clone()], Some(ws.clone()))
            .await
            .is_err(),
        "无配置 + 无 PATH → 失败可见"
    );
    assert_eq!(state(&me).await.configured_dir, None, "缺失配置 = 默认");
    assert!(
        !app_core::config::path(&ws, "clangd").exists(),
        "注入不写配置文件"
    );

    cleanup(&fx);
    cleanup(&ws);
}

#[cfg(unix)]
#[app_core::tokio::test(crate = "app_core::tokio", flavor = "multi_thread", worker_threads = 2)]
async fn fallback_hint_visible_in_status() {
    let ws = temp_ws("hint");
    let stub = stub_dir("hint");
    app_core::config::save(
        &app_core::config::path(&ws, "clangd"),
        &"/nonexistent/clangd-dir".to_string(),
    )
    .expect("写陈旧配置");
    let me = spawn(Some(stub.to_string_lossy().into_owned())); // PATH 缝指向桩

    let fx = write_fixture("hint", &[("x.cpp", "int x;\n")]);
    assert_eq!(
        inject(&me, vec![fx.clone()], Some(ws.clone())).await,
        Ok(()),
        "回落 PATH 成功"
    );
    let st = wait_settled(&me).await;
    assert_eq!(st.phase, IndexPhase::Idle, "{st:?}");
    assert_eq!(st.clangd_source, ClangdSource::Path, "回落来源");
    let hint = st.resolution_hint.expect("回落必带提示");
    assert!(
        hint.contains("missed") && hint.contains("PATH"),
        "提示点名配置被跳过: {hint}"
    );
    assert_eq!(
        st.configured_dir,
        Some(PathBuf::from("/nonexistent/clangd-dir"))
    );

    cleanup(&fx);
    cleanup(&ws);
    cleanup(&stub);
}

#[cfg(unix)]
#[app_core::tokio::test(crate = "app_core::tokio", flavor = "multi_thread", worker_threads = 2)]
async fn accepted_path_respawns_active_process() {
    let me = spawn(None);
    let cap = PushCapture::default();
    watch(&me, &cap, None);
    let ws = temp_ws("respawn");
    let stub_a = stub_dir("respawn-a");
    let stub_b_dir =
        std::env::temp_dir().join(format!("cpp-stub-respawn-b-{}", std::process::id()));
    let stub_b = write_stub_clangd(&stub_b_dir);
    let fx = write_fixture("respawn", &[("x.cpp", "int x;\n")]);

    assert_eq!(configure(&me, &ws, &stub_a).await, Ok(()));
    assert_eq!(
        inject(&me, vec![fx.clone()], Some(ws.clone())).await,
        Ok(())
    );
    let st = wait_settled(&me).await;
    assert_eq!(st.phase, IndexPhase::Idle);
    assert_eq!(st.clangd_source, ClangdSource::Configured);

    let before = cap.len();
    assert_eq!(configure(&me, &ws, &stub_b).await, Ok(()), "新配置受理");
    assert!(
        wait_until(
            || cap.snapshots()[before.min(cap.len())..].iter().any(|s| {
                s.status.phase == IndexPhase::InProgress
                    && s.status.configured_dir == Some(stub_b.clone())
            }),
            Duration::from_secs(5)
        )
        .await,
        "重启推 InProgress + 新配置: {} 封",
        cap.len()
    );
    let st = wait_settled(&me).await;
    assert_eq!(st.phase, IndexPhase::Idle, "重启后回落 Idle: {st:?}");
    assert_eq!(st.configured_dir, Some(stub_b.clone()));
    assert!(!search(&me, "stub").await.hits.is_empty(), "重启未楔死");

    cleanup(&fx);
    cleanup(&ws);
    cleanup(&stub_a);
    cleanup(&stub_b_dir);
}

/// 诊断 didClose 后不丢 + 搜索仍可用（design D2 option B：空推送不覆盖）。
#[cfg(unix)]
#[app_core::tokio::test(crate = "app_core::tokio", flavor = "multi_thread", worker_threads = 2)]
async fn diagnostics_persist_after_didclose_and_search_still_works() {
    let me = spawn(None);
    let ws = temp_ws("persist");
    let stub = stub_dir("persist");
    let fx = write_fixture("persist", &[("x.cpp", "int x;\n")]);
    assert_eq!(configure(&me, &ws, &stub).await, Ok(()));
    assert_eq!(
        inject(&me, vec![fx.clone()], Some(ws.clone())).await,
        Ok(())
    );
    assert_eq!(wait_settled(&me).await.phase, IndexPhase::Idle);
    assert!(wait_diags(&me).await, "诊断到达");
    // didClose 空推送后诊断仍在（空推送不覆盖）。
    app_core::tokio::time::sleep(Duration::from_millis(500)).await;
    assert!(
        !diagnostics(&me).await.is_empty(),
        "didClose 空推送不抹诊断"
    );
    assert!(!search(&me, "stub").await.hits.is_empty(), "搜索仍可用");

    cleanup(&fx);
    cleanup(&ws);
    cleanup(&stub);
}
