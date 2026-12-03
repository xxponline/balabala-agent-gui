//! cpp-index section 无头契约 (change cpp-language-service task 4.2):
//! 真实装配链开签 → dedup → 注入前空态 → **配置 ask (桩) → 注入 ask 经
//! `service_layer`** → 推送落镜像 → 状态/命中/诊断行渲染。
//!
//! 与 crate 侧 view_tests 的分工: 那边测视图自身 (fake host), 本文件测
//! **主 crate 集成链** (register_builtin → 开签 → AppCppHost →
//! service_layer → 真服务 → 推送 → 镜像 → 渲染)。等待 = 显式泵到镜像
//! 满足条件 (lua_index_tests 同款纪律)。
//!
//! **无 `TEST_LOCK`**: 状态随实例、镜像随 app — 每测独立 app/bootstrap。
//! spawn 桩依赖 → `#[cfg(unix)]` (design D12)。
//!
//! 显式导入, 不用 glob — 防 `gpui_kit::*` 把 `#[test]` 解析到
//! `gpui_kit::test`。helper 为 lua_index_tests 同款本地副本。

use std::path::PathBuf;
use std::time::{Duration, Instant};

use gpui_kit::component::dock::PanelHandle;
use gpui_kit::test::TestWindowExt;
use gpui_kit::{
    AnyWindowHandle, AppContext, Bounds, Entity, Point, TestAppContext, WindowBounds,
    WindowOptions, px, size,
};

use crate::app::TerminalApp;
use crate::debug::panel::DebugSectionPanel;
use cpp_language_service::contract::IndexSnapshot;
use cpp_language_service::IndexPhase as CppPhase;

// ---------- helper (lua_index_tests 同款副本) ----------

fn open_app(cx: &mut TestAppContext) -> (AnyWindowHandle, Entity<TerminalApp>) {
    cx.update(gpui_kit::init);
    let (handle, app) = cx.update(|cx| {
        gpui_kit::open_window(
            WindowOptions {
                window_bounds: Some(WindowBounds::Windowed(Bounds {
                    origin: Point::default(),
                    size: size(px(1000.), px(600.)),
                })),
                ..Default::default()
            },
            cx,
            |window, cx| cx.new(|cx| TerminalApp::new(window, cx, None).expect("app 启动")),
        )
        .expect("open test window")
    });
    app.update(cx, |app, _| {
        app.service_layer.workspace.workspace = None;
    });
    (handle, app)
}

/// 走平行入口开一个 section (真实调用链)。
fn open_section_in(
    cx: &mut TestAppContext,
    handle: AnyWindowHandle,
    app: &Entity<TerminalApp>,
    id: &str,
) {
    cx.update_window(handle, |_, window, cx| {
        app.update(cx, |app, cx| app.open_debug_section(id, window, cx));
    })
    .expect("update window");
    cx.run_until_parked();
}

/// section 面板实体 (dedup 表 → dock → 两跳 downcast)。
fn section_entity(
    cx: &mut TestAppContext,
    app: &Entity<TerminalApp>,
    id: &str,
) -> Entity<DebugSectionPanel> {
    cx.update(|cx| {
        let app = app.read(cx);
        let panel_id = app
            .tab_panel_id(view_model_layer::TabKind::DebugSection, id, cx)
            .expect("账本登记 section");
        let area = app.dock_area.read(cx);
        let handle = area.panel(panel_id).expect("section 在 dock 中");
        let wrapped = PanelHandle::of(handle).expect("panel_handle 包装");
        wrapped
            .panel()
            .as_any()
            .downcast_ref::<Entity<DebugSectionPanel>>()
            .expect("inner 是 Entity<DebugSectionPanel>")
            .clone()
    })
}

/// 渲染一帧并取全部文本。
fn render_texts(handle: AnyWindowHandle, cx: &mut TestAppContext) -> Vec<String> {
    cx.update_window(handle, |_, window, cx| {
        window.render_frame(cx);
        gpui_kit::base::test_support::texts(window)
            .iter()
            .map(|t| t.text().to_string())
            .collect()
    })
    .expect("update window")
}

/// 临时目录 (pid 隔离)。
fn temp_dir(tag: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("cpp-sec-{tag}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).expect("mkdir");
    dir
}

/// 泵到 cpp 镜像满足条件并返回快照 (lua wait_lua_snapshot 同款)。
fn wait_cpp_snapshot(
    cx: &mut TestAppContext,
    app: &Entity<TerminalApp>,
    pred: impl Fn(&IndexSnapshot) -> bool,
    what: &str,
) -> IndexSnapshot {
    let deadline = Instant::now() + Duration::from_secs(30);
    loop {
        cx.run_until_parked();
        app.update(cx, |app, cx| app.poll_sessions(cx));
        let snap = cx.update(|cx| app.read(cx).service_layer.cpp_view().cloned());
        if let Some(s) = snap {
            if pred(&s) {
                return s;
            }
        }
        assert!(Instant::now() < deadline, "cpp 镜像未落定: {what}");
        std::thread::sleep(Duration::from_millis(4));
    }
}

/// 单测试多阶段 (lua_index_tests 同款): 装配/开签/空态/配置/注入/渲染
/// 全在一个测试里, 合并控制负载。
#[cfg(unix)]
#[gpui_kit::test]
fn cpp_index_section_open_configure_inject_and_render(cx: &mut TestAppContext) {
    let ws = temp_dir("ws");
    let fx = temp_dir("fx");
    std::fs::write(fx.join("a.cpp"), "int a;\n").expect("fixture");
    let stub = cpp_language_service::test_support::write_stub_clangd(&temp_dir("stub"));

    // open_app = 真实装配链: TerminalApp::new → ServiceLayer::bootstrap
    // (含 cpp 注册/装载/订阅) → register_builtin (cpp-index 登记) → menu。
    let (handle, app) = open_app(cx);
    assert!(
        crate::debug::section_by_id("cpp-index").is_some(),
        "装配链须登记 cpp-index (spec: Debug menu lists a cpp-index section)"
    );

    // ---- 开签 + dedup (spec: dedup identity is the section id) ----
    open_section_in(cx, handle, &app, "cpp-index");
    let first = section_entity(cx, &app, "cpp-index");
    open_section_in(cx, handle, &app, "cpp-index");
    let second = section_entity(cx, &app, "cpp-index");
    assert_eq!(first, second, "同 id 二次开签须 dedup 到同一面板");

    // ---- 注入前: 空态 (spec: Search before injection shows nothing;
    // 未解析 ≠ not found) ----
    let texts = render_texts(handle, cx);
    for expect in [
        "hits=0",
        "phase=Empty",
        "roots=(none)",
        "diagnostics=0",
        "clangd=unresolved",
    ] {
        assert!(
            texts.iter().any(|t| t.contains(expect)),
            "注入前须含 {expect:?}\n实际 texts={texts:?}"
        );
    }

    // ---- 配置 ask (design D6: 面板无写路径 — 校验/落盘全在服务)：
    // 受理与否由下方 `source == Configured` + 末尾零 notice 双兑底 ----
    app.update(cx, |app, _| {
        app.service_layer
            .submit_cpp_set_clangd_path(ws.clone(), stub.clone())
            .expect("配置 ask 已受理 (cpp Available)");
    });

    // ---- 注入 ask 经 service_layer (workspace 随 ask 携带, D10) ----
    app.update(cx, |app, _| {
        app.service_layer
            .submit_cpp_set_roots(vec![fx.clone()], Some(ws.clone()))
            .expect("注入 ask 已受理");
    });
    let snap = wait_cpp_snapshot(cx, &app, |s| s.status.phase == CppPhase::Idle, "Idle");
    assert_eq!(snap.status.file_count, 1, "源文件计入: {snap:?}");
    assert!(snap.status.elapsed_ms.is_some(), "elapsed 落定: {snap:?}");
    assert_eq!(
        snap.status.clangd_source,
        cpp_language_service::ClangdSource::Configured,
        "配置命中 (spec: Configured directory wins)"
    );
    // 诊断经推送落镜像 (publishDiagnostics + 尾推)。
    let snap = wait_cpp_snapshot(cx, &app, |s| !s.diagnostics.is_empty(), "诊断");
    assert!(
        snap.diagnostics[0].file.starts_with(&fx),
        "诊断定位到注入 root: {:?}",
        snap.diagnostics[0]
    );
    assert_eq!(snap.diagnostics[0].message, "stub diagnostic");
    let notices = app.update(cx, |app, _| app.service_layer.take_notices());
    assert!(notices.is_empty(), "成功路径零噪音: {notices:?}");

    // ---- 1s tick → 视图重发查询 → 回执落 hits 镜像 → 重渲染 ----
    let render_deadline = Instant::now() + Duration::from_secs(10);
    let texts = loop {
        cx.executor().advance_clock(Duration::from_secs(1));
        cx.run_until_parked();
        app.update(cx, |app, cx| app.poll_sessions(cx));
        let texts = render_texts(handle, cx);
        if texts.iter().any(|t| t.starts_with("stub_connect fn ")) {
            break texts;
        }
        assert!(
            Instant::now() < render_deadline,
            "命中行未渲染\n实际 texts={texts:?}"
        );
        std::thread::sleep(Duration::from_millis(4));
    };

    for expect in ["files=1", "phase=Idle", "clangd=configured", "hits=", "diagnostics="] {
        assert!(
            texts.iter().any(|t| t.contains(expect)),
            "注入后须含 {expect:?}\n实际 texts={texts:?}"
        );
    }
    assert!(
        texts
            .iter()
            .any(|t| t.starts_with("stub_connect fn ") && t.contains("stub.cpp:5:10")),
        "命中行 `stub_connect fn <root>/stub.cpp:5:10` 须渲染\n实际 texts={texts:?}"
    );
    assert!(
        texts
            .iter()
            .any(|t| t.starts_with("error ") && t.contains("stub diagnostic")),
        "诊断行 `error <file>… stub diagnostic` 须渲染\n实际 texts={texts:?}"
    );

    let _ = std::fs::remove_dir_all(&ws);
    let _ = std::fs::remove_dir_all(&fx);
    let _ = std::fs::remove_dir_all(&stub);
}
