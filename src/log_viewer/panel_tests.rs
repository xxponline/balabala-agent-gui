//! add-core-logging tasks 4.2-4.5 无头契约。
//!
//! 场景（specs delta）：
//! - center-tabs：入口开签在 console 后、重复选中聚焦单实例、关后重开 fresh；
//! - logging viewer：level 过滤收窄显示、source 过滤隔离插件记录、
//!   过滤条渲染在场、记录级别控制改宿主权威过滤（4.5）。
//!
//! 样板复制 solution_config/panel_tests（open_app/center_tabs/render_texts/
//! close_tab_user_style）。显式导入, 不用 glob — 防 `gpui_kit::*` 把
//! `#[test]` 宏解析到 `gpui_kit::test`（同款教训）。

use std::fs;
use std::time::{SystemTime, UNIX_EPOCH};

use gpui_kit::base::dock::PanelId;
use gpui_kit::component::dock::DockPlacement;
use gpui_kit::test::TestWindowExt;
use gpui_kit::{
    AnyWindowHandle, AppContext, Bounds, Entity, Point, TestAppContext, WindowBounds,
    WindowOptions, px, size,
};

use crate::app::TerminalApp;
use crate::log_viewer::{FilterState, LOG_VIEWER_TAB_KEY, filtered};
use logging::LogEntry;

fn fresh_history_path() -> std::path::PathBuf {
    let p = std::env::temp_dir().join(format!(
        "lv-hist-{}-{}.json",
        std::process::id(),
        SystemTime::now().duration_since(UNIX_EPOCH).unwrap().as_nanos()
    ));
    let _ = fs::remove_file(&p);
    p
}

fn open_app(cx: &mut TestAppContext) -> (AnyWindowHandle, Entity<TerminalApp>) {
    cx.update(gpui_kit::init);
    let history = fresh_history_path();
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
            |window, cx| {
                cx.new(|cx| {
                    TerminalApp::new_inner(
                        window,
                        cx,
                        history.clone(),
                        crate::theme_preference::default_path(),
                        None,
                    )
                    .expect("app 启动")
                })
            },
        )
        .expect("open test window")
    });
    (handle, app)
}

/// 中心 tab 组（panels 预序, active_ix）— 签序断言观测口。
fn center_tabs(cx: &mut TestAppContext, app: &Entity<TerminalApp>) -> (Vec<PanelId>, usize) {
    cx.update(|cx| {
        let app = app.read(cx);
        let area = app.dock_area.read(cx);
        let tree = area.layout(DockPlacement::Center).expect("center 槽在场");
        let mut found = (Vec::new(), 0usize);
        tree.root().walk(&mut |node| {
            if let gpui_kit::base::dock::layout::PaneRef::Tabs { panels, active_ix } = node.kind()
                && found.0.is_empty()
            {
                found = (panels.to_vec(), active_ix);
            }
        });
        found
    })
}

fn console_id(cx: &mut TestAppContext, app: &Entity<TerminalApp>) -> PanelId {
    cx.update(|cx| PanelId::from(app.read(cx).console_surface.entity_id()))
}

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

/// 走真实入口开签（specs/center-tabs delta: its own entry point）。
fn open_viewer_in(cx: &mut TestAppContext, handle: AnyWindowHandle, app: &Entity<TerminalApp>) {
    cx.update_window(handle, |_, window, cx| {
        app.update(cx, |app, cx| app.open_log_viewer_tab(window, cx));
    })
    .expect("update window");
    cx.run_until_parked();
}

/// 模拟用户关签：不经 TerminalApp 租约直接 remove（solconfig 同款 —
/// app.update 内嵌套即 double-lease panic）。
fn close_viewer_user_style(
    cx: &mut TestAppContext,
    handle: AnyWindowHandle,
    app: &Entity<TerminalApp>,
) {
    cx.update_window(handle, |_, window, cx| {
        let (dock, panel) = {
            let a = app.read(cx);
            (
                a.dock_area.clone(),
                a.tab_entity::<crate::log_viewer::LogViewerPanel>(
                    view_model_layer::TabKind::LogViewer,
                    LOG_VIEWER_TAB_KEY,
                    cx,
                )
                .expect("查看器签在场"),
            )
        };
        dock.update(cx, |area, cx| area.remove_panel(panel, window, cx));
    })
    .expect("update window");
    cx.run_until_parked();
}

fn entry(msg: &str, level: &str, tag: &str, src: &str) -> LogEntry {
    LogEntry {
        ts: "2026-11-29T10:00:00.000+08:00".into(),
        level: level.into(),
        tag: tag.into(),
        target: tag.into(),
        src: src.into(),
        msg: msg.into(),
        file: None,
        line: None,
    }
}

// ---------- center-tabs delta ----------

#[gpui_kit::test]
fn entry_opens_after_console_and_dedups(cx: &mut TestAppContext) {
    let (handle, app) = open_app(cx);
    cx.run_until_parked();

    open_viewer_in(cx, handle, &app);
    open_viewer_in(cx, handle, &app); // 重复选中: 不开第二签

    let (tabs, active) = center_tabs(cx, &app);
    assert_eq!(tabs.len(), 2, "console + 单个 viewer 签");
    assert_eq!(tabs[0], console_id(cx, &app), "console 恒 index 0");
    assert_eq!(tabs[1], tabs[active], "新签即 active");
    assert!(
        cx.update(|cx| {
            app.read(cx)
                .tab_open(view_model_layer::TabKind::LogViewer, LOG_VIEWER_TAB_KEY, cx)
        }),
        "dedup key 已登记"
    );

    // 切回 console 后再点入口 → 选中既有签, 不新建 (spec: Re-entry selects
    // the single tab)
    let console = console_id(cx, &app);
    cx.update_window(handle, |_, window, cx| {
        app.update(cx, |app, cx| {
            app.dock_area
                .update(cx, |area, cx| area.select_panel(console, window, cx));
        });
    })
    .expect("update window");
    open_viewer_in(cx, handle, &app);
    let (tabs2, active2) = center_tabs(cx, &app);
    assert_eq!(tabs2.len(), 2, "再开不新建");
    assert_eq!(tabs2[active2], tabs[1], "选中既有 viewer 签");
}

#[gpui_kit::test]
fn close_reopens_fresh(cx: &mut TestAppContext) {
    let (handle, app) = open_app(cx);
    cx.run_until_parked();

    open_viewer_in(cx, handle, &app);
    close_viewer_user_style(cx, handle, &app);
    let (tabs, _) = center_tabs(cx, &app);
    assert_eq!(tabs.len(), 1, "关签后只剩 console");
    assert!(
        cx.update(|cx| {
            !app.read(cx)
                .tab_open(view_model_layer::TabKind::LogViewer, LOG_VIEWER_TAB_KEY, cx)
        }),
        "dedup 已摘 (spec: Closing a tab removes its entry)"
    );

    open_viewer_in(cx, handle, &app);
    let (tabs2, active2) = center_tabs(cx, &app);
    assert_eq!(tabs2.len(), 2, "同 id 可重开 fresh");
    assert_eq!(tabs2[active2], tabs2[1], "重开签激活");
}

// ---------- logging viewer delta ----------

#[test]
fn level_filter_narrows_display() {
    // spec: Level filter narrows the display — warn and above 只剩 warn/error,
    // 更低级别不再列出。
    let entries = vec![
        entry("e", "ERROR", "agent-service", "host"),
        entry("w", "WARN", "agent-service", "host"),
        entry("i", "INFO", "agent-service", "host"),
        entry("d", "DEBUG", "agent-service", "host"),
    ];
    let warn_and_up = FilterState { display_min: 4, ..Default::default() }; // severity: WARN=4
    let got = filtered(&entries, &warn_and_up);
    let msgs: Vec<&str> = got.iter().map(|e| e.msg.as_str()).collect();
    assert_eq!(msgs, vec!["e", "w"], "只剩 error/warn, 时间序保持");
    assert_eq!(filtered(&entries, &FilterState::default()).len(), 4, "0 = 全部");
}

#[test]
fn source_filter_isolates_plugin_records() {
    // spec: Source filter isolates plugin records
    let entries = vec![
        entry("h", "INFO", "kameo", "host"),
        entry("p", "DEBUG", "kameo", "plugin:example_plugin"),
    ];
    let f = FilterState { src: Some("plugin:example_plugin".into()), ..Default::default() };
    let got = filtered(&entries, &f);
    assert_eq!(got.len(), 1);
    assert_eq!(got[0].msg, "p");
    // 同 target 不同 src 消歧 (DisplayTag spec scenario 的查看器面)
    assert_eq!(got[0].tag, "kameo");
}

#[test]
fn tag_and_search_filters() {
    let entries = vec![
        entry("pi not found", "WARN", "agent-service", "host"),
        entry("all good", "INFO", "gpui-base", "host"),
    ];
    let by_tag = FilterState { tag: "agent".into(), ..Default::default() };
    assert_eq!(filtered(&entries, &by_tag).len(), 1, "tag 子串 (大小写不敏感)");
    let by_search = FilterState { search: "GOOD".into(), ..Default::default() };
    let got = filtered(&entries, &by_search);
    assert_eq!(got.len(), 1);
    assert_eq!(got[0].msg, "all good", "msg 子串大小写不敏感");
}

// ---------- task 4.5: 记录级别控制 ----------

#[gpui_kit::test]
fn record_level_control_updates_authoritative_filter(cx: &mut TestAppContext) {
    // spec: Runtime filter change affects plugin records 的机制面: 查看器
    // 控件改宿主权威过滤 (logging::set_level_filter → 闸3, 插件同路)。
    let (handle, app) = open_app(cx);
    cx.run_until_parked();
    // init 幂等: 本测试进程未 init 则落临时目录, 已 init 则复用首次
    logging::init_with(logging::InitOptions {
        dir: Some(std::env::temp_dir().join(format!("lv-rec-{}", std::process::id()))),
        spec: "info".into(),
        max_size: logging::DEFAULT_MAX_SIZE,
        keep: logging::DEFAULT_KEEP,
        console: false,
    });
    open_viewer_in(cx, handle, &app);
    let panel = cx
        .update(|cx| {
            app.read(cx).tab_entity::<crate::log_viewer::LogViewerPanel>(
                view_model_layer::TabKind::LogViewer,
                LOG_VIEWER_TAB_KEY,
                cx,
            )
        })
        .expect("查看器在场");

    cx.update(|cx| panel.update(cx, |p, cx| p.set_record_level(log::LevelFilter::Debug, cx)));
    assert_eq!(
        logging::level_filter(),
        Some(log::LevelFilter::Debug),
        "权威过滤已调 (LevelFilter Display = 大写名)"
    );

    cx.update(|cx| panel.update(cx, |p, cx| p.set_record_level(log::LevelFilter::Error, cx)));
    assert_eq!(logging::level_filter(), Some(log::LevelFilter::Error));
}

// ---------- 过滤条渲染 + 记录行 ----------

#[gpui_kit::test]
fn render_shows_filter_bar_and_records(cx: &mut TestAppContext) {
    let (handle, app) = open_app(cx);
    cx.run_until_parked();
    logging::init_with(logging::InitOptions {
        dir: Some(std::env::temp_dir().join(format!("lv-render-{}", std::process::id()))),
        spec: "trace".into(),
        max_size: logging::DEFAULT_MAX_SIZE,
        keep: logging::DEFAULT_KEEP,
        console: false,
    });
    // 开签前打一条 → 构造时 since(0) 快照收录
    log::info!(target: "log_viewer", "viewer render probe 4.2");

    open_viewer_in(cx, handle, &app);
    let texts = render_texts(handle, cx);
    let joined = texts.join("\n");
    for expect in ["记录级别", "显示级别", "全部来源", "标签", "搜索", "显示 "] {
        assert!(joined.contains(expect), "渲染应含 {expect:?}:\n{joined}");
    }
    assert!(
        joined.contains("viewer render probe 4.2"),
        "ring 记录渲染为行:\n{joined}"
    );
}

// ---------- live tail (spec: display records as they arrive) ----------

#[gpui_kit::test]
fn live_tail_appends_new_records(cx: &mut TestAppContext) {
    let (handle, app) = open_app(cx);
    cx.run_until_parked();
    logging::init_with(logging::InitOptions {
        dir: Some(std::env::temp_dir().join(format!("lv-tail-{}", std::process::id()))),
        spec: "trace".into(),
        max_size: logging::DEFAULT_MAX_SIZE,
        keep: logging::DEFAULT_KEEP,
        console: false,
    });
    open_viewer_in(cx, handle, &app);

    // 开签后新记录 → tick (轮询一拍的手动缝; 500ms 任务同路) → 渲染出现
    log::info!(target: "log_viewer", "live tail probe arrives");
    let panel = cx
        .update(|cx| {
            app.read(cx).tab_entity::<crate::log_viewer::LogViewerPanel>(
                view_model_layer::TabKind::LogViewer,
                LOG_VIEWER_TAB_KEY,
                cx,
            )
        })
        .expect("查看器在场");
    cx.update(|cx| panel.update(cx, |p, cx| p.tick(cx)));

    let texts = render_texts(handle, cx);
    assert!(
        texts.iter().any(|t| t.contains("live tail probe arrives")),
        "开签后新记录经 tick 追加并渲染: {texts:?}"
    );
}
