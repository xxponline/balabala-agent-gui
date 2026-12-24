//! CppIndexView 渲染契约 (task 4.2): 经窄缝 `CppHost` 的 fake 实现驱动,
//! 断言行文渲染与 seam 用法 (首帧提交 / 注入 ask / 快照新鲜度重发 /
//! 回执按回显 query 过滤 / **解析回落提示可见** — debug-console spec)。
//!
//! **不使用 `TEST_LOCK`**: 数据全在 fake host 内, 与 service 测试并行
//! 互不干扰。断言行文与渲染同源 (status_row/hit_row/diag_row)。
//!
//! 显式导入, 不用 glob — 防 `gpui::gpui_kit::*` 把 `#[test]` 解析到
//! `gpui::gpui_kit::test` (panel_tests 同款教训)。

use std::path::PathBuf;
use std::sync::{Arc, Mutex, MutexGuard};
use std::time::Duration;

use gpui::gpui_kit::test::TestWindowExt;
use gpui::gpui_kit::{
    AnyWindowHandle, AppContext, Bounds, Entity, Point, TestAppContext, WindowBounds,
    WindowOptions, px, size,
};

use super::CppIndexView;
use crate::contract::IndexSnapshot;
use crate::types::{
    ClangdSource, CppDiagnostic, DiagnosticSeverity, IndexPhase, IndexStatus, SymbolHit, SymbolKind,
};
use app_core::contract::cpp::{CppVm, Effect as CppEffect};
use app_core::contract::workspace::{Effect as WsEffect, WorkspaceSnapshot, WorkspaceVm};
use std::sync::Arc as StdArc;

/// 毒锁恢复 (与 service 面同纪律)。
fn lock<T>(m: &Mutex<T>) -> MutexGuard<'_, T> {
    m.lock().unwrap_or_else(|p| p.into_inner())
}

/// 测试用宿主: 内存镜像 + 记录 submit。
#[derive(Default)]
struct FakeHost {
    snapshot: Mutex<Option<IndexSnapshot>>,
    hits: Mutex<Option<(String, Vec<SymbolHit>)>>,
    searches: Mutex<Vec<String>>,
    roots: Mutex<Vec<Vec<PathBuf>>>,
}

impl FakeHost {
    fn set_snapshot(&self, snap: IndexSnapshot) {
        *lock(&self.snapshot) = Some(snap);
    }

    fn set_hits(&self, query: &str, hits: Vec<SymbolHit>) {
        *lock(&self.hits) = Some((query.to_string(), hits));
    }

    fn searches(&self) -> Vec<String> {
        lock(&self.searches).clone()
    }

    fn roots(&self) -> Vec<Vec<PathBuf>> {
        lock(&self.roots).clone()
    }
}

impl CppVm for FakeHost {
    fn version(&self) -> u64 {
        0
    }
    fn view(&self) -> Option<IndexSnapshot> {
        lock(&self.snapshot).clone()
    }
    fn hits(&self) -> Option<(String, Vec<SymbolHit>)> {
        lock(&self.hits).clone()
    }
    fn take_effects(&self) -> Vec<CppEffect> {
        Vec::new()
    }
    fn set_roots(&self, roots: Vec<PathBuf>, _workspace_dir: Option<PathBuf>) -> bool {
        lock(&self.roots).push(roots);
        true
    }
    fn search(&self, query: String) -> bool {
        lock(&self.searches).push(query);
        true
    }
    fn set_clangd_path(&self, _workspace_dir: PathBuf, _clangd_dir: PathBuf) -> bool {
        true
    }
    fn watch(&self, _workspace_dir: Option<PathBuf>) -> bool {
        true
    }
}

struct EmptyWorkspace;
impl WorkspaceVm for EmptyWorkspace {
    fn snapshot(&self) -> StdArc<WorkspaceSnapshot> {
        StdArc::new(WorkspaceSnapshot::default())
    }
    fn version(&self) -> u64 {
        0
    }
    fn take_effects(&self) -> Vec<WsEffect> {
        Vec::new()
    }
    fn open(&self, _path: PathBuf) -> bool {
        false
    }
    fn op(&self, _invoke: app_core::contract::workspace::ActionInvoke, _label: String) -> bool {
        false
    }
    fn sessions(&self, _view: app_core::vocab::SessionView) -> bool {
        false
    }
    fn collapse_solution(&self, _id: String, _on: bool) -> bool {
        false
    }
    fn collapse_project(&self, _root: PathBuf, _on: bool) -> bool {
        false
    }
    fn form_start(&self) -> bool {
        false
    }
    fn form_fail(&self, _text: String) -> bool {
        false
    }
    fn form_ok(&self) -> bool {
        false
    }
    fn form_clear_error(&self) -> bool {
        false
    }
    fn consume_successes(&self, _ids: &[String]) -> bool {
        false
    }
}

/// 以 view 为根开窗 (无需 宿主根实体 — 视图自持窄缝)。
fn open_view(cx: &mut TestAppContext) -> (AnyWindowHandle, Entity<CppIndexView>, Arc<FakeHost>) {
    cx.update(gpui::gpui_kit::init);
    let host = Arc::new(FakeHost::default());
    let for_view: Arc<dyn CppVm> = host.clone();
    let ws: Arc<dyn WorkspaceVm> = Arc::new(EmptyWorkspace);
    let (handle, view) = cx.update(|cx| {
        gpui::gpui_kit::open_window(
            WindowOptions {
                window_bounds: Some(WindowBounds::Windowed(Bounds {
                    origin: Point::default(),
                    size: size(px(800.), px(600.)),
                })),
                ..Default::default()
            },
            cx,
            |_window, cx| cx.new(|cx| CppIndexView::new(cx, Arc::clone(&for_view), ws.clone())),
        )
        .expect("open view window")
    });
    (handle, view, host)
}

/// 渲染一帧并取全部文本。
fn render_texts(handle: AnyWindowHandle, cx: &mut TestAppContext) -> Vec<String> {
    cx.update_window(handle, |_, window, cx| {
        window.render_frame(cx);
        gpui::gpui_kit::base::test_support::texts(window)
            .iter()
            .map(|t| t.text().to_string())
            .collect()
    })
    .expect("update window")
}

enum InputSlot {
    Root,
    Query,
}

/// 设输入值 (走 set_value 测试缝, 同 solution_config)。
fn set_input(
    handle: AnyWindowHandle,
    view: &Entity<CppIndexView>,
    which: InputSlot,
    text: &str,
    cx: &mut TestAppContext,
) {
    let text = text.to_string();
    cx.update_window(handle, |_, window, cx| {
        view.update(cx, |view, cx| {
            let input = match which {
                InputSlot::Root => view.root_input.clone(),
                InputSlot::Query => view.query_input.clone(),
            }
            .expect("首帧已建输入");
            input.update(cx, |state, cx| state.set_value(text.as_str(), window, cx));
        });
    })
    .expect("set input");
    cx.run_until_parked(); // observe → notify → 重绘排队
}

/// 点 inject 按钮 (走 view 缝)。
fn click_inject(handle: AnyWindowHandle, view: &Entity<CppIndexView>, cx: &mut TestAppContext) {
    cx.update_window(handle, |_, _window, cx| {
        view.update(cx, |view, cx| view.inject(cx));
    })
    .expect("inject");
}

#[gpui::gpui_kit::test]
fn renders_status_hits_and_diagnostics(cx: &mut TestAppContext) {
    let (handle, view, host) = open_view(cx);

    // ---- 阶段 A: 空态 (镜像未推过 → 空态; spec: Search before injection
    // shows nothing) ----
    let texts = render_texts(handle, cx);
    for expect in [
        "files=0",
        "elapsed=-",
        "phase=Empty",
        "clangd=unresolved", // 未解析 ≠ not found (spec: 未注入前无解析结论)
        "roots=(none)",
        "hits=0",
        "diagnostics=0",
    ] {
        assert!(
            texts.iter().any(|t| t.contains(expect)),
            "空态行须含 {expect:?}\n实际 texts={texts:?}"
        );
    }
    // 注入控制全家桶: 手输 + inject + 系统目录选择框 (browse…) 在场。
    for control in ["root-label", "inject", "browse…"] {
        assert!(
            texts.iter().any(|t| t == control),
            "注入控件 {control:?} 须渲染\n实际 texts={texts:?}"
        );
    }
    // 首帧即提交空查询 — "注入即见" 的前提。
    assert_eq!(
        host.searches(),
        vec![String::new()],
        "首帧提交空查询 (spec: live search)"
    );

    // ---- 阶段 B: 注入控制 → ask 经窄缝发出 ----
    set_input(handle, &view, InputSlot::Root, "/ws/demo", cx);
    click_inject(handle, &view, cx);
    assert_eq!(
        host.roots(),
        vec![vec![PathBuf::from("/ws/demo")]],
        "inject 经窄缝发注入 ask"
    );
    // 空输入 = 清空 (spec: 空注入清空 workspace)。
    set_input(handle, &view, InputSlot::Root, "  ", cx);
    click_inject(handle, &view, cx);
    assert_eq!(host.roots().last(), Some(&Vec::new()), "空输入 = 清空 ask");

    // ---- 阶段 C: 推送落镜像 → 行文 (spec: file count / elapsed / phase
    // + hits + diagnostics; 诊断行 `severity file:line:col message`) ----
    host.set_snapshot(IndexSnapshot {
        status: IndexStatus {
            roots: vec![PathBuf::from("/ws/demo")],
            file_count: 2,
            elapsed_ms: Some(12),
            phase: IndexPhase::Idle,
            error: None,
            clangd_source: ClangdSource::Configured,
            resolution_hint: None,
            configured_dir: Some(PathBuf::from("/opt/llvm")),
        },
        diagnostics: Arc::from(vec![CppDiagnostic {
            file: PathBuf::from("/ws/demo/broken.cpp"),
            line: 3,
            col: 7,
            severity: DiagnosticSeverity::Error,
            message: "expected ';'".into(),
        }]),
    });
    host.set_hits(
        "",
        vec![SymbolHit {
            name: "connect".into(),
            kind: SymbolKind::Function,
            file: PathBuf::from("/ws/demo/src/net.cpp"),
            line: 4,
            col: 10,
        }],
    );

    // 快照新鲜度变化 → 重发当前查询。
    let before = host.searches().len();
    cx.executor().advance_clock(Duration::from_secs(1));
    cx.run_until_parked();
    let texts = render_texts(handle, cx);
    assert!(
        host.searches().len() > before,
        "快照变化重发查询: {}",
        host.searches().len()
    );
    for expect in [
        "files=2",
        "elapsed=12ms",
        "phase=Idle",
        "clangd=configured",
        "roots=/ws/demo",
        "hits=1",
        "connect fn /ws/demo/src/net.cpp:4:10",
        "diagnostics=1",
        "error /ws/demo/broken.cpp:3:7 expected ';'",
    ] {
        assert!(
            texts.iter().any(|t| t.contains(expect)),
            "行文须含 {expect:?}\n实际 texts={texts:?}"
        );
    }
}

/// debug-console spec: Resolution hint is visible — 回落 PATH 的提示必须
/// 出现在状态行 (而不是只有 idle phase)。
#[gpui::gpui_kit::test]
fn resolution_hint_renders_in_status(cx: &mut TestAppContext) {
    let (handle, _view, host) = open_view(cx);
    host.set_snapshot(IndexSnapshot {
        status: IndexStatus {
            roots: vec![PathBuf::from("/ws/demo")],
            file_count: 1,
            elapsed_ms: Some(3),
            phase: IndexPhase::Idle,
            error: None,
            clangd_source: ClangdSource::Path,
            resolution_hint: Some("configured path /old/llvm missed, fell back to PATH".into()),
            configured_dir: Some(PathBuf::from("/old/llvm")),
        },
        diagnostics: Arc::from([]),
    });
    cx.executor().advance_clock(Duration::from_secs(1));
    cx.run_until_parked();
    let texts = render_texts(handle, cx);
    assert!(
        texts.iter().any(|t| t.contains("clangd=path")
            && t.contains("configured path /old/llvm missed, fell back to PATH")),
        "回落提示须在状态行: {texts:?}"
    );
    // 失败态行文 (spec: failed with a \"clangd not found\" style error)。
    host.set_snapshot(IndexSnapshot {
        status: IndexStatus {
            roots: vec![PathBuf::from("/ws/demo")],
            file_count: 0,
            elapsed_ms: None,
            phase: IndexPhase::Failed,
            error: Some("clangd not found on PATH".into()),
            clangd_source: ClangdSource::NotFound,
            resolution_hint: None,
            configured_dir: None,
        },
        diagnostics: Arc::from([]),
    });
    cx.executor().advance_clock(Duration::from_secs(1));
    cx.run_until_parked();
    let texts = render_texts(handle, cx);
    assert!(
        texts.iter().any(|t| t.contains("phase=Failed")
            && t.contains("clangd=not found")
            && t.contains("clangd not found on PATH")),
        "失败态行文: {texts:?}"
    );
}

/// 回执按回显 query 过滤: 陈旧回执 (query ≠ 当前输入) 显空, 当前回执落。
#[gpui::gpui_kit::test]
fn stale_hits_are_hidden_by_query_echo(cx: &mut TestAppContext) {
    let (handle, view, host) = open_view(cx);
    let hit = |name: &str| SymbolHit {
        name: name.into(),
        kind: SymbolKind::Function,
        file: PathBuf::from("/ws/a.cpp"),
        line: 1,
        col: 1,
    };

    set_input(handle, &view, InputSlot::Query, "cur", cx);
    // 陈旧回执 (回显 query = 旧值) → 不显示。
    host.set_hits("old", vec![hit("old_hit")]);
    cx.executor().advance_clock(Duration::from_secs(1));
    cx.run_until_parked();
    let texts = render_texts(handle, cx);
    assert!(
        texts.iter().any(|t| t.contains("hits=0")),
        "陈旧回执显空: {texts:?}"
    );
    assert!(
        !texts.iter().any(|t| t.contains("old_hit")),
        "陈旧命中不得渲染: {texts:?}"
    );

    // 当前回执 (回显 = 当前输入) → 落。
    host.set_hits("cur", vec![hit("cur_hit")]);
    cx.executor().advance_clock(Duration::from_secs(1));
    cx.run_until_parked();
    let texts = render_texts(handle, cx);
    assert!(
        texts.iter().any(|t| t.contains("hits=1")),
        "当前回执计数: {texts:?}"
    );
    assert!(
        texts.iter().any(|t| t.contains("cur_hit")),
        "当前回执落镜像: {texts:?}"
    );
}
