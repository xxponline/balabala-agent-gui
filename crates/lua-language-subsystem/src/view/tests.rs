//! LuaIndexView 渲染契约 (task 3.1): 经窄缝 `LuaHost` 的 fake 实现驱动,
//! 断言行文渲染与 seam 用法 (首帧提交 / 注入 ask / 快照新鲜度重发 /
//! 回执按回显 query 过滤)。
//!
//! **不使用 `TEST_LOCK`**: 数据全在 fake host 内 (design D8), 与 service
//! 测试并行互不干扰。断言行文与渲染同源 (status_row/hit_row/diag_row)。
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

use super::LuaIndexView;
use crate::contract::IndexSnapshot;
use crate::types::{
    DiagnosticSeverity, IndexPhase, IndexStatus, LuaDiagnostic, SymbolHit, SymbolKind,
};
use app_core::contract::lua::{Effect as LuaEffect, LuaVm};

/// 毒锁恢复 (与 service 面同纪律)。
fn lock<T>(m: &Mutex<T>) -> MutexGuard<'_, T> {
    m.lock().unwrap_or_else(|p| p.into_inner())
}

/// 测试用宿主: 内存镜像 + 记录 submit (design D8)。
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

impl LuaVm for FakeHost {
    fn version(&self) -> u64 {
        0
    }
    fn view(&self) -> Option<IndexSnapshot> {
        lock(&self.snapshot).clone()
    }
    fn hits(&self) -> Option<(String, Vec<SymbolHit>)> {
        lock(&self.hits).clone()
    }
    fn take_effects(&self) -> Vec<LuaEffect> {
        Vec::new()
    }
    fn set_roots(&self, roots: Vec<PathBuf>) -> bool {
        lock(&self.roots).push(roots);
        true
    }
    fn search(&self, query: String) -> bool {
        lock(&self.searches).push(query);
        true
    }
}

/// 以 view 为根开窗 (无需 宿主根实体 — 视图自持窄缝)。
fn open_view(cx: &mut TestAppContext) -> (AnyWindowHandle, Entity<LuaIndexView>, Arc<FakeHost>) {
    cx.update(gpui::gpui_kit::init);
    let host = Arc::new(FakeHost::default());
    let for_view: Arc<dyn LuaVm> = host.clone();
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
            |_window, cx| cx.new(|cx| LuaIndexView::new(cx, Arc::clone(&for_view))),
        )
        .expect("open view window")
    });
    (handle, view, host)
}

/// 渲染一帧并取全部文本 (term_rate render_texts 同款)。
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

/// 设输入值 (走 set_value 测试缝, 同 solution_config)。
fn set_input(
    handle: AnyWindowHandle,
    view: &Entity<LuaIndexView>,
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

enum InputSlot {
    Root,
    Query,
}

/// 点 inject 按钮 (走 view 缝)。
fn click_inject(handle: AnyWindowHandle, view: &Entity<LuaIndexView>, cx: &mut TestAppContext) {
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
    // 对话框本体是正式构建胶水, 无头不触碰 (solution_config 同款纪律) —
    // 只断言控件渲染, 选择→填输入→注入的链路由 inject 缝测试覆盖。
    for control in ["root-label", "inject", "browse…"] {
        assert!(
            texts.iter().any(|t| t == control),
            "注入控件 {control:?} 须渲染\n实际 texts={texts:?}"
        );
    }
    assert!(
        !texts.iter().any(|t| t.contains(" fn ")),
        "空态不得有命中行: {texts:?}"
    );
    // 首帧即提交空查询 — "注入即见" 的前提 (空 query = 列全部符号)。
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
        },
        diagnostics: Arc::from(vec![LuaDiagnostic {
            file: PathBuf::from("/ws/demo/broken.lua"),
            line: 1,
            col: 9,
            severity: DiagnosticSeverity::Error,
            message: "unexpected symbol".into(),
        }]),
    });
    host.set_hits(
        "",
        vec![SymbolHit {
            name: "on_ready".into(),
            kind: SymbolKind::Function,
            file: PathBuf::from("/ws/demo/src/net/client.lua"),
            line: 1,
            col: 10,
        }],
    );

    // 快照新鲜度变化 → 重发当前查询 (对齐旧"每 render 重查"语义)。
    let before = host.searches().len();
    cx.executor().advance_clock(Duration::from_secs(1));
    cx.run_until_parked();
    let texts = render_texts(handle, cx);
    assert!(
        host.searches().len() > before,
        "快照变化须重发当前查询 (freshness 判据)"
    );
    for expect in [
        "files=2",
        "phase=Idle",
        "roots=/ws/demo",
        "hits=1",
        "diagnostics=1",
    ] {
        assert!(
            texts.iter().any(|t| t.contains(expect)),
            "注入后行须含 {expect:?}\n实际 texts={texts:?}"
        );
    }
    // 命中行: `name kind file:line:col`
    assert!(
        texts
            .iter()
            .any(|t| t.starts_with("on_ready fn ") && t.contains("client.lua:1:10")),
        "命中行 `on_ready fn <file>:1:10`\n实际 texts={texts:?}"
    );
    // 诊断行: `severity file:line:col message` — 坏文件 ERROR 级
    assert!(
        texts
            .iter()
            .any(|t| t.starts_with("error ") && t.contains("broken.lua")),
        "诊断行 `error <file>…`\n实际 texts={texts:?}"
    );

    // ---- 阶段 D: live search — 输入 query 即提交 (spec: as the user
    // types); 回执按回显 query 过滤, 陈旧回执显空 ----
    set_input(handle, &view, InputSlot::Query, "on_ready", cx);
    assert_eq!(
        host.searches().last().map(String::as_str),
        Some("on_ready"),
        "输入即提交 (无显式 submit)"
    );
    // 回执回显 = 当前 query → 命中显示。
    host.set_hits(
        "on_ready",
        vec![SymbolHit {
            name: "on_ready".into(),
            kind: SymbolKind::Function,
            file: PathBuf::from("/ws/demo/src/net/client.lua"),
            line: 1,
            col: 10,
        }],
    );
    let texts = render_texts(handle, cx);
    assert!(
        texts.iter().any(|t| t.starts_with("on_ready fn ")),
        "query 命中须在场: {texts:?}"
    );

    // 反向: 不匹配的 query → 镜像仍是旧回执 → 显空
    // (spec: 陈旧回执不覆盖当前查询 / no error is shown)。
    set_input(handle, &view, InputSlot::Query, "zzz_no_such_symbol", cx);
    assert_eq!(
        host.searches().last().map(String::as_str),
        Some("zzz_no_such_symbol"),
        "变化即重发"
    );
    let texts = render_texts(handle, cx);
    assert!(
        !texts.iter().any(|t| t.contains(" fn ")),
        "陈旧/不匹配回执须显空: {texts:?}"
    );
}
