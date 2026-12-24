//! 实例态契约（change lua-language-subsystem-bus task 1.4；clean-batch 改
//! **纯核直驱**形态）：真实 emmylua 后端 + 分块自投队列缝（`self_ref`
//! 缺位 ⇒ 自投消息入内部队列，`settle`/`step` 迭代驱动 —— 状态机语义与
//! actor 通路逐字一致）。
//!
//! "喂消息、断状态"：注入经 `on_set_roots`，搜索经 `on_search`（块间
//! 插队），推送经捕获型推口。慢建库不阻塞信箱 / fail-fast 的钉在
//! `actor_tests`（真 actor）上验。fixture 以 `bus-` 前缀 pid 隔离。

use std::path::PathBuf;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use super::LuaIndexService;
use crate::contract::{IndexChanged, LuaEvents, SearchHits, SearchReq, SetRootsReq};
use crate::types::{DiagnosticSeverity, IndexPhase, IndexStatus, LuaDiagnostic, SymbolKind};

/// 捕获型推口（同步断言面）。
#[derive(Clone, Default)]
struct PushCapture(Arc<Mutex<Vec<IndexChanged>>>);

impl LuaEvents for PushCapture {
    fn on_index_changed(&self, event: IndexChanged) {
        self.0.lock().expect("capture poisoned").push(event);
    }
}

impl PushCapture {
    fn take(&self) -> Vec<IndexChanged> {
        std::mem::take(&mut *self.0.lock().expect("capture poisoned"))
    }
}

fn new_svc() -> (LuaIndexService, PushCapture) {
    (LuaIndexService::new(), PushCapture::default())
}

fn watch(svc: &mut LuaIndexService, cap: &PushCapture) {
    svc.set_subscriber(std::sync::Arc::new(cap.clone()));
}

fn status(svc: &LuaIndexService) -> IndexStatus {
    svc.status.clone()
}

fn diagnostics(svc: &LuaIndexService) -> Vec<LuaDiagnostic> {
    svc.diagnostics.clone()
}

/// 注入（受理即回执）+ 排干自投队列到落定（纯核缝：同步收敛）。
fn inject_settled(svc: &mut LuaIndexService, roots: Vec<PathBuf>) {
    assert_eq!(
        svc.on_set_roots(SetRootsReq { roots }),
        Ok(()),
        "注入应受理"
    );
    svc.settle();
}

/// 注入同步半边（不排干 —— 后台索引语义/块间插队用例）。
fn inject(svc: &mut LuaIndexService, roots: Vec<PathBuf>) {
    assert_eq!(
        svc.on_set_roots(SetRootsReq { roots }),
        Ok(()),
        "注入应受理"
    );
}

fn search(svc: &LuaIndexService, query: &str) -> SearchHits {
    let hits = svc.on_search(SearchReq {
        query: query.to_string(),
    });
    assert_eq!(hits.query, query, "回执回显 query (design D3)");
    hits
}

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

// ---------- 全量替换 ----------

#[test]
fn set_roots_acks_and_full_replaces() {
    let (mut svc, _cap) = new_svc();
    let a = write_fixture("bus-repl-a", &[("lib.lua", "function alpha_fn()\nend\n")]);
    let b = write_fixture("bus-repl-b", &[("lib.lua", "function beta_fn()\nend\n")]);

    inject_settled(&mut svc, vec![a.clone()]);
    let st = status(&svc);
    assert_eq!(st.phase, IndexPhase::Idle, "A 索引落定: {st:?}");
    assert_eq!(st.roots, vec![a.clone()], "状态记录注入 roots");
    assert!(
        search(&svc, "alpha")
            .hits
            .iter()
            .any(|h| h.name == "alpha_fn"),
        "A 符号可搜出"
    );

    // 全量替换的同步半边：替换后旧符号即刻不可见（不等索引）。
    inject(&mut svc, vec![b.clone()]);
    assert!(
        search(&svc, "alpha").hits.is_empty(),
        "替换后旧符号须同步消失"
    );
    svc.settle();
    let st = status(&svc);
    assert_eq!(st.phase, IndexPhase::Idle, "B 索引落定: {st:?}");
    assert_eq!(st.roots, vec![b.clone()]);
    assert!(
        search(&svc, "beta")
            .hits
            .iter()
            .any(|h| h.name == "beta_fn"),
        "B 符号可搜出"
    );
    assert!(
        search(&svc, "alpha").hits.is_empty(),
        "旧 roots 符号不得残留"
    );

    // 空注入 = 清空一切（spec: Empty injection clears everything）。
    inject(&mut svc, vec![]);
    let st = status(&svc);
    assert_eq!(st.phase, IndexPhase::Empty, "空注入即刻 Empty");
    assert!(st.roots.is_empty());
    assert!(search(&svc, "beta").hits.is_empty());
    assert!(diagnostics(&svc).is_empty(), "空注入后诊断为空");

    cleanup(&a);
    cleanup(&b);
}

#[test]
fn search_without_workspace_is_empty() {
    let (svc, _cap) = new_svc();
    assert!(
        search(&svc, "anything").hits.is_empty(),
        "无 workspace → 空列表"
    );
}

#[test]
fn build_offload_only_on_non_empty_injection() {
    let (mut svc, _cap) = new_svc();
    assert_eq!(svc.pending_len(), 0, "起点无自投任务 (惰性)");

    // 空注入 = 清空，不投任务。
    inject(&mut svc, vec![]);
    assert_eq!(svc.pending_len(), 0, "空注入不起建库任务");
    assert_eq!(status(&svc).phase, IndexPhase::Empty);

    let dir = write_fixture("bus-lazy", &[("x.lua", "function lazy_fn()\nend\n")]);
    inject(&mut svc, vec![dir.clone()]);
    assert!(svc.pending_len() > 0, "首个非空注入才起建库任务");
    svc.settle();
    assert_eq!(status(&svc).phase, IndexPhase::Idle);
    cleanup(&dir);
}

#[test]
fn watch_records_subscriber_without_push() {
    let (mut svc, cap) = new_svc();
    watch(&mut svc, &cap);
    // lua watch 不即时推（旧行为逐字 —— 首个写点即达）。
    assert!(cap.take().is_empty(), "watch 握手不推");
    let dir = write_fixture("bus-watch", &[("x.lua", "local y = (\n")]);
    inject_settled(&mut svc, vec![dir.clone()]);
    assert!(!cap.take().is_empty(), "首个写点即推");
    cleanup(&dir);
}

// ---------- 代际中止 ----------

#[test]
fn stale_generation_never_lands() {
    let (mut svc, _cap) = new_svc();
    let n = 120;
    let a = write_fixture_many("bus-stale-a", n, |i| {
        format!("local function bus_stale_sym_{i}()\nend\nlocal x = (\n")
    });
    let b = write_fixture("bus-stale-b", &[("only.lua", "local z = (\n")]);

    inject(&mut svc, vec![a.clone()]);
    // 驱动到 A 索引完成（file_count==n）— 此刻诊断扫描在途（队列里）。
    let deadline = Instant::now() + Duration::from_secs(60);
    loop {
        if status(&svc).file_count == n
            || matches!(status(&svc).phase, IndexPhase::Idle | IndexPhase::Failed)
        {
            break;
        }
        assert!(svc.step(), "自投队列不得提前空");
        assert!(Instant::now() < deadline, "等 A 索引超时");
    }
    assert!(
        !search(&svc, "bus_stale_sym_").hits.is_empty(),
        "接管前 A 符号可搜 (证明其本在场)"
    );

    // 接管：注入 B 同步清诊断 + 代际递增 → A 的陈旧自投消息永不落地。
    inject(&mut svc, vec![b.clone()]);
    svc.settle(); // 队列里 A 的陈旧块/诊断按代际丢弃
    assert!(
        search(&svc, "bus_stale_sym_").hits.is_empty(),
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
        "B 语法错误 = ERROR"
    );

    cleanup(&a);
    cleanup(&b);
}

// ---------- 推送语义 ----------

#[test]
fn pushes_transitions_and_throttles_progress() {
    let (mut svc, cap) = new_svc();
    watch(&mut svc, &cap);

    let bad = write_fixture("bus-push", &[("broken.lua", "local x = (\n")]);
    inject(&mut svc, vec![bad.clone()]);

    // 注入即推: 同步半边返回时 InProgress 快照已在案 (spec: promptly)。
    let p = cap.take();
    assert_eq!(p.len(), 1, "注入后恰好一推 (InProgress)");
    assert_eq!(p[0].0.status.phase, IndexPhase::InProgress);
    assert_eq!(p[0].0.status.roots, vec![bad.clone()], "快照携带 roots");
    assert!(p[0].0.diagnostics.is_empty(), "InProgress 封无诊断");

    svc.settle();
    assert_eq!(status(&svc).phase, IndexPhase::Idle);
    let p = cap.take();
    assert!(p.len() >= 1, "至少 Idle 翻转推");
    let last = p.last().expect("Idle 封必达");
    assert_eq!(last.0.status.phase, IndexPhase::Idle, "末推 = Idle");
    assert!(last.0.status.file_count >= 1, "完成态含文件数");
    assert!(last.0.status.elapsed_ms.is_some(), "完成态含耗时");
    assert!(!last.0.diagnostics.is_empty(), "Idle 封携带全量诊断");
    // 进度节流集成信号: 亚秒级 run 只有翻转推 (进度被压)。
    if last.0.status.elapsed_ms.unwrap_or(u64::MAX) < 900 {
        assert_eq!(p.len(), 1, "亚秒 run: 只有 Idle 翻转推, 进度被 1/s 节流");
    }

    cleanup(&bad);
}

#[test]
fn no_watcher_means_zero_pushes() {
    let (mut svc, cap) = new_svc(); // 不握手
    let dir = write_fixture("bus-nopush", &[("x.lua", "local y = (\n")]);
    inject_settled(&mut svc, vec![dir.clone()]);
    assert_eq!(status(&svc).phase, IndexPhase::Idle);
    assert!(cap.take().is_empty(), "无 watcher 零推送");
    cleanup(&dir);
}

#[test]
fn push_due_respects_interval_and_force() {
    let t0 = Instant::now();
    assert!(LuaIndexService::push_due(None, false, t0));
    assert!(!LuaIndexService::push_due(
        Some(t0),
        false,
        t0 + Duration::from_millis(999)
    ));
    assert!(LuaIndexService::push_due(
        Some(t0),
        false,
        t0 + Duration::from_secs(1)
    ));
    assert!(LuaIndexService::push_due(
        Some(t0),
        true,
        t0 + Duration::from_millis(1)
    ));
}

// ---------- 后台索引 / 部分可见性 ----------

/// spec: Analysis runs off the UI thread — 注入同步半边返回后须仍在
/// 后台索引中（建库任务在队列里, 非同步完成）。
#[test]
fn indexing_runs_in_background() {
    let (mut svc, _cap) = new_svc();
    let n = 120;
    let dir = write_fixture_many("bus-bg", n, |i| {
        format!("local function bus_bg_sym_{i}()\n  return {i}\nend\n")
    });

    inject(&mut svc, vec![dir.clone()]);
    let st = status(&svc);
    assert_eq!(
        st.phase,
        IndexPhase::InProgress,
        "注入回执后须处于后台索引中: {st:?}"
    );
    assert!(st.file_count < n, "文件计数须在增长中而非已完成: {st:?}");

    svc.settle();
    let st = status(&svc);
    assert_eq!(st.phase, IndexPhase::Idle, "后台完成: {st:?}");
    assert_eq!(st.file_count, n, "全部文件计入 file_count");
    assert!(st.elapsed_ms.is_some(), "elapsed 在索引完成时落定");

    cleanup(&dir);
}

#[test]
fn symbol_search_answers_by_name() {
    let (mut svc, _cap) = new_svc();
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
    inject_settled(&mut svc, vec![dir.clone()]);
    assert_eq!(status(&svc).phase, IndexPhase::Idle);

    let hits = search(&svc, "on_").hits;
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
    assert_eq!((h.line, h.col), (1, 10), "1-based 行列");

    let hits = search(&svc, "on_ready").hits;
    assert_eq!(
        hits.first().map(|x| x.name.as_str()),
        Some("on_ready"),
        "精确优先于前缀"
    );
    assert!(
        hits.iter().any(|x| x.name == "on_ready_extra"),
        "前缀命中仍在场"
    );

    inject(&mut svc, vec![]);
    assert!(search(&svc, "on_").hits.is_empty());

    cleanup(&dir);
}

/// **D2 模式件专属钉（块间插队）**：索引进行中发搜索，拿到部分状态、
/// 不等整轮 —— 确定性驱动（喂一块 → 搜索 → 再排干）。
#[test]
fn query_during_indexing_reads_partial_state() {
    let (mut svc, _cap) = new_svc();
    let n = 400;
    let dir = write_fixture_many("bus-partial", n, |i| {
        format!("local function bus_part_sym_{i}()\nend\n")
    });
    inject(&mut svc, vec![dir.clone()]);

    // 驱动到"部分状态"窗口: 已索引 >0 且不到一半（建库块 + 若干喂块）。
    let deadline = Instant::now() + Duration::from_secs(60);
    loop {
        let st = status(&svc);
        if st.file_count > 0 && st.file_count * 2 < n {
            break;
        }
        assert!(svc.step(), "自投队列不得提前空");
        assert!(Instant::now() < deadline, "等部分索引超时");
    }
    let count = status(&svc).file_count;
    assert_eq!(status(&svc).phase, IndexPhase::InProgress, "仍在索引中");
    let hits = search(&svc, "bus_part_sym_").hits;
    assert!(
        !hits.is_empty(),
        "部分状态须可搜出已索引符号 (当时 file_count={count})"
    );
    assert!(hits.len() < n, "部分状态非全量 (未等待整轮)");

    svc.settle();
    assert_eq!(status(&svc).phase, IndexPhase::Idle);
    assert_eq!(status(&svc).file_count, n);
    assert_eq!(
        search(&svc, "bus_part_sym_").hits.len(),
        n,
        "落定后全量符号可搜"
    );

    cleanup(&dir);
}

#[test]
fn workspace_diagnostics_after_indexing() {
    let (mut svc, _cap) = new_svc();
    let bad = write_fixture("bus-diag", &[("broken.lua", "local x = (\n")]);
    inject_settled(&mut svc, vec![bad.clone()]);
    assert_eq!(status(&svc).phase, IndexPhase::Idle);

    let diags = diagnostics(&svc);
    assert!(!diags.is_empty(), "语法错误须产出诊断");
    let d = diags
        .iter()
        .find(|d| d.file.ends_with("broken.lua"))
        .expect("诊断定位坏文件");
    assert_eq!(
        d.severity,
        DiagnosticSeverity::Error,
        "SyntaxError 默认 ERROR: {d:?}"
    );
    assert!(!d.message.is_empty(), "诊断须带消息: {d:?}");

    cleanup(&bad);
}

/// 建库失败（root 非法）→ 代际仍当前才落 Failed + 翻转推。
#[test]
fn invalid_root_lands_failed() {
    let (mut svc, cap) = new_svc();
    watch(&mut svc, &cap);
    let bogus = std::env::temp_dir().join(format!("lua-nonexistent-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&bogus);
    inject(&mut svc, vec![bogus]);
    svc.settle();
    let st = status(&svc);
    assert_eq!(st.phase, IndexPhase::Failed, "非法 root 落 Failed: {st:?}");
    assert!(st.error.is_some(), "Failed 带错误文案");
    let p = cap.take();
    assert!(
        p.iter().any(|e| e.0.status.phase == IndexPhase::Failed),
        "Failed 翻转必推"
    );
}
