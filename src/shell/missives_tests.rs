//! 右槽书信面板的 **bin 侧集成测试**（change add-missive-service 4.4/5.1/5.2/5.3）：
//! 它驱动 `TerminalApp::new` / 菜单入口 / 真实书信服务，crate 依赖不了 ⇒
//! 留在 `src/` 测「crate 的面板/视图在真实 app 里」。
//!
//! - 5.2：右槽 = 两张签（asset-overview + missive-view），启动时资产签 active；
//! - 5.1 spike 结论（代码实证 + 本组断言）：`render_tab_bar` 在可见面板数
//!   ≥2 时无条件走 `render_tabs`，与 `title_bar=false` 无关 —— 两面板各自
//!   自带 chrome，tab bar 仍渲染并显示各自 `title()`；
//! - 4.4：镜像里出现书信后，面板行在真实 app 里可见；
//! - 5.3：View 菜单入口关坞后重开 + 选签，不产生重复签。

use std::time::{Duration, Instant};

use gpui_kit::base::dock::PanelId;
use gpui_kit::base::dock::layout::PaneRef;
use gpui_kit::component::dock::DockPlacement;
use gpui_kit::test::TestWindowExt;
use gpui_kit::{
    AnyWindowHandle, AppContext, Bounds, Entity, Point, TestAppContext, WindowBounds,
    WindowOptions, px, size,
};
use service_manager::ServiceState;

use crate::app::TerminalApp;
use crate::workspace::Workspace;

fn open_app(cx: &mut TestAppContext) -> (AnyWindowHandle, Entity<TerminalApp>) {
    cx.update(gpui_kit::init);
    cx.update(|cx| {
        gpui_kit::open_window(
            WindowOptions {
                window_bounds: Some(WindowBounds::Windowed(Bounds {
                    origin: Point::default(),
                    size: size(px(1100.), px(700.)),
                })),
                ..Default::default()
            },
            cx,
            |window, cx| cx.new(|cx| TerminalApp::new(window, cx, None).expect("app 启动")),
        )
        .expect("open test window")
    })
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

fn wait_until(mut cond: impl FnMut() -> bool, timeout: Duration) -> bool {
    let deadline = Instant::now() + timeout;
    loop {
        if cond() {
            return true;
        }
        if Instant::now() >= deadline {
            return false;
        }
        std::thread::sleep(Duration::from_millis(10));
    }
}

fn temp_ws(tag: &str) -> std::path::PathBuf {
    let dir = std::env::temp_dir().join(format!(
        "missives-app-{tag}-{}-{}",
        std::process::id(),
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|d| d.as_millis())
            .unwrap_or(0)
    ));
    std::fs::create_dir_all(&dir).expect("temp workspace");
    dir
}

/// 右槽两签 + 启动时资产签 active（dock-layout MODIFIED 场景）。
#[gpui_kit::test]
fn right_dock_hosts_asset_and_missive_tabs_with_asset_active(cx: &mut TestAppContext) {
    let (handle, app) = open_app(cx);
    render_texts(handle, cx);
    let (panels, active, asset_id, missive_id, open) = cx.update(|cx| {
        let app = app.read(cx);
        let area = app.dock_area.read(cx);
        let tree = area.layout(DockPlacement::Right).expect("right dock tree");
        let panels: Vec<PanelId> = tree.panels().collect();
        let mut active = None;
        tree.root().walk(&mut |node| {
            if active.is_none()
                && let PaneRef::Tabs { panels, active_ix } = node.kind()
            {
                active = panels.get(active_ix).copied();
            }
        });
        (
            panels,
            active,
            PanelId::from(app.asset_overview.entity_id()),
            PanelId::from(app.missives_panel.entity_id()),
            area.is_dock_open(DockPlacement::Right),
        )
    });
    let texts = render_texts(handle, cx);
    assert!(
        texts.iter().any(|t| t == "文件树"),
        "资产签有名字: {texts:?}"
    );
    assert!(texts.iter().any(|t| t == "书信"), "书信签有名字: {texts:?}");
    assert!(
        !texts.iter().any(|t| t.contains("Unnamed")),
        "两张签都不得回落到默认的 Unnamed: {texts:?}"
    );
    assert!(open, "右槽启动即可见");
    assert_eq!(panels.len(), 2, "右槽恰好两张签: {panels:?}");
    assert!(panels.contains(&asset_id), "资产签在场");
    assert!(panels.contains(&missive_id), "书信签在场");
    assert_eq!(active, Some(asset_id), "启动时资产签 active");
}

/// 4.4: 真实服务写下书信 → 镜像更新 → 面板行在真实 app 里渲染。
#[gpui_kit::test]
fn missive_panel_renders_a_missive_from_the_service_mirror(cx: &mut TestAppContext) {
    use missive_service::contract::{Actor, ActorType, CreateReq, KIND_CREATE};
    use service_manager::Payload;

    let (handle, app) = open_app(cx);
    let dir = temp_ws("mirror");

    // 等工作区绑定落地（服务开库在阻塞池内，给足时间再发写）。
    let bound = wait_until(
        || {
            cx.update(|cx| {
                app.update(cx, |app, cx| {
                    app.poll_sessions(cx);
                    app.service_layer.states.get(&app.service_layer.missive_id)
                        == Some(&ServiceState::Available)
                })
            })
        },
        Duration::from_secs(5),
    );
    assert!(bound, "missives 服务应可用");
    // 走 app 的工作区同步单点（poll_sessions → sync_missive_workspace）。
    cx.update(|cx| {
        app.update(cx, |app, _| {
            app.service_layer.workspace.workspace = Some(Workspace::new(dir.clone()));
        })
    });
    let _ = wait_until(
        || {
            cx.update(|cx| app.update(cx, |app, cx| app.poll_sessions(cx)));
            false
        },
        Duration::from_millis(300),
    );

    cx.update(|cx| {
        app.update(cx, |app, _| {
            app.service_layer
                .submit_missive_op(
                    KIND_CREATE,
                    Payload::new(CreateReq {
                        title: "mirror visible".into(),
                        content: "c".into(),
                        from: Actor {
                            kind: ActorType::Agent,
                            id: "agent-1".into(),
                        },
                        to: Actor {
                            kind: ActorType::User,
                            id: "operator".into(),
                        },
                        solution: None,
                        project: None,
                        prev: None,
                    }),
                )
                .expect("create submit")
        })
    });

    let seen = wait_until(
        || {
            cx.update(|cx| {
                app.update(cx, |app, cx| {
                    app.poll_sessions(cx);
                    app.service_layer
                        .missive_view()
                        .is_some_and(|v| v.missives.iter().any(|t| t.title == "mirror visible"))
                })
            })
        },
        Duration::from_secs(5),
    );
    assert!(seen, "镜像应收到新书信");

    // 选书信签并渲染（面板行读镜像）。
    cx.update_window(handle, |_, window, cx| {
        app.update(cx, |app, cx| app.show_missives_panel(window, cx));
    })
    .expect("select missives tab");
    let texts = render_texts(handle, cx);
    assert!(
        texts.iter().any(|t| t == "mirror visible"),
        "面板行在真实 app 中渲染: {texts:?}"
    );
    let _ = std::fs::remove_dir_all(&dir);
}

/// 5.3: View > Missives 在关坞后重开右槽并选书信签；再来一次不重复建签。
#[gpui_kit::test]
fn view_menu_entry_reopens_and_focuses_without_duplicating(cx: &mut TestAppContext) {
    let (handle, app) = open_app(cx);
    let missive_id = cx.update(|cx| PanelId::from(app.read(cx).missives_panel.entity_id()));

    // 关坞（× 走 close_right_dock）。
    cx.update_window(handle, |_, window, cx| {
        app.update(cx, |app, cx| app.close_right_dock(window, cx));
    })
    .expect("close dock");
    let closed = cx.update(|cx| {
        !app.read(cx)
            .dock_area
            .read(cx)
            .is_dock_open(DockPlacement::Right)
    });
    assert!(closed, "关坞生效");

    // View > Missives → 重开 + 选签。
    cx.update_window(handle, |_, window, cx| {
        app.update(cx, |app, cx| app.show_missives_panel(window, cx));
    })
    .expect("show missives");
    let (open, panels, active) = cx.update(|cx| {
        let app = app.read(cx);
        let area = app.dock_area.read(cx);
        let tree = area.layout(DockPlacement::Right).expect("right dock tree");
        let panels: Vec<PanelId> = tree.panels().collect();
        let mut active = None;
        tree.root().walk(&mut |node| {
            if active.is_none()
                && let PaneRef::Tabs { panels, active_ix } = node.kind()
            {
                active = panels.get(active_ix).copied();
            }
        });
        (area.is_dock_open(DockPlacement::Right), panels, active)
    });
    assert!(open, "View > Missives 重开右槽");
    assert_eq!(panels.len(), 2, "不产生重复签/第二 tab group");
    assert_eq!(active, Some(missive_id), "书信签被选中");

    // 已开状态下再选一次 → 仍然两签、仍然书信 active。
    cx.update_window(handle, |_, window, cx| {
        app.update(cx, |app, cx| app.show_missives_panel(window, cx));
    })
    .expect("show missives again");
    let panels = cx.update(|cx| {
        app.read(cx)
            .dock_area
            .read(cx)
            .layout(DockPlacement::Right)
            .expect("tree")
            .panels()
            .count()
    });
    assert_eq!(panels, 2, "选签不复制");
}

/// 5.3: View > Assets 相应对称（重开 + 资产签）。
#[gpui_kit::test]
fn view_menu_assets_entry_reopens_with_asset_tab(cx: &mut TestAppContext) {
    let (handle, app) = open_app(cx);
    let asset_id = cx.update(|cx| PanelId::from(app.read(cx).asset_overview.entity_id()));
    cx.update_window(handle, |_, window, cx| {
        app.update(cx, |app, cx| app.close_right_dock(window, cx));
    })
    .expect("close");
    cx.update_window(handle, |_, window, cx| {
        app.update(cx, |app, cx| app.show_assets_panel(window, cx));
    })
    .expect("show assets");
    let (open, active) = cx.update(|cx| {
        let app = app.read(cx);
        let area = app.dock_area.read(cx);
        let tree = area.layout(DockPlacement::Right).expect("tree");
        let mut active = None;
        tree.root().walk(&mut |node| {
            if active.is_none()
                && let PaneRef::Tabs { panels, active_ix } = node.kind()
            {
                active = panels.get(active_ix).copied();
            }
        });
        (area.is_dock_open(DockPlacement::Right), active)
    });
    assert!(open, "重开右槽");
    assert_eq!(active, Some(asset_id), "资产签 active");
}
