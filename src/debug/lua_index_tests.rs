//! lua-index section 无头契约 (task 3.3/4.2): 真实装配链开签 → dedup →
//! 注入前空命中 → **注入 ask 经 `service_layer`** → 推送落镜像 →
//! 命中/诊断行渲染。
//!
//! 与 view_tests 的分工: crate 侧测**视图自身** (窄缝 fake host), 本文件测
//! **主 crate 集成链** (register_builtin → 开签 → AppLuaHost → service_layer
//! → 真服务 → 推送 → 镜像 → 渲染)。等待 = 显式泵到镜像满足条件
//! (asset_overview_tests 同款纪律; 生产侧由 50ms 泵自愈)。
//!
//! **无 `TEST_LOCK`**: 状态随实例、镜像随 app — 每测独立 app/bootstrap
//! (change lua-language-service-bus design D8, 可与其它测试并行)。
//!
//! 显式导入, 不用 glob — 防 `gpui_kit::*` 把 `#[test]` 解析到
//! `gpui_kit::test` (panel_tests 同款教训)。helper 为 term_rate_tests
//! 同款本地副本 (codebase 惯例: 样板本地复制不抽公共)。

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
use lua_language_service::contract::IndexSnapshot;
use lua_language_service::IndexPhase;

// ---------- helper (term_rate_tests 同款副本) ----------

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

/// 走平行入口开一个 section (真实调用链: update_window → app.update)。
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

/// 渲染一帧并取全部文本 (term_rate render_texts 同款)。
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

/// 写 fixture 目录 (pid 隔离) — crate 侧 view_tests 同款本地副本。
fn write_fixture(tag: &str, files: &[(&str, &str)]) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("lua-sec-{tag}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    for (rel, content) in files {
        let path = dir.join(rel);
        std::fs::create_dir_all(path.parent().expect("fixture parent")).expect("mkdir fixture");
        std::fs::write(&path, content).expect("write fixture");
    }
    dir
}

/// 泵到 lua 镜像满足条件并返回快照 (asset `wait_asset_state` 同款)。
/// 索引含 init_std_lib 建库, 给 60s 宽界 (与 crate 侧 wait_settled 同)。
fn wait_lua_snapshot(
    cx: &mut TestAppContext,
    app: &Entity<TerminalApp>,
    pred: impl Fn(&IndexSnapshot) -> bool,
    what: &str,
) -> IndexSnapshot {
    let deadline = Instant::now() + Duration::from_secs(60);
    loop {
        cx.run_until_parked();
        app.update(cx, |app, cx| app.poll_sessions(cx));
        let snap = cx.update(|cx| app.read(cx).service_layer.lua_view().cloned());
        if let Some(s) = snap {
            if pred(&s) {
                return s;
            }
        }
        assert!(Instant::now() < deadline, "lua 镜像未落定: {what}");
        std::thread::sleep(Duration::from_millis(4));
    }
}

/// 单测试多阶段 (term_rate 同款): 每个测试 = 一个完整 app 启动,
/// 合并控制负载。注入前空态 / 注入后命中+诊断 / dedup 全在一个测试里。
#[gpui_kit::test]
fn lua_index_section_open_dedup_and_render(cx: &mut TestAppContext) {
    let dir = write_fixture(
        "sec",
        &[
            ("src/net/client.lua", "function on_ready()\nend\n"),
            ("broken.lua", "local x = (\n"),
        ],
    );

    // open_app = 真实装配链: TerminalApp::new → ServiceLayer::bootstrap
    // (含 lua 注册/装载/订阅) → register_builtin (lua-index 登记) → menu。
    let (handle, app) = open_app(cx);
    assert!(
        crate::debug::section_by_id("lua-index").is_some(),
        "装配链须登记 lua-index (spec: Debug menu lists a lua-index section)"
    );

    // ---- 开签 + dedup (spec: dedup identity is the section id) ----
    open_section_in(cx, handle, &app, "lua-index");
    let first = section_entity(cx, &app, "lua-index");
    open_section_in(cx, handle, &app, "lua-index");
    let second = section_entity(cx, &app, "lua-index");
    assert_eq!(first, second, "同 id 二次开签须 dedup 到同一面板");

    // ---- 注入前: 空命中 (spec scenario: Search before injection shows
    // nothing; 镜像未推过 → 空态行) ----
    let texts = render_texts(handle, cx);
    for expect in ["hits=0", "phase=Empty", "roots=(none)", "diagnostics=0"] {
        assert!(
            texts.iter().any(|t| t.contains(expect)),
            "注入前须含 {expect:?}\n实际 texts={texts:?}"
        );
    }

    // ---- 注入 ask 经 service_layer (spec: submission replaces; 用户操作
    // 一律 ask) → 服务后台索引 → 推送落镜像 ----
    app.update(cx, |app, _| {
        app.service_layer
            .submit_lua_set_roots(vec![dir.clone()])
            .expect("注入 ask 已受理 (lua Available)");
    });
    let snap = wait_lua_snapshot(cx, &app, |s| s.status.phase == IndexPhase::Idle, "Idle");
    assert_eq!(snap.status.file_count, 2, "两文件计入: {snap:?}");
    assert!(snap.status.elapsed_ms.is_some(), "elapsed 落定: {snap:?}");
    assert!(!snap.diagnostics.is_empty(), "镜像携带诊断 (带内下传)");
    assert!(
        snap.diagnostics[0].file.ends_with("broken.lua"),
        "诊断定位到坏文件: {:?}",
        snap.diagnostics[0]
    );
    let notices = app.update(cx, |app, _| app.service_layer.take_notices());
    assert!(notices.is_empty(), "成功路径零噪音: {notices:?}");

    // ---- 1s tick → 视图重发空查询 → 回执落 hits 镜像 → 重渲染 ----
    let render_deadline = Instant::now() + Duration::from_secs(30);
    let texts = loop {
        cx.executor().advance_clock(Duration::from_secs(1));
        cx.run_until_parked();
        app.update(cx, |app, cx| app.poll_sessions(cx));
        let texts = render_texts(handle, cx);
        if texts.iter().any(|t| t.starts_with("on_ready fn ")) {
            break texts;
        }
        assert!(
            Instant::now() < render_deadline,
            "命中行未渲染\n实际 texts={texts:?}"
        );
        std::thread::sleep(Duration::from_millis(4));
    };

    for expect in ["files=2", "phase=Idle", "hits=", "diagnostics="] {
        assert!(
            texts.iter().any(|t| t.contains(expect)),
            "注入后须含 {expect:?}\n实际 texts={texts:?}"
        );
    }
    assert!(
        texts.iter()
            .any(|t| t.starts_with("on_ready fn ") && t.contains("client.lua:1:10")),
        "命中行 `on_ready fn <file>:1:10` 须渲染\n实际 texts={texts:?}"
    );
    assert!(
        texts.iter()
            .any(|t| t.starts_with("error ") && t.contains("broken.lua")),
        "诊断行 `error <file>…` 须渲染\n实际 texts={texts:?}"
    );

    let _ = std::fs::remove_dir_all(&dir);
}
