//! 共享测试样板 (task 4.2): open_app / 窗口泵 / 中心槽观测的唯一源。
//!
//! 前科: 九份 `open_app` 本地副本 (尺寸/复位/历史缝各有微差), debug 群与
//! center 群各抄一份 `center_tabs/console_id/render` —— 装配面一改九处
//! (app-menu-bar 换底、embed 容器化都踩过)。本 kit 收口: 各测试文件的
//! 本地同名函数只留**一行委托**, 调用点零改。
//!
//! 行为差异保留在具名变体里, 不再靠复制漂移:
//! - [`open_app`]: 空态钉 (1000×600 + 构造后清 workspace —— 多数签测试
//!   的"无工作区起点"口径);
//! - [`open_app_sized`]: 只定尺寸不复位 (missives 1100×700 原口径)。

#![cfg(test)]

use gpui_kit::base::dock::PanelId;
use gpui_kit::component::dock::DockPlacement;
use gpui_kit::test::TestWindowExt;
use gpui_kit::{
    AnyWindowHandle, AppContext, Bounds, Entity, Point, TestAppContext, WindowBounds, WindowOptions,
    px, size,
};

use crate::app::TerminalApp;

/// 起完整 app (隔离全局历史/外部配置, 原 tree tests 口径)。
pub fn boot(cx: &mut TestAppContext, w: f32, h: f32) -> (AnyWindowHandle, Entity<TerminalApp>) {
    cx.update(gpui_kit::init);
    let (handle, app) = cx.update(|cx| {
        gpui_kit::open_window(
            WindowOptions {
                window_bounds: Some(WindowBounds::Windowed(Bounds {
                    origin: Point::default(),
                    size: size(px(w), px(h)),
                })),
                ..Default::default()
            },
            cx,
            |window, cx| cx.new(|cx| TerminalApp::new(window, cx, None).expect("app 启动")),
        )
        .expect("open test window")
    });
    (handle, app)
}

/// 空态钉标准口: 1000×600 + 构造后清 workspace (签行为测试群原口径)。
pub fn open_app(cx: &mut TestAppContext) -> (AnyWindowHandle, Entity<TerminalApp>) {
    let (handle, app) = boot(cx, 1000., 600.);
    app.update(cx, |app, _| {
        app.domains.workspace.set_workspace_for_test(None);
    });
    (handle, app)
}

/// hermetic 历史钉 (log_viewer 原口径: new_inner 显式注入历史路径)。
pub fn boot_history(
    cx: &mut TestAppContext,
    history: std::path::PathBuf,
) -> (AnyWindowHandle, Entity<TerminalApp>) {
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
            move |window, cx| {
                cx.new(|cx| {
                    TerminalApp::new_inner(
                        window,
                        cx,
                        history.clone(),
                        crate::host::theme_preference::default_path(),
                        crate::host::settings_file::default_path(),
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

/// 指定尺寸、不清 workspace (missives 1100×700 原口径)。
pub fn open_app_sized(
    cx: &mut TestAppContext,
    w: f32,
    h: f32,
) -> (AnyWindowHandle, Entity<TerminalApp>) {
    boot(cx, w, h)
}

/// 中心 tab 组 (panels 预序, active_ix) —— 签序断言的观测口。
#[allow(dead_code)] // 消费方随 workspace-kameo-migration 测试换代
pub fn center_tabs(
    cx: &mut TestAppContext,
    app: &Entity<TerminalApp>,
) -> (Vec<PanelId>, usize) {
    cx.update(|cx| {
        let app = app.read(cx);
        let area = app.dock_area.read(cx);
        let tree = area.layout(DockPlacement::Center).expect("center 槽在场");
        let mut found = (Vec::new(), 0usize);
        tree.root().walk(&mut |node| {
            if let gpui_kit::base::dock::layout::PaneRef::Tabs { panels, active_ix } = node.kind()
            {
                if found.0.is_empty() {
                    found = (panels.to_vec(), active_ix);
                }
            }
        });
        found
    })
}

/// console 面板 id (换底后 = 容器, task 2.4 口径随现场)。
#[allow(dead_code)] // 消费方随 workspace-kameo-migration 测试换代
pub fn console_id(cx: &mut TestAppContext, app: &Entity<TerminalApp>) -> PanelId {
    cx.update(|cx| PanelId::from(app.read(cx).console_surface.entity_id()))
}

/// 渲染一帧 (defer flush + 新签落屏的泵帧口径)。
pub fn render(handle: AnyWindowHandle, cx: &mut TestAppContext) {
    cx.update_window(handle, |_, window, cx| {
        window.render_frame(cx);
    })
    .expect("update window");
    cx.run_until_parked();
}
