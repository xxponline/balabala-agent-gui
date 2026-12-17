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
    AnyWindowHandle, App, AppContext, Bounds, Entity, Point, TestAppContext, WindowBounds,
    WindowOptions, px, size,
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

// ---------------- 失败反馈读口 (change `retire-notice-merge-dialog`) ----------------
//
// 失败反馈已并入 dialog 通知框 —— 观测面两相位：
// - **队列相位**：`dialog_wake` 前台泵还没走拍（多数测试不 `advance_clock`），
//   通知框文案躺在共享效果队列里，窥视（非破坏）即读；
// - **上屏相位**：泵走拍后效果被取进 overlay 单槽，读 `DialogView::frame`。

/// 效果队列里**最新一条**通知框文案（非破坏窥视；泵未走拍时的读口）。
pub fn queued_notice(app: &TerminalApp) -> Option<String> {
    app.domains
        .dialog
        .peek_effects()
        .into_iter()
        .filter_map(|e| match e {
            dialog_subsystem::Effect::Open { spec, .. } if !spec.needs_feedback() => {
                Some(spec.message().to_string())
            }
            _ => None,
        })
        .last()
}

/// 失败反馈读口（多条相位）：屏上那条（泵已走拍）在前、队列里未被泵取走
/// 的按产生时序在后 —— 末条 = 最新一条。
pub fn notice_texts(app: &TerminalApp, cx: &App) -> Vec<String> {
    let mut out: Vec<String> = Vec::new();
    if let Some(msg) = app
        .dialog_view
        .read(cx)
        .frame()
        .filter(|f| !f.spec.needs_feedback())
        .map(|f| f.spec.message().to_string())
    {
        out.push(msg);
    }
    out.extend(
        app.domains
            .dialog
            .peek_effects()
            .into_iter()
            .filter_map(|e| match e {
                dialog_subsystem::Effect::Open { spec, .. } if !spec.needs_feedback() => {
                    Some(spec.message().to_string())
                }
                _ => None,
            }),
    );
    out
}

/// 失败反馈读口（单条 = 最新）：队列里未被泵取走的最后一条优先（比屏上
/// 的更新），否则读 overlay 单槽 —— 两种相位都能断言。
pub fn notice_text(app: &TerminalApp, cx: &App) -> Option<String> {
    notice_texts(app, cx).pop()
}

/// 等失败反馈上屏/入队：泵拍 + `poll_sessions` 冲一轮，直到**任一条**通知框
/// 文案满足 `pred`（超时 panic，带 `what`）。
pub fn wait_notice(
    cx: &mut TestAppContext,
    app: &Entity<TerminalApp>,
    pred: impl Fn(&str) -> bool,
    what: &str,
) -> String {
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(5);
    loop {
        // 推虚拟时钟跑前台泵 (overlay_tests `drive()` 同款): 效果由真实线程
        // 上的 VM 落队, 泵拍要 advance_clock 才会走。
        cx.executor()
            .advance_clock(std::time::Duration::from_millis(
                crate::app::DIALOG_WAKE_INTERVAL_MS + 5,
            ));
        cx.run_until_parked();
        app.update(cx, |app, cx| {
            app.poll_sessions(cx);
        });
        if let Some(msg) = cx
            .update(|c| notice_texts(app.read(c), c))
            .into_iter()
            .find(|m| pred(m))
        {
            return msg;
        }
        assert!(
            std::time::Instant::now() < deadline,
            "通知框未落定: {what}"
        );
        std::thread::sleep(std::time::Duration::from_millis(5));
    }
}

/// 换场清场：关掉当前呈现与排队的通知框（多场景测试里"上一条已被用户
/// 关掉"的等价）。**会连带取走效果队列** —— 只用于纯失败反馈的测试场。
pub fn dismiss_notices(cx: &mut TestAppContext, app: &Entity<TerminalApp>) {
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(5);
    loop {
        cx.executor()
            .advance_clock(std::time::Duration::from_millis(
                crate::app::DIALOG_WAKE_INTERVAL_MS + 5,
            ));
        cx.run_until_parked();
        // 取件（含开框 id）；屏上的通知框也算在场。
        let open = cx.update(|c| {
            let a = app.read(c);
            a.domains
                .dialog
                .take_effects()
                .into_iter()
                .find_map(|e| match e {
                    dialog_subsystem::Effect::Open { id, spec } if !spec.needs_feedback() => Some(id),
                    _ => None,
                })
                .or_else(|| {
                    a.dialog_view
                        .read(c)
                        .frame()
                        .filter(|f| !f.spec.needs_feedback())
                        .map(|f| f.id)
                })
        });
        match open {
            Some(id) => {
                app.update(cx, |a, _| {
                    a.domains.dialog.cancel(id);
                });
            }
            None => {
                if cx.update(|c| app.read(c).domains.dialog.pending_effects() == 0) {
                    return; // 队列与屏上都无通知框
                }
            }
        }
        assert!(
            std::time::Instant::now() < deadline,
            "通知框清场超时"
        );
        std::thread::sleep(std::time::Duration::from_millis(3));
    }
}
