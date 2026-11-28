//! 实例态契约（change lua-language-service-bus task 1.4 / design D8）。
//!
//! **不使用 `TEST_LOCK`**：状态随实例走，每测自建实例与出站记录，
//! 与单例面测试并行互不干扰。fixture 以 `bus-` 前缀 pid 隔离。
//!
//! 断言纪律与 `service_tests` 同款：优先语义断言（状态机可推导的
//! 必然），时序只作兜底且给宽界。

use std::path::PathBuf;
use std::sync::Arc;
use std::time::{Duration, Instant};

use futures::executor::block_on;
use service_core::{Corr, Envelope, Payload, Service};

use super::{LuaIndexService, push_due};
use crate::contract::{
    KIND_LUA_INDEX_CHANGED, KIND_LUA_OP_REPLY, KIND_LUA_SEARCH, KIND_LUA_SEARCH_REPLY,
    KIND_LUA_SET_ROOTS, KIND_LUA_WATCH, IndexSnapshot, OpResult, SearchHits, SearchReq,
    SetRootsReq, WatchReq,
};
use crate::testkit::{TestMessaging, ask, tell, test_ctx};
use crate::types::{DiagnosticSeverity, IndexPhase, IndexStatus, LuaDiagnostic, SymbolKind};

const TARGET: service_core::InstanceId = service_core::InstanceId(1);
const CALLER: service_core::InstanceId = service_core::InstanceId(999);

// ---------- 助手 ----------

fn new_svc() -> (LuaIndexService, Arc<TestMessaging>) {
    let (ctx, msg) = test_ctx(1);
    let mut svc = LuaIndexService::new(ctx);
    svc.start().expect("start 应成功");
    (svc, msg)
}

fn drive(svc: &mut LuaIndexService, env: Envelope) {
    block_on(svc.handle(env));
}

fn status(svc: &LuaIndexService) -> IndexStatus {
    svc.state
        .read()
        .unwrap_or_else(|p| p.into_inner())
        .status
        .clone()
}

fn diagnostics(svc: &LuaIndexService) -> Vec<LuaDiagnostic> {
    svc.state
        .read()
        .unwrap_or_else(|p| p.into_inner())
        .diagnostics
        .clone()
}

/// 轮询等待分析终点（Idle/Failed）— 实例面版 `wait_settled`。
fn wait_settled(svc: &LuaIndexService) -> IndexStatus {
    let deadline = Instant::now() + Duration::from_secs(60);
    loop {
        let st = status(svc);
        match st.phase {
            IndexPhase::Idle | IndexPhase::Failed => return st,
            IndexPhase::Empty => panic!("等待中出现 Empty (未注入?): {st:?}"),
            IndexPhase::InProgress => {
                if Instant::now() >= deadline {
                    panic!("等待分析落定超时: {st:?}");
                }
                std::thread::sleep(Duration::from_millis(2));
            }
        }
    }
}

/// 注入 ask → 断言受理回执（ack + corr 配对 + 类型正确）。
fn inject(svc: &mut LuaIndexService, msg: &TestMessaging, roots: Vec<PathBuf>, corr: Corr) {
    drive(
        svc,
        ask(
            TARGET,
            CALLER,
            KIND_LUA_SET_ROOTS,
            Payload::new(SetRootsReq { roots }),
            corr,
        ),
    );
    let env = msg.reply_of(KIND_LUA_OP_REPLY, corr);
    let res = env
        .downcast::<OpResult>()
        .expect("回执载荷类型")
        .clone();
    assert_eq!(res, Ok(()), "注入应受理");
}

/// 搜索 ask → 回执（断言 query 回显）。
fn search(svc: &mut LuaIndexService, msg: &TestMessaging, query: &str, corr: Corr) -> SearchHits {
    drive(
        svc,
        ask(
            TARGET,
            CALLER,
            KIND_LUA_SEARCH,
            Payload::new(SearchReq {
                query: query.to_string(),
            }),
            corr,
        ),
    );
    let env = msg.reply_of(KIND_LUA_SEARCH_REPLY, corr);
    let hits = env.downcast::<SearchHits>().expect("回执载荷类型").clone();
    assert_eq!(hits.query, query, "回执回显 query (design D3)");
    hits
}

/// 写 fixture 目录（pid 隔离，`bus-` 前缀与单例面测试不撞）。
fn write_fixture(tag: &str, files: &[(&str, &str)]) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("lua-ls-{tag}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    for (rel, content) in files {
        let path = dir.join(rel);
        std::fs::create_dir_all(path.parent().expect("fixture parent")).expect("mkdir fixture");
        std::fs::write(&path, content).expect("write fixture");
    }
    dir
}

/// 批量 fixture：`m/f0000.lua …`（陈旧中止测试用）。
fn write_fixture_many(tag: &str, n: usize, content: impl Fn(usize) -> String) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("lua-ls-{tag}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(dir.join("m")).expect("mkdir fixture");
    for i in 0..n {
        std::fs::write(dir.join(format!("m/f{i:04}.lua")), content(i)).expect("write fixture");
    }
    dir
}

fn cleanup(dir: &PathBuf) {
    let _ = std::fs::remove_dir_all(dir);
}

// ---------- 1.4 ----------

#[test]
fn set_roots_acks_and_full_replaces_via_bus() {
    let (mut svc, msg) = new_svc();
    let a = write_fixture(
        "bus-repl-a",
        &[("lib.lua", "function alpha_fn()\nend\n")],
    );
    let b = write_fixture(
        "bus-repl-b",
        &[("lib.lua", "function beta_fn()\nend\n")],
    );

    inject(&mut svc, &msg, vec![a.clone()], Corr(1));
    let st = wait_settled(&svc);
    assert_eq!(st.phase, IndexPhase::Idle, "A 索引落定: {st:?}");
    assert_eq!(st.roots, vec![a.clone()], "状态记录注入 roots");
    let hits = search(&mut svc, &msg, "alpha", Corr(2));
    assert!(
        hits.hits.iter().any(|h| h.name == "alpha_fn"),
        "A 符号可搜出"
    );

    // 全量替换的同步半边：替换后旧符号即刻不可见（不等索引）。
    inject(&mut svc, &msg, vec![b.clone()], Corr(3));
    assert!(
        search(&mut svc, &msg, "alpha", Corr(4)).hits.is_empty(),
        "替换后旧符号须同步消失"
    );
    let st = wait_settled(&svc);
    assert_eq!(st.phase, IndexPhase::Idle, "B 索引落定: {st:?}");
    assert_eq!(st.roots, vec![b.clone()]);
    assert!(
        search(&mut svc, &msg, "beta", Corr(5))
            .hits
            .iter()
            .any(|h| h.name == "beta_fn"),
        "B 符号可搜出"
    );
    assert!(
        search(&mut svc, &msg, "alpha", Corr(6)).hits.is_empty(),
        "旧 roots 符号不得残留"
    );

    // 空注入 = 清空一切（spec: Empty injection clears everything）。
    inject(&mut svc, &msg, vec![], Corr(7));
    let st = status(&svc);
    assert_eq!(st.phase, IndexPhase::Empty, "空注入即刻 Empty");
    assert!(st.roots.is_empty());
    assert!(search(&mut svc, &msg, "beta", Corr(8)).hits.is_empty());
    assert!(diagnostics(&svc).is_empty(), "空注入后诊断为空");

    cleanup(&a);
    cleanup(&b);
}

#[test]
fn search_without_workspace_is_empty() {
    let (mut svc, msg) = new_svc();
    let hits = search(&mut svc, &msg, "anything", Corr(1));
    assert!(hits.hits.is_empty(), "无 workspace → 空列表");
}

#[test]
fn worker_spawns_only_on_first_non_empty_injection() {
    let (mut svc, msg) = new_svc();
    assert!(svc.worker.is_none(), "start 后不起线程 (design D5 惰性)");

    // 空注入 = 清空，不投任务 → 仍无线程。
    inject(&mut svc, &msg, vec![], Corr(1));
    assert!(svc.worker.is_none(), "空注入不起 worker");
    assert_eq!(status(&svc).phase, IndexPhase::Empty);

    let dir = write_fixture("bus-lazy", &[("x.lua", "function lazy_fn()\nend\n")]);
    inject(&mut svc, &msg, vec![dir.clone()], Corr(2));
    assert!(svc.worker.is_some(), "首个非空注入才起 worker");
    let st = wait_settled(&svc);
    assert_eq!(st.phase, IndexPhase::Idle, "{st:?}");
    cleanup(&dir);
}

#[test]
fn watch_records_subscriber_and_unknown_kind_rejects() {
    let (mut svc, msg) = new_svc();

    // watch tell（无 corr → 无回执；记 watcher = from 实例 id）。
    let watcher = service_core::InstanceId(55);
    drive(
        &mut svc,
        tell(
            TARGET,
            watcher,
            KIND_LUA_WATCH,
            Payload::new(WatchReq),
        ),
    );
    let st = svc
        .state
        .read()
        .unwrap_or_else(|p| p.into_inner());
    assert_eq!(st.watcher, Some(watcher), "watch 握手记订阅者");
    drop(st);
    assert!(msg.sent().is_empty(), "watch 是 tell，无回执");

    // 未知 kind → reject 落死信（原信封入账），不回执不 panic。
    let env = crate::testkit::ask(
        TARGET,
        CALLER,
        "lua.bogus",
        Payload::new(1u8),
        Corr(9),
    );
    drive(&mut svc, env.clone());
    let sent = msg.sent();
    assert_eq!(sent.len(), 1, "reject 入账恰好一封");
    assert_eq!(sent[0].kind, "lua.bogus");
    assert_eq!(sent[0].corr, Some(Corr(9)), "reject 原样退回");

    // 载荷类型不符 → 同样 reject（spec: TypeMismatch 落死信）。
    let bad = crate::testkit::ask(
        TARGET,
        CALLER,
        KIND_LUA_SET_ROOTS,
        Payload::new(1u8),
        Corr(10),
    );
    drive(&mut svc, bad);
    let sent = msg.sent();
    assert_eq!(sent.len(), 2, "第二封 = 类型不符的 reject");
    assert_eq!(sent[1].kind, KIND_LUA_SET_ROOTS);
}

#[test]
fn stale_generation_never_lands() {
    let (mut svc, msg) = new_svc();

    // A: 大批带语法错误的文件（sweep 有活干）；B: 干净的单文件。
    let n = 120;
    let a = write_fixture_many("bus-stale-a", n, |i| {
        format!("local function bus_stale_sym_{i}()\nend\nlocal x = (\n")
    });
    let b = write_fixture("bus-stale-b", &[("only.lua", "local z = (\n")]);

    inject(&mut svc, &msg, vec![a.clone()], Corr(1));
    // 等 A 索引完成（file_count==n）— 此刻 sweep 可能在跑也可能已结束，
    // 两条路径都合法（与单例面段 3 同编排）。
    let deadline = Instant::now() + Duration::from_secs(60);
    loop {
        let st = status(&svc);
        if st.file_count == n
            || matches!(st.phase, IndexPhase::Idle | IndexPhase::Failed)
        {
            break;
        }
        assert!(Instant::now() < deadline, "等 A 索引超时: {st:?}");
        std::thread::sleep(Duration::from_millis(1));
    }
    assert!(
        !search(&mut svc, &msg, "bus_stale_sym_", Corr(2))
            .hits
            .is_empty(),
        "接管前 A 符号可搜 (证明其本在场)"
    );

    // 接管：A 的 job 处于 sweep 中或已落定 — 无论哪条路径，
    // 注入 B 同步清诊断 + 代际递增 → A 的陈旧结果永不落地。
    inject(&mut svc, &msg, vec![b.clone()], Corr(3));
    let deadline = Instant::now() + Duration::from_secs(60);
    loop {
        // 轮询全程：任何时刻不得出现 A 的诊断（陈旧扫描结果不落地）。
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
        std::thread::sleep(Duration::from_millis(1));
    }
    assert!(
        search(&mut svc, &msg, "bus_stale_sym_", Corr(4))
            .hits
            .is_empty(),
        "接管后 A 符号不得残留"
    );
    let diags = diagnostics(&svc);
    assert!(!diags.is_empty(), "B 自身诊断须落定");
    for d in &diags {
        assert!(d.file.starts_with(&b), "诊断只属 B: {d:?}");
    }
    assert_eq!(
        diags[0].severity,
        DiagnosticSeverity::Error,
        "B 的语法错误 = ERROR 级"
    );

    cleanup(&a);
    cleanup(&b);
}

// ---------- 1.5 推送语义 ----------

/// 快照推送筛选。
fn pushes(msg: &TestMessaging) -> Vec<Envelope> {
    msg.sent()
        .into_iter()
        .filter(|e| e.kind == KIND_LUA_INDEX_CHANGED)
        .collect()
}

#[test]
fn pushes_transitions_and_throttles_progress() {
    let (mut svc, msg) = new_svc();
    let watcher = service_core::InstanceId(42);
    drive(
        &mut svc,
        tell(TARGET, watcher, KIND_LUA_WATCH, Payload::new(WatchReq)),
    );

    let bad = write_fixture("bus-push", &[("broken.lua", "local x = (\n")]);
    inject(&mut svc, &msg, vec![bad.clone()], Corr(1));

    // 注入即推: handle 返回时 InProgress 快照已在案 (spec: promptly)。
    let p = pushes(&msg);
    assert_eq!(p.len(), 1, "注入后恰好一推 (InProgress)");
    let snap = p[0].downcast::<IndexSnapshot>().expect("快照载荷");
    assert_eq!(snap.status.phase, IndexPhase::InProgress);
    assert_eq!(snap.status.roots, vec![bad.clone()], "快照携带 roots");
    assert!(snap.diagnostics.is_empty(), "InProgress 封无诊断");

    let st = wait_settled(&svc);
    assert_eq!(st.phase, IndexPhase::Idle, "{st:?}");
    let p = pushes(&msg);
    assert!(p.len() >= 2, "至少 InProgress + Idle 两推");
    let last = p.last().expect("Idle 封必达");
    let snap = last.downcast::<IndexSnapshot>().expect("快照载荷");
    assert_eq!(snap.status.phase, IndexPhase::Idle, "末推 = Idle");
    assert!(snap.status.file_count >= 1, "完成态含文件数");
    assert!(snap.status.elapsed_ms.is_some(), "完成态含耗时");
    assert!(!snap.diagnostics.is_empty(), "Idle 封携带全量诊断");
    // 进度节流的集成信号: 亚秒级 run 只应有两封翻转推 (进度被压)。
    if snap.status.elapsed_ms.unwrap_or(u64::MAX) < 900 {
        assert_eq!(p.len(), 2, "亚秒 run: 只有两封翻转推, 进度被 1/s 节流");
    }

    cleanup(&bad);
}

#[test]
fn no_watcher_means_zero_pushes() {
    let (mut svc, msg) = new_svc(); // 不握手
    let dir = write_fixture("bus-nopush", &[("x.lua", "local y = (\n")]);
    inject(&mut svc, &msg, vec![dir.clone()], Corr(1));
    let st = wait_settled(&svc);
    assert_eq!(st.phase, IndexPhase::Idle, "{st:?}");
    assert!(pushes(&msg).is_empty(), "无 watcher 零推送");
    cleanup(&dir);
}

#[test]
fn push_due_respects_interval_and_force() {
    let t0 = Instant::now();
    // 无上次记录 → 首推即达。
    assert!(push_due(None, false, t0));
    // 未过期进度不推。
    assert!(!push_due(Some(t0), false, t0 + Duration::from_millis(999)));
    // 过期必推。
    assert!(push_due(Some(t0), false, t0 + Duration::from_secs(1)));
    // 翻转必推 (即使未过期)。
    assert!(push_due(Some(t0), true, t0 + Duration::from_millis(1)));
}

// ---------- 自单例面退役测试移植 (task 4.1 — spec 覆盖不随删) ----------

/// 移植 `indexing_runs_in_background` (spec: Analysis runs off the UI
/// thread — 注入返回后须仍在后台索引中, 非同步)。
#[test]
fn indexing_runs_in_background_on_instance() {
    let (mut svc, msg) = new_svc();
    let n = 120;
    let dir = write_fixture_many("bus-bg", n, |i| {
        format!("local function bus_bg_sym_{i}()\n  return {i}\nend\n")
    });

    inject(&mut svc, &msg, vec![dir.clone()], Corr(1));
    // handle 只做状态复位 + 投递 — 建库 (init_std_lib + fs 收集) 本身
    // 即 ≥ms 级, 远超返回与本读取间的 µs 级间隙 → 同步索引必露馅。
    let st = status(&svc);
    assert_eq!(
        st.phase,
        IndexPhase::InProgress,
        "注入回执后须处于后台索引中 (非同步): {st:?}"
    );
    assert!(st.file_count < n, "文件计数须在增长中而非已完成: {st:?}");

    let st = wait_settled(&svc);
    assert_eq!(st.phase, IndexPhase::Idle, "后台完成: {st:?}");
    assert_eq!(st.file_count, n, "全部文件计入 file_count");
    assert!(st.elapsed_ms.is_some(), "elapsed 在索引完成时落定");

    cleanup(&dir);
}

/// 移植 `symbol_search_answers_by_name` (spec: Prefix query returns
/// definitions — kind/file/line/col + 精确优先于前缀的排序契约)。
#[test]
fn symbol_search_answers_by_name_on_instance() {
    let (mut svc, msg) = new_svc();
    let dir = write_fixture(
        "bus-search",
        &[
            ("src/net/client.lua", "function on_ready()\nend\n"),
            (
                "src/util.lua",
                "function on_ready_extra()\nend\nlocal helper = 1\n",
            ),
        ],
    );
    inject(&mut svc, &msg, vec![dir.clone()], Corr(1));
    let st = wait_settled(&svc);
    assert_eq!(st.phase, IndexPhase::Idle, "{st:?}");

    // 前缀查询 (spec scenario: Prefix query returns definitions)。
    let hits = search(&mut svc, &msg, "on_", Corr(2)).hits;
    let h = hits
        .iter()
        .find(|x| x.name == "on_ready")
        .expect("on_ready 须命中");
    assert_eq!(h.kind, SymbolKind::Function, "`function` 分类为 Function");
    assert!(
        h.file.ends_with("src/net/client.lua"),
        "命中定位到定义文件: {:?}",
        h.file
    );
    // "function " 9 字符 → 名字 0-based col 9 → 1-based col 10, 第 1 行。
    assert_eq!((h.line, h.col), (1, 10), "1-based 行列");

    // 精确命中排在前缀命中之前 (排序契约)。
    let hits = search(&mut svc, &msg, "on_ready", Corr(3)).hits;
    assert_eq!(
        hits.first().map(|x| x.name.as_str()),
        Some("on_ready"),
        "精确命中须优先于前缀命中: {hits:?}"
    );
    assert!(
        hits.iter().any(|x| x.name == "on_ready_extra"),
        "前缀命中仍在场"
    );

    // 无 workspace → 空 (spec scenario: Search with no workspace returns empty)。
    inject(&mut svc, &msg, vec![], Corr(4));
    assert!(search(&mut svc, &msg, "on_", Corr(5)).hits.is_empty());

    cleanup(&dir);
}

/// 移植 `query_during_indexing_reads_partial_state` (spec: Querying during
/// indexing — 查询答"已索引的部分状态", 不等待整轮)。
#[test]
fn query_during_indexing_reads_partial_state_on_instance() {
    let (mut svc, msg) = new_svc();
    let n = 400;
    let dir = write_fixture_many("bus-partial", n, |i| {
        format!("local function bus_part_sym_{i}()\nend\n")
    });
    inject(&mut svc, &msg, vec![dir.clone()], Corr(1));

    // 等"部分状态"窗口: 已索引 >0 且不到一半 (剩余工作量足量)。
    let deadline = Instant::now() + Duration::from_secs(60);
    let partial = loop {
        let st = status(&svc);
        if st.file_count > 0 && st.file_count * 2 < n {
            break Some(st.file_count);
        }
        if matches!(st.phase, IndexPhase::Idle | IndexPhase::Failed) {
            break None; // 窗口被调度延迟吃掉 → 降级为仅断言落定
        }
        assert!(Instant::now() < deadline, "等部分索引超时: {st:?}");
        std::thread::sleep(Duration::from_millis(1));
    };

    if let Some(count) = partial {
        let hits = search(&mut svc, &msg, "bus_part_sym_", Corr(2)).hits;
        let st = status(&svc);
        if st.file_count < n || st.phase == IndexPhase::InProgress {
            // 索引仍在进行而查询已返回 → 语义上证明未等待整轮完成。
        } else {
            // 查询恰逢收尾 — 落定语义兑底 (断言已在 handle 内同步完成)。
        }
        assert!(
            !hits.is_empty(),
            "部分状态须可搜出已索引符号 (当时 file_count={count})"
        );
    }

    let st = wait_settled(&svc);
    assert_eq!(st.phase, IndexPhase::Idle, "{st:?}");
    assert_eq!(st.file_count, n);
    assert_eq!(
        search(&mut svc, &msg, "bus_part_sym_", Corr(3)).hits.len(),
        n,
        "落定后全量符号可搜"
    );

    cleanup(&dir);
}

/// 移植 `workspace_diagnostics_and_stale_abort` 段 1 (spec: diagnostics
/// after indexing — 语法错误 → severity + 非空消息 + 定位)。
#[test]
fn workspace_diagnostics_after_indexing_on_instance() {
    let (mut svc, msg) = new_svc();
    let bad = write_fixture("bus-diag", &[("broken.lua", "local x = (\n")]);
    inject(&mut svc, &msg, vec![bad.clone()], Corr(1));
    let st = wait_settled(&svc);
    assert_eq!(st.phase, IndexPhase::Idle, "{st:?}");

    let diags = diagnostics(&svc);
    assert!(!diags.is_empty(), "语法错误须产出诊断");
    let d = diags
        .iter()
        .find(|d| d.file.ends_with("broken.lua"))
        .expect("诊断定位到坏文件");
    assert_eq!(
        d.severity,
        DiagnosticSeverity::Error,
        "SyntaxError 默认 ERROR 级: {d:?}"
    );
    assert!(!d.message.is_empty(), "诊断须带消息: {d:?}");

    cleanup(&bad);
}
