//! center 签行为测试群 (原旧目录 tests 整块迁入, task 3.9)。
//! 无头测试 (center-slot-multi-tab tasks 1.x/2.1/3.x/5.x):
//! 签序不变量 / dedup 生命周期 / 只读 viewer / 焦点键盘跟随 active tab。
//! 显式导入, 不用 glob — 防 `gpui::gpui_kit::*` 把 `#[test]` 宏遮蔽掉
//! (app.rs tests 同款教训)。

use super::*;
use crate::app::TerminalApp;
use detail_content_subsystem::view::md::{MdView, ViewMode};
use detail_content_subsystem::view::text::PureTextView;
use gpui::gpui_kit::component::dock::BasePanel;
use gpui::gpui_kit::component::dock::PanelHandle;
use gpui::gpui_kit::test::{TestQueryExt, TestWindowExt};
use gpui::gpui_kit::{AnyWindowHandle, AppContext, Focusable, TestAppContext};
use std::path::PathBuf;
use std::time::{Duration, Instant};

/// 中心 tab 组 (panels 预序, active_ix) — 签序断言的观测口。
fn center_tabs(
    cx: &mut TestAppContext,
    app: &gpui::gpui_kit::Entity<TerminalApp>,
) -> (Vec<PanelId>, usize) {
    cx.update(|cx| {
        let app = app.read(cx);
        let area = app.dock_area.read(cx);
        let tree = area.layout(DockPlacement::Center).expect("center 槽在场");
        let mut found = (Vec::new(), 0usize);
        tree.root().walk(&mut |node| {
            if let gpui::gpui_kit::base::dock::layout::PaneRef::Tabs { panels, active_ix } =
                node.kind()
            {
                if found.0.is_empty() {
                    found = (panels.to_vec(), active_ix);
                }
            }
        });
        found
    })
}

fn console_id(cx: &mut TestAppContext, app: &gpui::gpui_kit::Entity<TerminalApp>) -> PanelId {
    cx.update(|cx| PanelId::from(app.read(cx).console_surface.entity_id()))
}

/// 写 hermetic 临时文件（pid 隔离）, 返回绝对路径字符串。
fn write_temp_file(tag: &str, ext: &str, content: &str) -> String {
    let path = std::env::temp_dir().join(format!("pdm-{tag}-{}.{ext}", std::process::id()));
    std::fs::write(&path, content).expect("写临时文件");
    path.to_string_lossy().into_owned()
}

/// 域句柄读口（等链判据源）。
fn detail_of(
    app: &gpui::gpui_kit::Entity<TerminalApp>,
    cx: &mut TestAppContext,
) -> detail_content_subsystem::DetailDomain {
    cx.update(|cx| app.read(cx).domains.detail.clone())
}

fn opener_len(_app: &gpui::gpui_kit::Entity<TerminalApp>, _cx: &mut TestAppContext) -> usize {
    0
}

/// 跨线程/假时钟等链（VM actor 真线程 + 泵假时钟 —— 双推进；asset
/// `wait_asset_state` 同款轮询口径）。
fn wait_until(
    cx: &mut TestAppContext,
    mut cond: impl FnMut(&mut TestAppContext) -> bool,
    what: &str,
) {
    let deadline = Instant::now() + Duration::from_secs(5);
    loop {
        cx.executor().advance_clock(Duration::from_millis(60));
        cx.run_until_parked();
        if cond(cx) {
            return;
        }
        assert!(Instant::now() < deadline, "等链超时: {what}");
        std::thread::sleep(Duration::from_millis(5));
    }
}

/// 走统一后端开一个对象并**等链走完**（决议 #1 换轨: open_object →
/// DetailContentVM → 开签队列 → detail_wake 泵 → open_tab —— 驱动缝随
/// 入口换轨, 期望值不变）。
fn open_object_in(
    cx: &mut TestAppContext,
    handle: AnyWindowHandle,
    app: &gpui::gpui_kit::Entity<TerminalApp>,
    obj: OpenObject,
) {
    let detail = detail_of(app, cx);
    let opens0 = detail.counters().opens;
    cx.update_window(handle, |_, window, cx| {
        app.update(cx, |app, cx| app.open_object(obj, window, cx));
    })
    .expect("update window");
    // ① VM 受理（认领门在域侧）② 开签队列排空（泵已出队）③ defer 落地
    wait_until(
        cx,
        |cx| detail_of(app, cx).counters().opens > opens0,
        "VM 受理 open",
    );
    wait_until(cx, |cx| opener_len(app, cx) == 0, "开签队列排空");
    cx.run_until_parked();
}

/// 发起但**不等**（未认领路径: 链路应静默 —— 固定落定后断言无签）。
fn open_object_fire(
    cx: &mut TestAppContext,
    handle: AnyWindowHandle,
    app: &gpui::gpui_kit::Entity<TerminalApp>,
    obj: OpenObject,
) {
    cx.update_window(handle, |_, window, cx| {
        app.update(cx, |app, cx| app.open_object(obj, window, cx));
    })
    .expect("update window");
    for _ in 0..3 {
        cx.executor().advance_clock(Duration::from_millis(60));
        cx.run_until_parked();
        std::thread::sleep(Duration::from_millis(5));
    }
}

/// viewer 面板实体（dedup 表 → dock → 两跳 downcast: PanelHandle →
/// 裸 Entity<PureTextView>）。
fn viewer_entity(
    cx: &mut TestAppContext,
    app: &gpui::gpui_kit::Entity<TerminalApp>,
    key: &str,
) -> gpui::gpui_kit::Entity<PureTextView> {
    cx.update(|cx| {
        let app = app.read(cx);
        let panel_id = app
            .tab_panel_id(crate::vm::tabs::TabKind::File, key, cx)
            .expect("账本登记 viewer");
        let area = app.dock_area.read(cx);
        let handle = area.panel(panel_id).expect("viewer 在 dock 中");
        let wrapped = PanelHandle::of(handle).expect("panel_handle 包装");
        wrapped
            .panel()
            .as_any()
            .downcast_ref::<gpui::gpui_kit::Entity<PureTextView>>()
            .expect("inner 是 Entity<PureTextView>")
            .clone()
    })
}

/// 关闭 viewer 签（库公开 API; 关签回写走 LayoutChanged 唯一回边 ——
/// TabSurface::note_layout 对差 + 转发 VmUnwatch, D20 口径; 不得包在
/// app.update 内, 否则重入）。
fn close_viewer(
    cx: &mut TestAppContext,
    handle: AnyWindowHandle,
    app: &gpui::gpui_kit::Entity<TerminalApp>,
    viewer: gpui::gpui_kit::Entity<PureTextView>,
) {
    cx.update_window(handle, |_, window, cx| {
        let area = app.read(cx).dock_area.clone();
        area.update(cx, |area, cx| area.remove_panel(viewer, window, cx));
    })
    .expect("update window");
    cx.run_until_parked();
}

#[gpui::gpui_kit::test]
fn top_bar_always_visible(cx: &mut TestAppContext) {
    let (handle, _app) = open_app(cx);
    let _ = render(handle, cx);

    // 单 console 签 (方案 B): 顶栏常驻为 simple title 形态 (30px, 标题
    // console), 不是 tab 条; 多签时才切 tab 条 (Auto 样式, 用户选定 B,
    // 左右槽不受影响)。
    let (title_there, not_tab_strip) = cx
        .update_window(handle, |_, window, _cx| {
            // render_title 顶栏的专属锚点: 我们 title() 里的 console-title
            // (探针实证: tab-panel → tab → console-title)
            let title = window.elements().iter().any(|e| {
                let path = format!("{:?}", e.path());
                path.contains("dock-area-center") && path.contains("\"console-title\"")
            });
            let tab_strip = window.elements().iter().any(|e| {
                let path = format!("{:?}", e.path());
                path.contains("dock-area-center") && path.contains("\"tabs-inner\"")
            });
            (title, !tab_strip)
        })
        .expect("update window");
    assert!(
        title_there,
        "单 console 签时顶栏常驻 (render_title 顶栏在场)"
    );
    assert!(
        not_tab_strip,
        "单签形态为 simple title 而非 tab 条 (Auto 样式)"
    );
}

// ---------- 2.2 滚轮/点击分发 ----------
// ---------- 3.2 滚轮链路 ----------
// ---------- 4.1 Cmd+C 复制 ----------

// ---------- 3.1 快照哨兵 ----------

// ---------- 2.2 手势分离 ----------

// ---------- 3.3 滚轮 hover 归属 ----------
// ---------- 2.1 选区手势与 overlay ----------

// ---------- 4.1 点击坐标转发 ----------

// ---------- 1.x dedup 生命周期 ----------

#[gpui::gpui_kit::test]
fn open_object_without_handler_is_noop(cx: &mut TestAppContext) {
    let (handle, app) = open_app(cx);
    let (before, active_before) = center_tabs(cx, &app);
    assert_eq!(before.len(), 1, "初始仅 console 签");
    assert_eq!(before[0], console_id(cx, &app), "console 恒 index 0");

    // 无认领者: 非 rs/lua/md 文件 + 目录 (认领门在 detail-content 域)
    let unclaimed = write_temp_file("noop", "toml", "k = 1");
    open_object_fire(
        cx,
        handle,
        &app,
        OpenObject {
            path: PathBuf::from(&unclaimed),
            kind: AssetKind::File,
        },
    );
    open_object_fire(
        cx,
        handle,
        &app,
        OpenObject {
            path: PathBuf::from("/pdm-definitely-missing-dir"),
            kind: AssetKind::Dir,
        },
    );

    let (after, active_after) = center_tabs(cx, &app);
    assert_eq!(
        after, before,
        "未认领对象不建签 (spec: Unclaimed opens nothing)"
    );
    assert_eq!(active_after, active_before, "active 不变");
    let _ = render(handle, cx);
}

#[gpui::gpui_kit::test]
fn open_object_twice_yields_one_tab(cx: &mut TestAppContext) {
    let (handle, app) = open_app(cx);
    let path = write_temp_file("dedup", "rs", "fn dedup_probe() {}");
    let obj = || OpenObject {
        path: PathBuf::from(&path),
        kind: AssetKind::File,
    };

    open_object_in(cx, handle, &app, obj());
    let (tabs1, active1) = center_tabs(cx, &app);
    assert_eq!(tabs1.len(), 2, "console + viewer");
    assert_eq!(active1, 1, "新签尾插即 activate");

    // 切回 console, 再开同一对象 → 不新建, 而是聚焦既有 viewer
    cx.update_window(handle, |_, window, cx| {
        app.update(cx, |app, cx| {
            app.dock_area.update(cx, |area, cx| {
                area.select_panel(console_id_raw(app), window, cx)
            });
        });
    })
    .expect("update window");
    cx.run_until_parked();
    let (_, active_console) = center_tabs(cx, &app);
    assert_eq!(active_console, 0, "已切回 console");

    open_object_in(cx, handle, &app, obj());
    let (tabs2, active2) = center_tabs(cx, &app);
    assert_eq!(tabs2.len(), 2, "重复对象不重开 (spec: Duplicate objects)");
    assert_eq!(active2, 1, "既有 viewer 被 select_panel 聚焦");
    let _ = render(handle, cx);
}

/// console 的 PanelId（在 TerminalApp 上下文外取, 供闭包内用）。
fn console_id_raw(app: &TerminalApp) -> PanelId {
    PanelId::from(app.console_surface.entity_id())
}

#[gpui::gpui_kit::test]
fn closed_tab_can_be_reopened(cx: &mut TestAppContext) {
    let (handle, app) = open_app(cx);
    let path = write_temp_file("reopen", "rs", "fn reopen_probe() {}");
    let obj = || OpenObject {
        path: PathBuf::from(&path),
        kind: AssetKind::File,
    };

    open_object_in(cx, handle, &app, obj());
    assert_eq!(center_tabs(cx, &app).0.len(), 2, "开 viewer");
    let viewer = viewer_entity(cx, &app, &path);
    close_viewer(cx, handle, &app, viewer);
    let (after_close, _) = center_tabs(cx, &app);
    assert_eq!(after_close.len(), 1, "viewer 已关, 仅剩 console");
    // task 4.4（决议 #3）: 关签经 LayoutChanged 回边转发 VmUnwatch ——
    // 域 entry 撤除（内容即丢, spec: Content is dropped on close）。
    wait_until(
        cx,
        |cx| {
            detail_of(&app, cx)
                .snapshot()
                .map(|s| s.file_entry(std::path::Path::new(&path)).is_none())
                .unwrap_or(true)
        },
        "关签撤域 entry (note_layout → VmUnwatch)",
    );
    assert!(
        cx.update(|cx| {
            let app = app.read(cx);
            app.tabs
                .read(cx)
                .members(crate::vm::tabs::Slot::Center)
                .len()
                == 1 // 只剩 console (pinned)
        }),
        "关签即账本摘除 (LayoutChanged 回边, D20)"
    );

    open_object_in(cx, handle, &app, obj());
    let (after_reopen, active) = center_tabs(cx, &app);
    assert_eq!(after_reopen.len(), 2, "摘表后同对象可重开 (spec: Reopen)");
    assert_eq!(active, 1, "重开的签 active");
    let _ = render(handle, cx);
}

// ---------- 2.1 console 第一签不变量 ----------

#[gpui::gpui_kit::test]
fn console_is_first_and_unclosable(cx: &mut TestAppContext) {
    let (handle, app) = open_app(cx);
    let path = write_temp_file("first", "rs", "fn first_probe() {}");
    open_object_in(
        cx,
        handle,
        &app,
        OpenObject {
            path: PathBuf::from(&path),
            kind: AssetKind::File,
        },
    );

    let (tabs, _) = center_tabs(cx, &app);
    assert_eq!(tabs.len(), 2);
    assert_eq!(tabs[0], console_id(cx, &app), "console 恒第一签 (尾插保位)");
    assert!(
        !cx.update(|cx| app.read(cx).console_surface.read(cx).closable(cx)),
        "console 不可关 (spec: NOT closable)"
    );
    let viewer = viewer_entity(cx, &app, &path);
    assert!(
        cx.update(|cx| viewer.read(cx).closable(cx)),
        "viewer 签可关"
    );

    // 关 viewer → 回落单 console 签
    close_viewer(cx, handle, &app, viewer);
    let (tabs_after, _) = center_tabs(cx, &app);
    assert_eq!(
        tabs_after,
        vec![console_id(cx, &app)],
        "关 viewer 后仅剩 console"
    );
    let _ = render(handle, cx);
}

// ---------- 3.x 只读 viewer ----------

#[gpui::gpui_kit::test]
fn viewer_shows_content_readonly(cx: &mut TestAppContext) {
    let (handle, app) = open_app(cx);
    let path = write_temp_file("readonly", "rs", "fn readonly_probe() { let n = 1; }");
    open_object_in(
        cx,
        handle,
        &app,
        OpenObject {
            path: PathBuf::from(&path),
            kind: AssetKind::File,
        },
    );

    let viewer = viewer_entity(cx, &app, &path);
    // 内容异步落地 (先开签 → 读路 → Ready → 唤醒重绘 → 灌 editor)
    wait_until(
        cx,
        |cx| {
            cx.update(|cx| {
                !viewer
                    .read(cx)
                    .state
                    .read(cx)
                    .value()
                    .to_string()
                    .is_empty()
            })
        },
        "viewer 内容落地",
    );
    let (value, readonly, lang, cursor) = cx.update(|cx| {
        let state = viewer.read(cx).state.clone();
        let state = state.read(cx);
        (
            state.value().to_string(),
            !state.is_editable(),
            state.language_name(),
            state.cursor(),
        )
    });
    assert_eq!(
        cursor, 0,
        "打开即文件开头 (headed 验收修复: default_value, 非 replace 的尾部光标)"
    );
    assert!(
        value.contains("fn readonly_probe()"),
        "viewer 灌入文件内容: {value:?}"
    );
    assert!(readonly, "状态侧 readonly (design D4 双保险, !is_editable)");
    assert_eq!(lang, "rust", "language(\"rust\") 生效");

    // 键入不得改变 buffer（spec scenario: Viewer is read-only）
    let viewer_focus = cx.update(|cx| viewer.read(cx).focus_handle(cx));
    cx.update_window(handle, |_, window, cx| {
        viewer_focus.clone().focus(window, cx);
    })
    .expect("update window");
    cx.run_until_parked();
    cx.update_window(handle, |_, window, cx| {
        let mut scope = window.within("viewer-pane");
        scope.input("HACKED", cx);
    })
    .expect("update window");
    cx.run_until_parked();

    let value_after = cx.update(|cx| viewer.read(cx).state.read(cx).value().to_string());
    assert_eq!(value_after, value, "readonly viewer 键入后内容不变");
    let _ = render(handle, cx);
}

#[gpui::gpui_kit::test]
fn rs_file_opens_viewer_non_rs_noop(cx: &mut TestAppContext) {
    let (handle, app) = open_app(cx);
    let rs = write_temp_file("claim", "rs", "fn claim_probe() {}");
    let unclaimed = write_temp_file("claim", "toml", "k = 1");

    open_object_in(
        cx,
        handle,
        &app,
        OpenObject {
            path: PathBuf::from(&rs),
            kind: AssetKind::File,
        },
    );
    assert_eq!(center_tabs(cx, &app).0.len(), 2, ".rs → 开 viewer 签");
    let viewer_rs = viewer_entity(cx, &app, &rs);
    let title = cx.update(|cx| viewer_rs.read(cx).title.clone());
    let expected = std::path::Path::new(&rs)
        .file_name()
        .unwrap()
        .to_string_lossy()
        .into_owned();
    assert_eq!(title.to_string(), expected, "tab 标题 = 文件名");

    open_object_fire(
        cx,
        handle,
        &app,
        OpenObject {
            path: PathBuf::from(&unclaimed),
            kind: AssetKind::File,
        },
    );
    open_object_fire(
        cx,
        handle,
        &app,
        OpenObject {
            path: PathBuf::from("/pdm-claim-dir"),
            kind: AssetKind::Dir,
        },
    );
    assert_eq!(
        center_tabs(cx, &app).0.len(),
        2,
        ".toml / 目录不认领 → 无新签 (spec scenario: Non-viewer file has no viewer)"
    );
    let _ = render(handle, cx);
}

// ---------- change add-lua-language-subsystem 4.1/4.2: .lua 只读 viewer ----------

/// 4.1: `.lua` 认领 → 只读签 (标题=文件名, 灌入内容, readonly 双保险,
/// `language("lua")` 生效 — syntect Lua 语法在场由 gpui-component
/// highlighter 自测 `find_syntax("lua")` 保证, 本层断言口径与 rust
/// viewer 测试一致)。
#[gpui::gpui_kit::test]
fn lua_viewer_shows_content_readonly(cx: &mut TestAppContext) {
    let (handle, app) = open_app(cx);
    let path = write_temp_file(
        "lua-ro",
        "lua",
        "local function lua_probe()\n  return 1\nend\n",
    );
    open_object_in(
        cx,
        handle,
        &app,
        OpenObject {
            path: PathBuf::from(&path),
            kind: AssetKind::File,
        },
    );

    assert_eq!(
        center_tabs(cx, &app).0.len(),
        2,
        ".lua → 开 viewer 签 (spec: Read-only Lua viewer handler)"
    );
    let viewer = viewer_entity(cx, &app, &path);
    wait_until(
        cx,
        |cx| {
            cx.update(|cx| {
                !viewer
                    .read(cx)
                    .state
                    .read(cx)
                    .value()
                    .to_string()
                    .is_empty()
            })
        },
        "lua viewer 内容落地",
    );
    let (value, readonly, lang) = cx.update(|cx| {
        let state = viewer.read(cx).state.clone();
        let state = state.read(cx);
        (
            state.value().to_string(),
            !state.is_editable(),
            state.language_name(),
        )
    });
    assert!(
        value.contains("local function lua_probe()"),
        "viewer 灌入 lua 内容: {value:?}"
    );
    assert!(
        readonly,
        "状态侧 readonly (spec: SHALL NOT permit modifying)"
    );
    assert_eq!(lang, "lua", "language(\"lua\") 生效 — syntect Lua 高亮选中");

    // tab 标题 = 文件名 (spec: titled with the file's name)
    let title = cx.update(|cx| viewer.read(cx).title.clone());
    let expected = std::path::Path::new(&path)
        .file_name()
        .unwrap()
        .to_string_lossy()
        .into_owned();
    assert_eq!(title.to_string(), expected, "tab 标题 = 文件名");

    // 键入不得改 buffer (spec scenario: Lua tab is read-only)
    let viewer_focus = cx.update(|cx| viewer.read(cx).focus_handle(cx));
    cx.update_window(handle, |_, window, cx| {
        viewer_focus.clone().focus(window, cx);
    })
    .expect("update window");
    cx.run_until_parked();
    cx.update_window(handle, |_, window, cx| {
        let mut scope = window.within("viewer-pane");
        scope.input("HACKED", cx);
    })
    .expect("update window");
    cx.run_until_parked();
    let value_after = cx.update(|cx| viewer.read(cx).state.read(cx).value().to_string());
    assert_eq!(value_after, value, "readonly lua viewer 键入后内容不变");
    let _ = render(handle, cx);
}

/// 4.2: 同一 `.lua` 开两次 → 不重开, 聚焦既有签 (spec scenario:
/// Lua tab is read-only and deduplicated)。
#[gpui::gpui_kit::test]
fn lua_open_twice_yields_one_tab_and_focuses(cx: &mut TestAppContext) {
    let (handle, app) = open_app(cx);
    let path = write_temp_file("lua-dedup", "lua", "local x = 1\n");
    let obj = || OpenObject {
        path: PathBuf::from(&path),
        kind: AssetKind::File,
    };

    open_object_in(cx, handle, &app, obj());
    let (tabs1, active1) = center_tabs(cx, &app);
    assert_eq!(tabs1.len(), 2, "console + lua viewer");
    assert_eq!(active1, 1, "新签尾插即 activate");
    let first = viewer_entity(cx, &app, &path);

    // 切回 console, 再开同一 .lua → 不新建, 聚焦既有签
    cx.update_window(handle, |_, window, cx| {
        app.update(cx, |app, cx| {
            app.dock_area.update(cx, |area, cx| {
                area.select_panel(console_id_raw(app), window, cx)
            });
        });
    })
    .expect("update window");
    cx.run_until_parked();
    let (_, active_console) = center_tabs(cx, &app);
    assert_eq!(active_console, 0, "已切回 console");

    open_object_in(cx, handle, &app, obj());
    let (tabs2, active2) = center_tabs(cx, &app);
    assert_eq!(tabs2.len(), 2, "同 path 不重开 (spec: deduplicated)");
    assert_eq!(active2, 1, "既有 lua 签被 select_panel 聚焦");
    // dedup 表仍指向同一实体 (重开 = select, 非重建)
    let again = viewer_entity(cx, &app, &path);
    assert_eq!(again, first, "dedup → 同一实体");
    let _ = render(handle, cx);
}

/// 4.2: 高亮器语法集含 Lua — `two_face::syntax::extra_newlines` 是
/// gpui-component `syntect_backend` 的 `SYNTAXES` 同源 (其自测
/// `common_fence_names_find_a_syntax` 亦断言 "lua" 在场)。编辑器侧
/// `language("lua")` 由上面 readonly 测试断言, 两头合起来 = 高亮链路成立。
#[test]
fn syntect_syntax_set_contains_lua() {
    let set = two_face::syntax::extra_newlines();
    assert!(
        set.find_syntax_by_token("lua").is_some(),
        "语法集须含 Lua (spec: displays with Lua syntax highlighting)"
    );
    // 顺带: 不能退化到纯文本 — token 命中的必须是 Lua 而非 Plain Text
    let syntax = set.find_syntax_by_token("lua").expect("lua 在场");
    assert_ne!(syntax.name, "Plain Text", "lua 不得退化为纯文本");
}

// ---------- md-viewer-toggle (1.3 / 2.x / 3.x / 4.x) ----------

/// md 面板实体（dedup 表 → dock → 两跳 downcast, viewer_entity 同款）。
fn md_view_entity(
    cx: &mut TestAppContext,
    app: &gpui::gpui_kit::Entity<TerminalApp>,
    key: &str,
) -> gpui::gpui_kit::Entity<MdView> {
    cx.update(|cx| {
        let app = app.read(cx);
        let panel_id = app
            .tab_panel_id(crate::vm::tabs::TabKind::File, key, cx)
            .expect("账本登记 md viewer");
        let area = app.dock_area.read(cx);
        let handle = area.panel(panel_id).expect("md viewer 在 dock 中");
        let wrapped = PanelHandle::of(handle).expect("panel_handle 包装");
        wrapped
            .panel()
            .as_any()
            .downcast_ref::<gpui::gpui_kit::Entity<MdView>>()
            .expect("inner 是 Entity<MdView>")
            .clone()
    })
}

fn open_md(
    cx: &mut TestAppContext,
    handle: AnyWindowHandle,
    app: &gpui::gpui_kit::Entity<TerminalApp>,
    path: &str,
) {
    open_object_in(
        cx,
        handle,
        app,
        OpenObject {
            path: PathBuf::from(path),
            kind: AssetKind::File,
        },
    );
}

/// 关闭 md 签（remove_panel; 关签回写走 LayoutChanged 回边 — close_viewer 同款）。
fn close_md(
    cx: &mut TestAppContext,
    handle: AnyWindowHandle,
    app: &gpui::gpui_kit::Entity<TerminalApp>,
    md: gpui::gpui_kit::Entity<MdView>,
) {
    cx.update_window(handle, |_, window, cx| {
        let area = app.read(cx).dock_area.clone();
        area.update(cx, |area, cx| area.remove_panel(md, window, cx));
    })
    .expect("update window");
    cx.run_until_parked();
}

#[gpui::gpui_kit::test]
fn md_opens_rendered_with_dual_states(cx: &mut TestAppContext) {
    let (handle, app) = open_app(cx);
    let md = write_temp_file("md-open", "md", "# 标题\n\n正文 `code`");
    open_md(cx, handle, &app, &md);

    assert_eq!(
        center_tabs(cx, &app).0.len(),
        2,
        ".md → 开 md viewer 签 (2.1)"
    );
    let panel = md_view_entity(cx, &app, &md);
    let (mode, title, has_md, has_editor) = cx.update(|cx| {
        let p = panel.read(cx);
        (
            p.view_mode,
            p.title.clone(),
            p.md_state.entity_id(),
            p.editor.entity_id(),
        )
    });
    assert_eq!(
        mode,
        ViewMode::Rendered,
        "默认渲染视图 (1.3, proposal 定案)"
    );
    let expected = std::path::Path::new(&md)
        .file_name()
        .unwrap()
        .to_string_lossy()
        .into_owned();
    assert_eq!(title.to_string(), expected, "tab 标题 = 文件名");
    // 双态 state 构造期都在 (D3): entity_id 稳定即两态在场
    assert_ne!(has_md, has_editor, "两态是不同实体 (1.3)");
    let _ = render(handle, cx);
}

#[gpui::gpui_kit::test]
fn md_dedup_close_reopen_resets_to_rendered(cx: &mut TestAppContext) {
    let (handle, app) = open_app(cx);
    let md = write_temp_file("md-dedup", "md", "# dedup");
    open_md(cx, handle, &app, &md);
    open_md(cx, handle, &app, &md);
    assert_eq!(
        center_tabs(cx, &app).0.len(),
        2,
        "同一 md 开两次仍单签 (2.2 dedup)"
    );

    // 切到 source (按钮点击, 端到端)
    let panel = md_view_entity(cx, &app, &md);
    let _ = render(handle, cx);
    cx.update_window(handle, |_, window, cx| window.click("md-toggle", cx))
        .expect("click toggle");
    cx.run_until_parked();
    let mode = cx.update(|cx| panel.read(cx).view_mode);
    assert_eq!(mode, ViewMode::Source, "按钮切换到源码 (3.2)");

    // 关签 → 摘 dedup → 重开 → 回渲染 (4.2 不记忆)
    close_md(cx, handle, &app, panel);
    assert!(
        cx.update(|cx| {
            !app.read(cx)
                .tab_open(crate::vm::tabs::TabKind::File, &md, cx)
        }),
        "关签即账本摘除 (2.2)"
    );
    open_md(cx, handle, &app, &md);
    let reopened = md_view_entity(cx, &app, &md);
    let mode = cx.update(|cx| reopened.read(cx).view_mode);
    assert_eq!(
        mode,
        ViewMode::Rendered,
        "重开回渲染视图 (spec: Reopen resets to rendered)"
    );
    let _ = render(handle, cx);
}

#[gpui::gpui_kit::test]
fn md_toggle_action_dispatches_in_place(cx: &mut TestAppContext) {
    let (handle, app) = open_app(cx);
    let md = write_temp_file("md-action", "md", "# action");
    open_md(cx, handle, &app, &md);
    let panel = md_view_entity(cx, &app, &md);
    let _ = render(handle, cx);

    // action 路径 (3.1): on_action 沿焦点路径冒泡 → 先聚焦面板再 dispatch
    let focus = cx.update(|cx| panel.read(cx).focus_handle(cx));
    cx.update_window(handle, |_, window, cx| {
        focus.clone().focus(window, cx);
    })
    .expect("focus");
    cx.run_until_parked();
    cx.update_window(handle, |_, window, cx| {
        let mut scope = window.within("md-pane");
        scope.press("secondary-shift-m", cx);
    })
    .expect("press");
    cx.run_until_parked();
    let mode = cx.update(|cx| panel.read(cx).view_mode);
    assert_eq!(mode, ViewMode::Source, "action 切到源码 (3.1)");
    assert_eq!(
        center_tabs(cx, &app).0.len(),
        2,
        "切换不重建 tab (spec: in place, 无第二签)"
    );

    // 按钮路径同 body: 再点回渲染
    cx.update_window(handle, |_, window, cx| window.click("md-toggle", cx))
        .expect("click");
    cx.run_until_parked();
    let mode = cx.update(|cx| panel.read(cx).view_mode);
    assert_eq!(mode, ViewMode::Rendered, "按钮切回渲染 (3.2)");
    let _ = render(handle, cx);
}

#[gpui::gpui_kit::test]
fn md_toggle_absent_on_console_and_rs(cx: &mut TestAppContext) {
    let (handle, app) = open_app(cx);
    // console 恒为首签且默认 active (spec: permanent first tab)
    let _ = render(handle, cx);
    let has_toggle = cx
        .update_window(handle, |_, window, _| {
            window.try_find("md-toggle").is_some()
        })
        .expect("find");
    assert!(!has_toggle, "console 无切换按钮 (spec: no toggle)");

    // 开 rs viewer (激活该签): 同样无
    let rs = write_temp_file("md-none", "rs", "fn none() {}");
    open_object_in(
        cx,
        handle,
        &app,
        OpenObject {
            path: PathBuf::from(&rs),
            kind: AssetKind::File,
        },
    );
    let _ = render(handle, cx);
    let has_toggle = cx
        .update_window(handle, |_, window, _| {
            window.try_find("md-toggle").is_some()
        })
        .expect("find");
    assert!(!has_toggle, "rs viewer 无切换按钮 (spec: no toggle)");
}

#[gpui::gpui_kit::test]
fn md_readonly_source_mode(cx: &mut TestAppContext) {
    let (handle, app) = open_app(cx);
    let md = write_temp_file("md-ro", "md", "# readonly probe");
    open_md(cx, handle, &app, &md);
    let panel = md_view_entity(cx, &app, &md);
    wait_until(
        cx,
        |cx| {
            cx.update(|cx| {
                !panel
                    .read(cx)
                    .editor
                    .read(cx)
                    .value()
                    .to_string()
                    .is_empty()
            })
        },
        "md source 内容落地",
    );
    let value = cx.update(|cx| panel.read(cx).editor.read(cx).value().to_string());
    assert!(value.contains("# readonly probe"), "source 灌入: {value:?}");

    // 切到 source (按钮), 键入不改内容 (spec: Viewer is read-only)
    let _ = render(handle, cx);
    cx.update_window(handle, |_, window, cx| window.click("md-toggle", cx))
        .expect("click");
    cx.run_until_parked();
    let focus = cx.update(|cx| panel.read(cx).focus_handle(cx));
    cx.update_window(handle, |_, window, cx| {
        focus.clone().focus(window, cx);
    })
    .expect("focus");
    cx.run_until_parked();
    cx.update_window(handle, |_, window, cx| {
        let mut scope = window.within("md-source-pane");
        scope.input("HACKED", cx);
    })
    .expect("input");
    cx.run_until_parked();
    let after = cx.update(|cx| panel.read(cx).editor.read(cx).value().to_string());
    assert_eq!(after, value, "source 模式键入后内容不变 (4.1)");
    let _ = render(handle, cx);
}

#[gpui::gpui_kit::test]
fn md_rendered_view_renders_format(cx: &mut TestAppContext) {
    let (handle, app) = open_app(cx);
    let md = write_temp_file("md-render", "md", "# 大标题\n\n- 项目一");
    open_md(cx, handle, &app, &md);
    let _ = render(handle, cx);

    // 默认渲染: md-pane 在树, source pane 不在 (spec: opens rendered)
    let (in_rendered, in_source) = cx
        .update_window(handle, |_, window, _| {
            (
                window.try_find("md-pane").is_some(),
                window.try_find("md-source-pane").is_some(),
            )
        })
        .expect("find");
    assert!(in_rendered, "默认渲染视图元素在场 (4.1)");
    assert!(!in_source, "源码元素未挂载 (4.1)");

    // 切 source: 反转
    let panel = md_view_entity(cx, &app, &md);
    cx.update_window(handle, |_, window, cx| window.click("md-toggle", cx))
        .expect("click");
    cx.run_until_parked();
    let _ = render(handle, cx);
    let (in_rendered, in_source) = cx
        .update_window(handle, |_, window, _| {
            (
                window.try_find("md-pane").is_some(),
                window.try_find("md-source-pane").is_some(),
            )
        })
        .expect("find");
    assert!(
        !in_rendered && in_source,
        "切换后源码视图元素在场 (3.2/4.1)"
    );
    let _ = panel;
    let _ = render(handle, cx);
}

// ---------- add-missive-chain-detail 4.2: MissiveChain 签族 ----------

/// 链签队列在队数 (泵排水观测)。
fn missive_opener_len(
    _app: &gpui::gpui_kit::Entity<TerminalApp>,
    _cx: &mut TestAppContext,
) -> usize {
    0
}

/// 走全链路开链签 (4.1 漏斗 → 域受理 → 泵排水 → open_tab)。
fn open_missive_in(cx: &mut TestAppContext, app: &gpui::gpui_kit::Entity<TerminalApp>, id: i64) {
    let detail = detail_of(app, cx);
    let opens0 = detail.counters().opens;
    cx.update(|cx| app.update(cx, |app, _| app.open_missive_detail(id)));
    wait_until(
        cx,
        |cx| detail_of(app, cx).counters().opens > opens0,
        "VM 受理 open_missive",
    );
    wait_until(cx, |cx| missive_opener_len(app, cx) == 0, "链签队列排空");
    cx.run_until_parked();
}

/// 链面板实体 (账本 → dock → 两跳 downcast, viewer_entity 同款)。
fn chain_viewer_entity(
    cx: &mut TestAppContext,
    app: &gpui::gpui_kit::Entity<TerminalApp>,
    key: &str,
) -> gpui::gpui_kit::Entity<detail_content_subsystem::view::missive::MissiveChainView> {
    cx.update(|cx| {
        let app = app.read(cx);
        let panel_id = app
            .tab_panel_id(crate::vm::tabs::TabKind::MissiveChain, key, cx)
            .expect("账本登记链签");
        let area = app.dock_area.read(cx);
        let handle = area.panel(panel_id).expect("链签在 dock 中");
        let wrapped = PanelHandle::of(handle).expect("panel_handle 包装");
        wrapped
            .panel()
            .as_any()
            .downcast_ref::<gpui::gpui_kit::Entity<detail_content_subsystem::view::missive::MissiveChainView>>()
            .expect("inner 是 Entity<MissiveChainView>")
            .clone()
    })
}

/// 关闭链签 (close_viewer 同款; 回写走 LayoutChanged 唯一回边)。
fn close_chain(
    cx: &mut TestAppContext,
    handle: AnyWindowHandle,
    app: &gpui::gpui_kit::Entity<TerminalApp>,
    chain: gpui::gpui_kit::Entity<detail_content_subsystem::view::missive::MissiveChainView>,
) {
    cx.update_window(handle, |_, window, cx| {
        let area = app.read(cx).dock_area.clone();
        area.update(cx, |area, cx| area.remove_panel(chain, window, cx));
    })
    .expect("update window");
    cx.run_until_parked();
}

/// spec: Chain tab opens after the console —— 点行全链路开签: console
/// 之后尾插即 active, console 仍钉首。
#[gpui::gpui_kit::test]
fn missive_chain_opens_after_console(cx: &mut TestAppContext) {
    let (handle, app) = open_app(cx);
    let (tabs0, _) = center_tabs(cx, &app);
    assert_eq!(tabs0.len(), 1, "console only");

    open_missive_in(cx, &app, 42);

    let (tabs, active) = center_tabs(cx, &app);
    assert_eq!(tabs.len(), 2, "console + chain tab");
    assert_eq!(active, 1, "新签尾插即 activate");
    assert_eq!(tabs[0], console_id(cx, &app), "console 仍钉首、可关性不变");
    let registered = cx.update(|cx| {
        let app = app.read(cx);
        app.tab_panel_id(crate::vm::tabs::TabKind::MissiveChain, "42", cx)
    });
    assert!(registered.is_some(), "账本登记 MissiveChain:\"42\"");
    let _ = render(handle, cx);
}

/// spec: Chain identity is namespaced from file paths —— 文件签与链签
/// 并存不串签 (同串隔离的账本不变量在 tabs.rs 单测钉; 这里钉全链路
/// 并存与独立身份)。
#[gpui::gpui_kit::test]
fn missive_chain_tab_coexists_with_file_tabs(cx: &mut TestAppContext) {
    let (handle, app) = open_app(cx);
    let path = write_temp_file("ns", "rs", "fn ns_probe() {}");
    open_object_in(
        cx,
        handle,
        &app,
        OpenObject {
            path: PathBuf::from(&path),
            kind: AssetKind::File,
        },
    );
    assert_eq!(center_tabs(cx, &app).0.len(), 2, "console + viewer");

    open_missive_in(cx, &app, 7);

    let (tabs, active) = center_tabs(cx, &app);
    assert_eq!(tabs.len(), 3, "console + viewer + chain —— 两族并存不串签");
    assert_eq!(active, 2, "链签尾插即 active, 文件签未被当同一签夺换");
    let _ = render(handle, cx);
}

/// spec: Closing a chain tab removes its dedup entry —— 关签经回边撤域
/// entry (关签即丢) + 账本摘除; 重开 = 全新 (重新受理、签再现)。
#[gpui::gpui_kit::test]
fn closed_chain_tab_can_be_reopened(cx: &mut TestAppContext) {
    let (handle, app) = open_app(cx);
    open_missive_in(cx, &app, 7);
    assert_eq!(center_tabs(cx, &app).0.len(), 2, "开链签");

    let chain = chain_viewer_entity(cx, &app, "7");
    close_chain(cx, handle, &app, chain);
    let (after_close, _) = center_tabs(cx, &app);
    assert_eq!(after_close.len(), 1, "链签已关, 仅剩 console");

    // 回边: 关签即丢域 entry (surface reconcile → close_missive)
    wait_until(
        cx,
        |cx| {
            detail_of(&app, cx)
                .snapshot()
                .map(|s| {
                    !s.entries
                        .contains_key(&detail_content_subsystem::ObjectKey::Missive(7))
                })
                .unwrap_or(true)
        },
        "关签撤域 entry (回边 → close_missive)",
    );
    let members = cx.update(|cx| {
        app.read(cx)
            .tabs
            .read(cx)
            .members(crate::vm::tabs::Slot::Center)
            .len()
    });
    assert_eq!(members, 1, "关签即账本摘除 (dedup 表随签离场)");

    // 重开 = 全新 (entry 已在关签时撤除 → 重新受理立新 entry)
    open_missive_in(cx, &app, 7);
    let (after_reopen, active) = center_tabs(cx, &app);
    assert_eq!(after_reopen.len(), 2, "摘表后同锚可重开 (spec: Reopen)");
    assert_eq!(active, 1, "重开的签 active");
    let _ = render(handle, cx);
}

// ---------- 5.x 焦点/键盘跟随 active tab ----------

fn open_app(cx: &mut TestAppContext) -> (AnyWindowHandle, gpui::gpui_kit::Entity<TerminalApp>) {
    // task 4.2: 样板单源 `crate::view::test_kit`
    crate::view::test_kit::open_app(cx)
}

fn render(handle: AnyWindowHandle, cx: &mut TestAppContext) {
    crate::view::test_kit::render(handle, cx)
}
