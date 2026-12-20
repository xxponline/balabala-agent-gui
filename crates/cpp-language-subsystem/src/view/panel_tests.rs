//! ClangdConfigView 渲染契约 (task 5.1): 经窄缝 `ClangdConfigHost` 的
//! fake 实现驱动 — 断言**解析状态行四态** (configured / PATH 回落提示 /
//! not found / unresolved — spec: Resolution outcome is visible)、
//! 开面板绑定 (design D10)、提交经窄缝发出 ask 载荷 (面板零写路径)、
//! 预填不踩手输值。
//!
//! 显式导入, 不用 glob — 防 `gpui::gpui_kit::*` 把 `#[test]` 解析到
//! `gpui::gpui_kit::test`。

use std::path::PathBuf;
use std::sync::{Arc, Mutex, MutexGuard};

use gpui::gpui_kit::test::TestWindowExt;
use gpui::gpui_kit::{
    AnyWindowHandle, App, AppContext, Bounds, Entity, Point, TestAppContext, WindowBounds,
    WindowOptions, px, size,
};

use super::{ClangdConfigHost, ClangdConfigView};
use crate::contract::IndexSnapshot;
use crate::types::{ClangdSource, IndexPhase, IndexStatus};

fn lock<T>(m: &Mutex<T>) -> MutexGuard<'_, T> {
    m.lock().unwrap_or_else(|p| p.into_inner())
}

/// 测试用宿主: 内存镜像 + 记录 bind/submit。
#[derive(Default)]
struct FakeHost {
    snapshot: Mutex<Option<IndexSnapshot>>,
    bound: Mutex<bool>,
    submitted: Mutex<Vec<PathBuf>>,
}

impl FakeHost {
    fn set_snapshot(&self, snap: IndexSnapshot) {
        *lock(&self.snapshot) = Some(snap);
    }

    fn bound(&self) -> bool {
        *lock(&self.bound)
    }

    fn submitted(&self) -> Vec<PathBuf> {
        lock(&self.submitted).clone()
    }
}

impl ClangdConfigHost for FakeHost {
    fn snapshot(&self, _cx: &App) -> Option<IndexSnapshot> {
        lock(&self.snapshot).clone()
    }

    fn bind(&self, _cx: &mut App) {
        *lock(&self.bound) = true;
    }

    fn set_clangd_path(&self, clangd_dir: PathBuf, _cx: &mut App) {
        lock(&self.submitted).push(clangd_dir);
    }
}

/// 状态快照工厂 (测试行文用)。
fn snap(status: IndexStatus) -> IndexSnapshot {
    IndexSnapshot {
        status,
        diagnostics: Arc::from([]),
    }
}

fn status(
    source: ClangdSource,
    configured: Option<PathBuf>,
    hint: Option<String>,
    error: Option<String>,
) -> IndexStatus {
    IndexStatus {
        roots: Vec::new(),
        file_count: 0,
        elapsed_ms: None,
        phase: if error.is_some() {
            IndexPhase::Failed
        } else {
            IndexPhase::Empty
        },
        error,
        clangd_source: source,
        resolution_hint: hint,
        configured_dir: configured,
    }
}

/// 以面板为根开窗 (无需 TerminalApp — 视图自持窄缝)。
fn open_panel(
    cx: &mut TestAppContext,
) -> (AnyWindowHandle, Entity<ClangdConfigView>, Arc<FakeHost>) {
    cx.update(gpui::gpui_kit::init);
    let host = Arc::new(FakeHost::default());
    let for_view: Arc<dyn ClangdConfigHost> = host.clone();
    let (handle, view) = cx.update(|cx| {
        gpui::gpui_kit::open_window(
            WindowOptions {
                window_bounds: Some(WindowBounds::Windowed(Bounds {
                    origin: Point::default(),
                    size: size(px(800.), px(400.)),
                })),
                ..Default::default()
            },
            cx,
            |_window, cx| cx.new(|cx| ClangdConfigView::new(cx, Arc::clone(&for_view))),
        )
        .expect("open panel window")
    });
    // new() 里的 bind 是 defer — 刷一拍效果再返回 (否则 bound 断言扑空)。
    cx.run_until_parked();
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

/// 设目录输入值 (set_value 测试缝)。
fn set_dir(
    handle: AnyWindowHandle,
    view: &Entity<ClangdConfigView>,
    text: &str,
    cx: &mut TestAppContext,
) {
    let text = text.to_string();
    cx.update_window(handle, |_, window, cx| {
        view.update(cx, |view, cx| {
            let input = view.dir_input.clone().expect("首帧已建输入");
            input.update(cx, |state, cx| state.set_value(text.as_str(), window, cx));
        });
    })
    .expect("set input");
    cx.run_until_parked();
}

/// 点 save (走 view 缝)。
fn click_save(handle: AnyWindowHandle, view: &Entity<ClangdConfigView>, cx: &mut TestAppContext) {
    cx.update_window(handle, |_, _window, cx| {
        view.update(cx, |view, cx| view.submit(cx));
    })
    .expect("save");
}

#[gpui::gpui_kit::test]
fn renders_resolution_states_and_controls(cx: &mut TestAppContext) {
    let (handle, _view, host) = open_panel(cx);

    // ---- 开面板即绑定 (design D10) ----
    assert!(host.bound(), "面板创建即发 watch 绑定 (D10)");

    // ---- 未推过镜像 → unresolved ----
    let texts = render_texts(handle, cx);
    assert!(
        texts.iter().any(|t| t.contains("clangd=unresolved")),
        "空态状态行: {texts:?}"
    );
    for control in ["dir-label", "browse…", "save"] {
        assert!(
            texts.iter().any(|t| t == control),
            "控件 {control:?} 须渲染: {texts:?}"
        );
    }

    // ---- Configured 态 + 配置目录可见 (design D8: shows the current
    // configured directory) ----
    host.set_snapshot(snap(status(
        ClangdSource::Configured,
        Some(PathBuf::from("/opt/llvm/bin")),
        None,
        None,
    )));
    let texts = render_texts(handle, cx);
    assert!(
        texts.iter().any(|t| t.contains("clangd=configured")
            && t.contains("configured=/opt/llvm/bin")),
        "Configured 态行: {texts:?}"
    );

    // ---- PATH 回落态: hint 必须可见 (spec: Fallback SHALL NOT be silent) ----
    host.set_snapshot(snap(status(
        ClangdSource::Path,
        Some(PathBuf::from("/old/llvm")),
        Some("configured path /old/llvm missed, fell back to PATH".into()),
        None,
    )));
    let texts = render_texts(handle, cx);
    assert!(
        texts.iter().any(|t| t.contains("clangd=path")
            && t.contains("configured path /old/llvm missed, fell back to PATH")),
        "回落提示须在状态行: {texts:?}"
    );

    // ---- not found 态: 错误行文可见 ----
    host.set_snapshot(snap(status(
        ClangdSource::NotFound,
        None,
        None,
        Some("clangd not found on PATH".into()),
    )));
    let texts = render_texts(handle, cx);
    assert!(
        texts.iter().any(|t| t.contains("clangd=not found")
            && t.contains("clangd not found on PATH")),
        "not found 态行: {texts:?}"
    );
}

/// 提交经窄缝发出 ask 载荷 (面板零写路径 — spec: the panel never writes
/// the file directly; design D8)。
#[gpui::gpui_kit::test]
fn submit_sends_ask_through_host(cx: &mut TestAppContext) {
    let (handle, view, host) = open_panel(cx);
    render_texts(handle, cx); // 首帧建输入

    set_dir(handle, &view, "/opt/my-llvm/bin", cx);
    click_save(handle, &view, cx);
    assert_eq!(
        host.submitted(),
        vec![PathBuf::from("/opt/my-llvm/bin")],
        "save → set_clangd_path ask 载荷 = 输入目录"
    );

    // 空输入 = 不发 ask (不产生无效请求)。
    set_dir(handle, &view, "   ", cx);
    click_save(handle, &view, cx);
    assert_eq!(
        host.submitted().len(),
        1,
        "空输入不发 ask (仅一次有效提交)"
    );
}

/// 预填不踩手输值: 镜像配置目录只在输入未被手改时填充。
#[gpui::gpui_kit::test]
fn prefill_follows_mirror_without_clobbering_typing(cx: &mut TestAppContext) {
    let (handle, view, host) = open_panel(cx);
    render_texts(handle, cx);

    // 手输一个值 → 镜像随后到达 (configured 不同) → 手输保留。
    set_dir(handle, &view, "/hand/typed", cx);
    host.set_snapshot(snap(status(
        ClangdSource::Configured,
        Some(PathBuf::from("/mirror/dir")),
        None,
        None,
    )));
    cx.executor().advance_clock(std::time::Duration::from_secs(1));
    cx.run_until_parked();
    let value = cx
        .update_window(handle, |_, _window, cx| {
            view.update(cx, |view, cx| {
                view.dir_input
                    .clone()
                    .expect("首帧已建输入")
                    .read(cx)
                    .value()
                    .to_string()
            })
        })
        .expect("读输入");
    assert_eq!(
        value, "/hand/typed",
        "手输值不得被镜像预填覆盖"
    );
}
