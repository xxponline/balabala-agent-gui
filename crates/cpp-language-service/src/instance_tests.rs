//! 实例态契约（tasks 2.2 / 2.3 / 3.2 / 3.3）——对齐 lua
//! `instance_tests.rs` 形态：不使用全局锁，每测自建实例与出站记录，
//! fixture/桩以 `cpp-` 前缀 pid 隔离。
//!
//! **spawn 类测试 `#[cfg(unix)]`**（脚本桩, design D12）；解析/配置类
//! 跨平台（不 spawn、PATH 经 `path_override` 注入, 不碰进程环境）。
// add-core-logging 3.3: 测试模块豁免 — smoke 输出是验收信息
#![allow(clippy::print_stdout)]

use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::{Duration, Instant};

use futures::executor::block_on;
use service_core::{Corr, Envelope, Payload, Service};

use super::{CppIndexService, push_due};
use crate::contract::{
    KIND_CPP_INDEX_CHANGED, KIND_CPP_OP_REPLY, KIND_CPP_SEARCH, KIND_CPP_SEARCH_REPLY,
    KIND_CPP_SET_CLANGD_PATH, KIND_CPP_SET_ROOTS, KIND_CPP_WATCH, IndexSnapshot, OpResult,
    SearchHits, SearchReq, SetClangdPathReq, SetRootsReq, WatchReq,
};
use crate::test_support::write_stub_clangd;
use crate::testkit::{TestMessaging, ask, tell, test_ctx};
use crate::types::{ClangdSource, DiagnosticSeverity, IndexPhase, IndexStatus};

const TARGET: service_core::InstanceId = service_core::InstanceId(1);
const CALLER: service_core::InstanceId = service_core::InstanceId(999);

// ---------- 助手 ----------

fn new_svc() -> (CppIndexService, Arc<TestMessaging>) {
    let (ctx, msg) = test_ctx(1);
    let mut svc = CppIndexService::new(ctx);
    svc.start().expect("start 应成功");
    (svc, msg)
}

fn drive(svc: &mut CppIndexService, env: Envelope) {
    block_on(svc.handle(env));
}

fn status(svc: &CppIndexService) -> IndexStatus {
    svc.state
        .read()
        .unwrap_or_else(|p| p.into_inner())
        .status
        .clone()
}

fn diagnostics(svc: &CppIndexService) -> Vec<crate::types::CppDiagnostic> {
    svc.state
        .read()
        .unwrap_or_else(|p| p.into_inner())
        .diagnostics
        .values()
        .flatten()
        .cloned()
        .collect()
}

/// 注入 ask → 回执（调用方断言 Ok/Err）。
fn inject(
    svc: &mut CppIndexService,
    msg: &TestMessaging,
    roots: Vec<PathBuf>,
    ws: Option<PathBuf>,
    corr: Corr,
) -> OpResult {
    drive(
        svc,
        ask(
            TARGET,
            CALLER,
            KIND_CPP_SET_ROOTS,
            Payload::new(SetRootsReq {
                roots,
                workspace_dir: ws,
            }),
            corr,
        ),
    );
    let env = msg.reply_of(KIND_CPP_OP_REPLY, corr);
    env.downcast::<OpResult>().expect("回执载荷类型").clone()
}

/// 搜索 ask → 回执（断言 query 回显 — design D7）。
///
/// **回执是异步的**（读线程按 pending id 配对, 不在 handle 内）——
/// 轮询等待后取件。
fn search(svc: &mut CppIndexService, msg: &TestMessaging, query: &str, corr: Corr) -> SearchHits {
    drive(
        svc,
        ask(
            TARGET,
            CALLER,
            KIND_CPP_SEARCH,
            Payload::new(SearchReq {
                query: query.to_string(),
            }),
            corr,
        ),
    );
    assert!(
        wait_until(
            || {
                msg.sent()
                    .iter()
                    .any(|e| e.kind == KIND_CPP_SEARCH_REPLY && e.corr == Some(corr))
            },
            Duration::from_secs(5)
        ),
        "搜索回执须在 5s 内到达 (corr={corr:?})"
    );
    let env = msg.reply_of(KIND_CPP_SEARCH_REPLY, corr);
    let hits = env.downcast::<SearchHits>().expect("回执载荷类型").clone();
    assert_eq!(hits.query, query, "回执回显 query (design D7)");
    hits
}

/// 配置 ask → 回执。
fn configure(
    svc: &mut CppIndexService,
    msg: &TestMessaging,
    ws: &Path,
    dir: &Path,
    corr: Corr,
) -> OpResult {
    drive(
        svc,
        ask(
            TARGET,
            CALLER,
            KIND_CPP_SET_CLANGD_PATH,
            Payload::new(SetClangdPathReq {
                workspace_dir: ws.to_path_buf(),
                clangd_dir: dir.to_path_buf(),
            }),
            corr,
        ),
    );
    let env = msg.reply_of(KIND_CPP_OP_REPLY, corr);
    env.downcast::<OpResult>().expect("回执载荷类型").clone()
}

/// 轮询等待分析终点（Idle/Failed）。
fn wait_settled(svc: &CppIndexService) -> IndexStatus {
    let deadline = Instant::now() + Duration::from_secs(10);
    loop {
        let st = status(svc);
        match st.phase {
            IndexPhase::Idle | IndexPhase::Failed => return st,
            IndexPhase::Empty => panic!("等待中出现 Empty (未注入?): {st:?}"),
            IndexPhase::InProgress => {
                if Instant::now() >= deadline {
                    panic!("等待落定超时: {st:?}");
                }
                std::thread::sleep(Duration::from_millis(2));
            }
        }
    }
}

/// 轮询直到条件成立（宽界）。
fn wait_until(mut cond: impl FnMut() -> bool, timeout: Duration) -> bool {
    let deadline = Instant::now() + timeout;
    while !cond() {
        if Instant::now() >= deadline {
            return false;
        }
        std::thread::sleep(Duration::from_millis(2));
    }
    true
}

/// 写 fixture 目录（pid 隔离）。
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

/// 临时 workspace（配置文件落点）。
fn temp_ws(tag: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("cpp-ws-{tag}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).expect("mkdir ws");
    dir
}

fn cleanup(dir: &Path) {
    let _ = std::fs::remove_dir_all(dir);
}

/// 快照推送筛选。
fn pushes(msg: &TestMessaging) -> Vec<Envelope> {
    msg.sent()
        .into_iter()
        .filter(|e| e.kind == KIND_CPP_INDEX_CHANGED)
        .collect()
}

// ---------- task 3.2: 注入 → 搜索 → 快照 → 清空 ----------

/// 端到端主链（2.2 spawn/握手/pending/EOF 前半 + 2.3 字段完备 +
/// 3.2 全链）：配置桩 → 注入 → Idle → 搜索（回显 + 字段）→ 诊断累积
/// → 空注入清空。
#[cfg(unix)]
#[test]
fn set_roots_acks_searches_and_clears_via_bus() {
    let (mut svc, msg) = new_svc();
    let ws = temp_ws("main");
    let stub = write_stub_clangd(&std::env::temp_dir().join(format!(
        "cpp-stub-main-{}",
        std::process::id()
    )));
    let fx = write_fixture(
        "main",
        &[("src/a.cpp", "int a;\n"), ("src/b.h", "#pragma once\n")],
    );

    // 配置桩目录（服务写配置 → 后续解析走 Configured）。
    assert_eq!(
        configure(&mut svc, &msg, &ws, &stub, Corr(1)),
        Ok(()),
        "合法目录受理"
    );
    assert_eq!(
        status(&svc).configured_dir,
        Some(stub.clone()),
        "配置即刻进状态 (面板预填源)"
    );

    // 注入 → 受理回执 + 握手落 Idle。
    assert_eq!(
        inject(&mut svc, &msg, vec![fx.clone()], Some(ws.clone()), Corr(2)),
        Ok(())
    );
    let st = wait_settled(&svc);
    assert_eq!(st.phase, IndexPhase::Idle, "{st:?}");
    assert_eq!(st.roots, vec![fx.clone()], "状态记录注入 roots");
    assert_eq!(
        st.clangd_source,
        ClangdSource::Configured,
        "配置目录命中 (spec: Configured directory wins)"
    );
    assert_eq!(st.file_count, 2, "握手后清点源文件 (a.cpp + b.h)");
    assert!(st.elapsed_ms.is_some(), "Idle 含耗时");

    // 搜索: 回显 + 字段完备 (spec: name, kind, file, line, column)。
    let hits = search(&mut svc, &msg, "stub", Corr(3)).hits;
    assert_eq!(hits.len(), 1, "桩固定一命中: {hits:?}");
    let h = &hits[0];
    assert_eq!(h.name, "stub_connect");
    assert_eq!(h.kind, crate::types::SymbolKind::Function, "kind 12 → fn");
    assert!(
        h.file.starts_with(&fx),
        "uri 解码回注入 root 下: {:?}",
        h.file
    );
    assert_eq!((h.line, h.col), (5, 10), "LSP 0-based → 1-based");

    // 诊断累积 (publishDiagnostics → 快照): 字段完备。
    assert!(
        wait_until(|| !diagnostics(&svc).is_empty(), Duration::from_secs(3)),
        "诊断到达: {:?}",
        status(&svc)
    );
    let d = &diagnostics(&svc)[0];
    assert!(d.file.starts_with(&fx), "诊断 uri 解码: {:?}", d.file);
    assert_eq!((d.line, d.col), (1, 1), "1-based");
    assert_eq!(d.severity, DiagnosticSeverity::Error, "severity 1 → Error");
    assert_eq!(d.message, "stub diagnostic");

    // 空注入 = 清空一切 (spec: Empty injection clears everything)。
    assert_eq!(
        inject(&mut svc, &msg, vec![], Some(ws.clone()), Corr(4)),
        Ok(())
    );
    let st = status(&svc);
    assert_eq!(st.phase, IndexPhase::Empty, "空注入即刻 Empty");
    assert!(st.roots.is_empty());
    assert!(search(&mut svc, &msg, "stub", Corr(5)).hits.is_empty());
    assert!(diagnostics(&svc).is_empty(), "清空后诊断为空");

    cleanup(&fx);
    cleanup(&ws);
    cleanup(&stub);
}

#[test]
fn search_without_workspace_is_empty() {
    let (mut svc, msg) = new_svc();
    let hits = search(&mut svc, &msg, "anything", Corr(1));
    assert!(hits.hits.is_empty(), "无 workspace → 空列表");
}

// ---------- task 2.2: EOF → Failed + pending 配对 ----------

/// 进程退出（桩查询含 `die` 即自杀）→ 读线程 EOF → Failed 落状态,
/// 在途搜索回空表（pending 配对不悬挂）。
#[cfg(unix)]
#[test]
fn process_exit_fails_and_drains_pending() {
    let (mut svc, msg) = new_svc();
    let ws = temp_ws("eof");
    let stub = write_stub_clangd(&std::env::temp_dir().join(format!(
        "cpp-stub-eof-{}",
        std::process::id()
    )));
    let fx = write_fixture("eof", &[("x.cpp", "int x;\n")]);
    assert_eq!(configure(&mut svc, &msg, &ws, &stub, Corr(1)), Ok(()));
    assert_eq!(
        inject(&mut svc, &msg, vec![fx.clone()], Some(ws.clone()), Corr(2)),
        Ok(())
    );
    let st = wait_settled(&svc);
    assert_eq!(st.phase, IndexPhase::Idle, "{st:?}");

    // 查询触发自杀 → 在途回执为空表 (不悬挂) + 状态 Failed。
    let hits = search(&mut svc, &msg, "die", Corr(3));
    assert!(
        hits.hits.is_empty(),
        "进程死后的在途查询回空表: {hits:?}"
    );
    assert!(
        wait_until(
            || status(&svc).phase == IndexPhase::Failed,
            Duration::from_secs(5)
        ),
        "EOF → Failed: {:?}",
        status(&svc)
    );
    let st = status(&svc);
    let err = st.error.expect("Failed 带原因");
    assert!(err.contains("clangd exited"), "EOF 原因: {err}");

    // Failed 后查询仍答空表 (不悬挂不 panic)。
    let hits = search(&mut svc, &msg, "anything", Corr(4));
    assert!(hits.hits.is_empty());

    cleanup(&fx);
    cleanup(&ws);
    cleanup(&stub);
}

// ---------- task 2.2: 代际丢弃陈旧应答 ----------

/// 新注入接管后, 旧读线程的推送/回执永不落地 (spec: A new injection
/// SHALL discard results from any in-flight previous injection)。
#[cfg(unix)]
#[test]
fn stale_generation_never_lands() {
    let (mut svc, msg) = new_svc();
    let ws = temp_ws("stale");
    let stub = write_stub_clangd(&std::env::temp_dir().join(format!(
        "cpp-stub-stale-{}",
        std::process::id()
    )));
    let a = write_fixture("stale-a", &[("a.cpp", "int a;\n")]);
    let b = write_fixture("stale-b", &[("b.cpp", "int b;\n")]);
    assert_eq!(configure(&mut svc, &msg, &ws, &stub, Corr(1)), Ok(()));

    assert_eq!(
        inject(&mut svc, &msg, vec![a.clone()], Some(ws.clone()), Corr(2)),
        Ok(())
    );
    let st = wait_settled(&svc);
    assert_eq!(st.phase, IndexPhase::Idle, "{st:?}");
    assert!(
        wait_until(|| !diagnostics(&svc).is_empty(), Duration::from_secs(3)),
        "A 诊断到达"
    );

    // 接管: begin 清诊断 + 代际递增 → 旧线程任何后续写点被丢。
    assert_eq!(
        inject(&mut svc, &msg, vec![b.clone()], Some(ws.clone()), Corr(3)),
        Ok(())
    );
    let deadline = Instant::now() + Duration::from_secs(10);
    loop {
        for d in diagnostics(&svc) {
            assert!(
                d.file.starts_with(&b),
                "陈旧诊断落地 (代际守卫失效): {d:?}"
            );
        }
        let st = status(&svc);
        if matches!(st.phase, IndexPhase::Idle | IndexPhase::Failed) {
            break;
        }
        assert!(Instant::now() < deadline, "等 B 落定超时: {st:?}");
        std::thread::sleep(Duration::from_millis(2));
    }
    // B 自身诊断落定且只属 B。
    assert!(
        wait_until(|| !diagnostics(&svc).is_empty(), Duration::from_secs(3)),
        "B 诊断到达"
    );
    for d in diagnostics(&svc) {
        assert!(d.file.starts_with(&b), "诊断只属 B: {d:?}");
    }
    // 搜索回执同样不越代际: 命中 uri属 B。
    let hits = search(&mut svc, &msg, "stub", Corr(4)).hits;
    assert!(hits.iter().all(|h| h.file.starts_with(&b)), "{hits:?}");

    cleanup(&a);
    cleanup(&b);
    cleanup(&ws);
    cleanup(&stub);
}

// ---------- task 3.2: watch / 推送纪律 ----------

#[test]
fn watch_records_subscriber_and_pushes_current_state() {
    let (mut svc, msg) = new_svc();

    // watch tell → 记 watcher + **即推当前快照**（订阅 = 现状 + 更新）。
    let watcher = service_core::InstanceId(55);
    drive(
        &mut svc,
        tell(TARGET, watcher, KIND_CPP_WATCH, Payload::new(WatchReq {
            workspace_dir: None,
        })),
    );
    let p = pushes(&msg);
    assert_eq!(p.len(), 1, "握手即推现状");
    let snap = p[0].downcast::<IndexSnapshot>().expect("快照载荷");
    assert_eq!(snap.status.phase, IndexPhase::Empty, "现状 = 空态");
    assert!(
        svc.state
            .read()
            .unwrap_or_else(|e| e.into_inner())
            .watcher
            == Some(watcher),
        "watch 握手记订阅者"
    );

    // 未知 kind → reject 落死信（原信封入账），不回执不 panic。
    drive(
        &mut svc,
        crate::testkit::ask(TARGET, CALLER, "cpp.bogus", Payload::new(1u8), Corr(9)),
    );
    let sent = msg.sent();
    let rejects: Vec<_> = sent
        .iter()
        .filter(|e| e.kind == "cpp.bogus")
        .collect();
    assert_eq!(rejects.len(), 1, "reject 入账");
    assert_eq!(rejects[0].corr, Some(Corr(9)), "reject 原样退回");

    // 载荷类型不符 → 同样 reject (spec: TypeMismatch 落死信)。
    drive(
        &mut svc,
        crate::testkit::ask(
            TARGET,
            CALLER,
            KIND_CPP_SET_ROOTS,
            Payload::new(1u8),
            Corr(10),
        ),
    );
    let sent = msg.sent();
    assert_eq!(
        sent.iter().filter(|e| e.kind == KIND_CPP_SET_ROOTS).count(),
        1,
        "类型不符 → 第二封 reject"
    );
}

#[test]
fn push_due_respects_interval_and_force() {
    let t0 = Instant::now();
    assert!(push_due(None, false, t0), "无上次记录 → 首推即达");
    assert!(
        !push_due(Some(t0), false, t0 + Duration::from_millis(999)),
        "未过期进度不推"
    );
    assert!(
        push_due(Some(t0), false, t0 + Duration::from_secs(1)),
        "过期必推"
    );
    assert!(
        push_due(Some(t0), true, t0 + Duration::from_millis(1)),
        "翻转必推"
    );
}

/// 推送纪律端到端: 翻转必推 + 进度 ≥1s 节流 + **节流跳过的诊断必达**
/// （尾推, design D12 — 桩恰在 Idle 后推一条诊断, 正中节流窗口）。
#[cfg(unix)]
#[test]
fn pushes_transitions_throttles_and_flushes_trailing() {
    let (mut svc, msg) = new_svc();
    let watcher = service_core::InstanceId(42);
    drive(
        &mut svc,
        tell(
            TARGET,
            watcher,
            KIND_CPP_WATCH,
            Payload::new(WatchReq {
                workspace_dir: None,
            }),
        ),
    );
    let ws = temp_ws("push");
    let stub = write_stub_clangd(&std::env::temp_dir().join(format!(
        "cpp-stub-push-{}",
        std::process::id()
    )));
    let fx = write_fixture("push", &[("x.cpp", "int x;\n")]);
    assert_eq!(configure(&mut svc, &msg, &ws, &stub, Corr(1)), Ok(()));

    let base = pushes(&msg).len(); // 握手现状 1 封
    assert_eq!(
        inject(&mut svc, &msg, vec![fx.clone()], Some(ws.clone()), Corr(2)),
        Ok(())
    );
    // 注入即推 (InProgress 快照带内 — spec: promptly)。
    let p = pushes(&msg);
    assert_eq!(p.len(), base + 1, "注入后恰好一推");
    let snap = p.last().unwrap().downcast::<IndexSnapshot>().expect("载荷");
    assert_eq!(snap.status.phase, IndexPhase::InProgress);
    assert!(snap.diagnostics.is_empty(), "InProgress 封无诊断");

    let st = wait_settled(&svc);
    assert_eq!(st.phase, IndexPhase::Idle, "{st:?}");
    // Idle 翻转推 + 尾推带诊断 (诊断到达晚于 Idle 推, 节流跳过 → 1s 尾推)。
    assert!(
        wait_until(
            || {
                pushes(&msg).iter().any(|e| {
                    e.downcast::<IndexSnapshot>()
                        .ok()
                        .is_some_and(|s| {
                            s.status.phase == IndexPhase::Idle && !s.diagnostics.is_empty()
                        })
                })
            },
            Duration::from_secs(5)
        ),
        "Idle 封最终携带诊断 (尾推必达): {} 封",
        pushes(&msg).len()
    );

    cleanup(&fx);
    cleanup(&ws);
    cleanup(&stub);
}

#[cfg(unix)]
#[test]
fn no_watcher_means_zero_pushes() {
    let (mut svc, msg) = new_svc(); // 不握手
    let ws = temp_ws("nopush");
    let stub = write_stub_clangd(&std::env::temp_dir().join(format!(
        "cpp-stub-nopush-{}",
        std::process::id()
    )));
    let fx = write_fixture("nopush", &[("x.cpp", "int x;\n")]);
    assert_eq!(configure(&mut svc, &msg, &ws, &stub, Corr(1)), Ok(()));
    assert_eq!(
        inject(&mut svc, &msg, vec![fx.clone()], Some(ws.clone()), Corr(2)),
        Ok(())
    );
    let st = wait_settled(&svc);
    assert_eq!(st.phase, IndexPhase::Idle, "{st:?}");
    assert!(
        pushes(&msg).is_empty(),
        "无 watcher 零推送: {} 封",
        pushes(&msg).len()
    );

    cleanup(&fx);
    cleanup(&ws);
    cleanup(&stub);
}

// ---------- task 3.3: 配置 ask ----------

#[test]
fn set_clangd_path_rejects_without_writing() {
    let (mut svc, msg) = new_svc();
    let ws = temp_ws("reject");
    // 空 workspace → 拒绝。
    let res = configure(&mut svc, &msg, Path::new(""), Path::new("/nowhere"), Corr(1));
    let err = res.expect_err("无 workspace 应拒绝");
    assert!(err.contains("no workspace"), "{err}");

    // 目录无 clangd → 拒绝 + **零写入** (spec: no file SHALL be written)。
    let empty_dir = temp_ws("reject-dir");
    let res = configure(&mut svc, &msg, &ws, &empty_dir, Corr(2));
    let err = res.expect_err("无产物应拒绝");
    assert!(err.contains("does not contain a clangd executable"), "{err}");
    assert!(
        !service_config::path(&ws, "clangd").exists(),
        "拒绝零写入"
    );
    assert_eq!(status(&svc).configured_dir, None, "拒绝不改状态");

    cleanup(&ws);
    cleanup(&empty_dir);
}

#[test]
fn set_clangd_path_accepts_and_persists_once() {
    let (mut svc, msg) = new_svc();
    let ws = temp_ws("accept");
    let stub = write_stub_clangd(&std::env::temp_dir().join(format!(
        "cpp-stub-accept-{}",
        std::process::id()
    )));

    assert_eq!(
        configure(&mut svc, &msg, &ws, &stub, Corr(1)),
        Ok(()),
        "合法目录受理"
    );
    // 服务侧唯一写点落盘 (spec: written by the service itself)。
    let file = service_config::path(&ws, "clangd");
    assert!(file.exists(), "配置文件由服务写出");
    assert_eq!(
        service_config::load::<String>(&file).as_deref(),
        Some(stub.to_str().unwrap()),
        "内容 = 提交目录"
    );
    // 状态即刻可见 (面板预填源) + 快照携带。
    assert_eq!(status(&svc).configured_dir, Some(stub.clone()));
    assert_eq!(
        svc.state
            .read()
            .unwrap_or_else(|e| e.into_inner())
            .ws_dir,
        Some(ws.clone()),
        "workspace 已绑定"
    );

    // 重复提交 = 覆盖同文件 (单文件单写者, 不产生第二文件)。
    assert_eq!(configure(&mut svc, &msg, &ws, &stub, Corr(2)), Ok(()));
    let files: Vec<_> = std::fs::read_dir(&ws)
        .unwrap()
        .flatten()
        .map(|e| e.file_name())
        .collect();
    assert_eq!(files.len(), 1, "只有一份配置文件: {files:?}");

    cleanup(&ws);
    cleanup(&stub);
}

#[test]
fn corrupt_config_resolves_to_defaults() {
    let (mut svc, msg) = new_svc();
    let ws = temp_ws("corrupt");
    // 坏 JSON (spec: invalid JSON → defaults)。
    std::fs::write(service_config::path(&ws, "clangd"), "{oops").expect("写坏配置");
    // PATH 测试缝 = 空 → 解析必失败 (证明配置确实没被采用)。
    svc.state.write().unwrap().path_override = Some(String::new());

    let fx = write_fixture("corrupt", &[("x.cpp", "int x;\n")]);
    let res = inject(&mut svc, &msg, vec![fx.clone()], Some(ws.clone()), Corr(1));
    let err = res.expect_err("无 clangd 应失败");
    assert!(err.contains("clangd not found"), "{err}");
    let st = status(&svc);
    assert_eq!(
        st.configured_dir,
        None,
        "坏配置回落默认 (无配置目录)"
    );
    assert_eq!(st.phase, IndexPhase::Failed, "失败可见: {st:?}");
    assert!(
        st.error.as_deref().is_some_and(|e| e.contains("clangd not found")),
        "Failed 带 not found 行文"
    );
    // start 不读配置 — 服务启动不受阻 (spec: without blocking ...)。
    assert_eq!(svc.start(), Ok(()), "startup 不被坏配置阻断");

    cleanup(&fx);
    cleanup(&ws);
}

#[test]
fn missing_config_starts_clean() {
    let (mut svc, msg) = new_svc();
    let ws = temp_ws("missing");
    svc.state.write().unwrap().path_override = Some(String::new());
    let fx = write_fixture("missing", &[("x.cpp", "int x;\n")]);

    let res = inject(&mut svc, &msg, vec![fx.clone()], Some(ws.clone()), Corr(1));
    assert!(res.is_err(), "无配置 + 无 PATH → 失败可见");
    assert_eq!(status(&svc).configured_dir, None, "缺失配置 = 默认");
    assert!(
        !service_config::path(&ws, "clangd").exists(),
        "注入不写配置文件 (只读)"
    );

    cleanup(&fx);
    cleanup(&ws);
}

/// 回落提示可见 (spec: Resolution outcome is visible in published
/// status — 回落不静默): 配置目录未命中 + PATH 测试缝命中桩。
#[cfg(unix)]
#[test]
fn fallback_hint_visible_in_status() {
    let (mut svc, msg) = new_svc();
    let ws = temp_ws("hint");
    let stub = write_stub_clangd(&std::env::temp_dir().join(format!(
        "cpp-stub-hint-{}",
        std::process::id()
    )));
    // 白盒写入"陈旧配置" (合法写路径只收合法目录, 磁盘上的旧值场景)。
    service_config::save(
        &service_config::path(&ws, "clangd"),
        &"/nonexistent/clangd-dir".to_string(),
    )
    .expect("写陈旧配置");
    // PATH 测试缝指向桩目录 (不碰进程环境)。
    svc.state.write().unwrap().path_override = Some(stub.to_string_lossy().into_owned());

    let fx = write_fixture("hint", &[("x.cpp", "int x;\n")]);
    assert_eq!(
        inject(&mut svc, &msg, vec![fx.clone()], Some(ws.clone()), Corr(1)),
        Ok(()),
        "回落 PATH 成功"
    );
    let st = wait_settled(&svc);
    assert_eq!(st.phase, IndexPhase::Idle, "{st:?}");
    assert_eq!(st.clangd_source, ClangdSource::Path, "回落来源");
    let hint = st
        .resolution_hint
        .expect("回落必带提示 (spec: NOT be silent)");
    assert!(
        hint.contains("missed") && hint.contains("PATH"),
        "提示点名配置被跳过: {hint}"
    );
    // 配置目录原样可见 (面板显示两者)。
    assert_eq!(
        st.configured_dir,
        Some(PathBuf::from("/nonexistent/clangd-dir"))
    );

    cleanup(&fx);
    cleanup(&ws);
    cleanup(&stub);
}

/// 接受的配置立即生效 (design D10): roots 活跃时重启进程用新配置。
#[cfg(unix)]
#[test]
fn accepted_path_respawns_active_process() {
    let (mut svc, msg) = new_svc();
    // 先握手 — 推送需要 watcher (无 watcher 零推送)。
    drive(
        &mut svc,
        tell(
            TARGET,
            service_core::InstanceId(42),
            KIND_CPP_WATCH,
            Payload::new(WatchReq {
                workspace_dir: None,
            }),
        ),
    );
    let ws = temp_ws("respawn");
    let stub_a = write_stub_clangd(&std::env::temp_dir().join(format!(
        "cpp-stub-respawn-a-{}",
        std::process::id()
    )));
    let stub_b_dir = std::env::temp_dir().join(format!("cpp-stub-respawn-b-{}", std::process::id()));
    let stub_b = write_stub_clangd(&stub_b_dir);
    let fx = write_fixture("respawn", &[("x.cpp", "int x;\n")]);

    assert_eq!(configure(&mut svc, &msg, &ws, &stub_a, Corr(1)), Ok(()));
    assert_eq!(
        inject(&mut svc, &msg, vec![fx.clone()], Some(ws.clone()), Corr(2)),
        Ok(())
    );
    let st = wait_settled(&svc);
    assert_eq!(st.phase, IndexPhase::Idle, "{st:?}");
    assert_eq!(st.clangd_source, ClangdSource::Configured);

    // roots 活跃下改配置 → 立即重启: InProgress 快照再现 (新代际)。
    let before = pushes(&msg).len();
    assert_eq!(
        configure(&mut svc, &msg, &ws, &stub_b, Corr(3)),
        Ok(()),
        "新配置受理"
    );
    assert!(
        wait_until(
            || {
                pushes(&msg)[before..].iter().any(|e| {
                    e.downcast::<IndexSnapshot>().ok().is_some_and(|s| {
                        s.status.phase == IndexPhase::InProgress
                            && s.status.configured_dir == Some(stub_b.clone())
                    })
                })
            },
            Duration::from_secs(5)
        ),
        "重启推 InProgress + 新配置: {} 封",
        pushes(&msg).len()
    );
    let st = wait_settled(&svc);
    assert_eq!(st.phase, IndexPhase::Idle, "重启后回落 Idle: {st:?}");
    assert_eq!(st.configured_dir, Some(stub_b.clone()));
    // 进程仍可服务 (重启未楔死)。
    assert!(!search(&mut svc, &msg, "stub", Corr(4)).hits.is_empty());

    cleanup(&fx);
    cleanup(&ws);
    cleanup(&stub_a);
    cleanup(&stub_b_dir);
}

// ---------- task 6.2: 真机冒烟 (手动, 默认 ignored) ----------

/// 真机冒烟 (task 6.2): **真 clangd + 真 C++ fixture** — 注入 → PATH
/// 解析 → 符号命中 → 诊断出现 → 配置目录改路径生效 → 回落提示可见 →
/// 无 clangd 失败路径。机器须有 PATH clangd (冒烟前提); 无 clangd 机器的
/// 失败路径由便携测试覆盖 (`resolve_total_miss_errors` /
/// `corrupt_config_resolves_to_defaults`)。
///
/// 跑法: `cargo test -p cpp-language-service real_clangd_smoke -- --ignored`
/// (PATH 解析为 git.exe 前例的等价实证 — spec: prefers configuration
/// then PATH, and resolution uses the process environment)。
#[cfg(unix)]
#[test]
#[ignore = "真机冒烟: 需要 PATH 上有真 clangd (task 6.2)"]
fn real_clangd_smoke() {
    use crate::backend::resolve_clangd;

    // 0. 真 clangd 在 PATH (git.exe PATH 前例: 用进程环境真值, 不走测试缝)。
    let path_var = std::env::var("PATH").expect("PATH");
    let res = resolve_clangd(None, &path_var).expect("冒烟机前提: PATH 上有 clangd");
    println!("[smoke] clangd bin = {}", res.bin.display());
    let out = std::process::Command::new(&res.bin)
        .arg("--version")
        .output()
        .expect("clangd --version");
    println!(
        "[smoke] version = {}",
        String::from_utf8_lossy(&out.stdout).lines().next().unwrap_or("?")
    );

    // 1. 真 C++ fixture: 可搜符号 + 必然诊断 (undeclared identifier)。
    let fx = write_fixture(
        "real-smoke",
        &[(
            "smoke.cpp",
            "int smoke_add(int a, int b) { return a + b; }\nvoid smoke_broken() { undefined_identifier_xyz(); }\n",
        )],
    );
    let (mut svc, msg) = new_svc();
    let ws = temp_ws("real-smoke");

    // 2. 注入 (无配置 → 进程环境 PATH 解析) → 握手落 Idle。
    assert_eq!(
        inject(&mut svc, &msg, vec![fx.clone()], Some(ws.clone()), Corr(1)),
        Ok(())
    );
    let st = wait_settled(&svc);
    assert_eq!(st.phase, IndexPhase::Idle, "真 clangd 握手落 Idle: {st:?}");
    assert_eq!(
        st.clangd_source,
        ClangdSource::Path,
        "无配置 → PATH 解析 (spec scenario: falls back to PATH)"
    );
    assert!(st.file_count >= 1, "源文件清点: {st:?}");
    println!(
        "[smoke] idle: file_count={} elapsed={:?}",
        st.file_count, st.elapsed_ms
    );

    // 3. 符号搜索命中 (真 workspace/symbol — 背景索引就绪需时间, 轮询
    // 至命中; Idle 只代表握手完成, 不代表索引完成)。
    let mut corr = 10u64;
    let deadline = Instant::now() + Duration::from_secs(30);
    let h = loop {
        let hits = search(&mut svc, &msg, "smoke_add", Corr(corr)).hits;
        corr += 1;
        if let Some(h) = hits.into_iter().find(|x| x.name == "smoke_add") {
            break h;
        }
        assert!(
            Instant::now() < deadline,
            "真符号须在 30s 内命中 (最后一批 hits 见上轮)"
        );
        std::thread::sleep(Duration::from_millis(200));
    };
    assert!(h.file.ends_with("smoke.cpp"), "{h:?}");
    assert_eq!(h.kind, crate::types::SymbolKind::Function, "{h:?}");
    println!(
        "[smoke] hit: {} @ {}:{}:{}",
        h.name,
        h.file.display(),
        h.line,
        h.col
    );

    // 4. 诊断出现 (真 publishDiagnostics — design D2 "background index
    // 仍会推诊断" 假设的实证)。
    assert!(
        wait_until(
            || diagnostics(&svc).iter().any(|d| d.message.contains("undefined_identifier_xyz")),
            Duration::from_secs(60)
        ),
        "真诊断须到达: {:?}",
        diagnostics(&svc)
    );
    let d = diagnostics(&svc)
        .into_iter()
        .find(|d| d.message.contains("undefined_identifier_xyz"))
        .expect("诊断在场");
    assert_eq!(d.severity, DiagnosticSeverity::Error, "{d:?}");
    println!(
        "[smoke] diag: {} {}:{} {}",
        d.severity.label(),
        d.file.display(),
        d.line,
        d.message
    );

    // 5. 配置目录改路径生效 (spec: Valid directory is persisted and
    // applied — roots 活跃 → 立即重启用配置 clangd)。
    let bin_dir = res.bin.parent().expect("bin 父目录").to_path_buf();
    assert_eq!(configure(&mut svc, &msg, &ws, &bin_dir, Corr(3)), Ok(()));
    let st = wait_settled(&svc);
    assert_eq!(st.phase, IndexPhase::Idle, "重启后回落 Idle: {st:?}");
    assert_eq!(
        st.clangd_source,
        ClangdSource::Configured,
        "配置目录生效 (spec scenario: Configured directory wins)"
    );
    assert_eq!(st.configured_dir, Some(bin_dir.clone()));
    println!("[smoke] respawn via configured {}", bin_dir.display());

    // 6. 回落提示可见 (spec: Fallback to PATH SHALL NOT be silent):
    // 手写陈旧配置 (磁盘旧值场景) → 注入 → PATH 回落 + hint。
    service_config::save(
        &service_config::path(&ws, "clangd"),
        &"/nonexistent/llvm-dir".to_string(),
    )
    .expect("写陈旧配置");
    assert_eq!(
        inject(&mut svc, &msg, vec![fx.clone()], Some(ws.clone()), Corr(4)),
        Ok(())
    );
    let st = wait_settled(&svc);
    assert_eq!(st.clangd_source, ClangdSource::Path, "配置未命中回落 PATH");
    let hint = st
        .resolution_hint
        .expect("回落必带提示 (spec: NOT be silent)");
    assert!(hint.contains("missed") && hint.contains("PATH"), "{hint}");
    println!("[smoke] fallback hint: {hint}");

    // 7. 无 clangd 失败路径 (path_override 空 = 等价无 clangd 机器的
    // 空 PATH; 便携测试同缝): 两处全落空 → 注入失败点名 + Failed 落状态。
    std::fs::remove_file(service_config::path(&ws, "clangd")).ok();
    svc.state.write().unwrap().path_override = Some(String::new());
    let failed = inject(&mut svc, &msg, vec![fx.clone()], Some(ws.clone()), Corr(5));
    let err = failed.expect_err("无 clangd 须失败");
    assert!(err.contains("clangd not found"), "{err}");
    let st = status(&svc);
    assert_eq!(st.phase, IndexPhase::Failed, "{st:?}");
    assert_eq!(st.clangd_source, ClangdSource::NotFound);
    println!("[smoke] failure path: {err}");

    cleanup(&fx);
    cleanup(&ws);
    println!("[smoke] ALL PASS");
}

/// design D2 option B: didClose 生命周期 — 首推门达成后 opener 关闭
/// 文件（桩按真 clangd 语义推空清显），壳侧**忽略空推送**：诊断保留、
/// 符号搜索不受关闭影响（动态索引无移除 API）。
#[cfg(unix)]
#[test]
fn diagnostics_persist_after_didclose_and_search_still_works() {
    let (mut svc, msg) = new_svc();
    let ws = temp_ws("didclose");
    let stub = write_stub_clangd(
        &std::env::temp_dir().join(format!("cpp-stub-didclose-{}", std::process::id())),
    );
    let fx = write_fixture("didclose", &[("x.cpp", "int x;\n")]);
    assert_eq!(configure(&mut svc, &msg, &ws, &stub, Corr(1)), Ok(()));
    assert_eq!(
        inject(&mut svc, &msg, vec![fx.clone()], Some(ws.clone()), Corr(2)),
        Ok(())
    );
    let st = wait_settled(&svc);
    assert_eq!(st.phase, IndexPhase::Idle, "{st:?}");

    // 首推（带内容）到达 → 单文件 fixture 的门即达成 → opener 关闭 →
    // 桩推空清显。留足时间让"关闭 + 空推送"发生。
    assert!(
        wait_until(|| !diagnostics(&svc).is_empty(), Duration::from_secs(5)),
        "首推到达: {:?}",
        diagnostics(&svc)
    );
    std::thread::sleep(Duration::from_millis(1500)); // 门轮询 50ms 粒度 + 关闭/空推往返
    assert!(
        !diagnostics(&svc).is_empty(),
        "didClose 的空推送不得抹掉已累积诊断 (design D2 option B): {:?}",
        diagnostics(&svc)
    );

    // 关闭后搜索仍命中（符号不随关闭消失）。
    let hits = search(&mut svc, &msg, "stub", Corr(3));
    assert!(
        !hits.hits.is_empty(),
        "关闭后符号仍在索引: {hits:?}"
    );

    cleanup(&fx);
    cleanup(&ws);
    cleanup(&stub);
}
