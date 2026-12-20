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

use gpui::gpui_kit::base::dock::PanelId;
use gpui::gpui_kit::component::dock::DockPlacement;
use gpui::gpui_kit::test::TestWindowExt;
use gpui::gpui_kit::{
    AnyWindowHandle, App, AppContext, Bounds, Entity, Point, TestAppContext, WindowBounds,
    WindowOptions, px, size,
};

use crate::app::TerminalApp;

/// 起完整 app (隔离全局历史/外部配置, 原 tree tests 口径)。
pub fn boot(cx: &mut TestAppContext, w: f32, h: f32) -> (AnyWindowHandle, Entity<TerminalApp>) {
    cx.update(gpui::gpui_kit::init);
    let (handle, app) = cx.update(|cx| {
        gpui::gpui_kit::open_window(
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
    cx.update(gpui::gpui_kit::init);
    let (handle, app) = cx.update(|cx| {
        gpui::gpui_kit::open_window(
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
            if let gpui::gpui_kit::base::dock::layout::PaneRef::Tabs { panels, active_ix } = node.kind()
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

// ---------------- 失败反馈读口 (change `retire-notice-merge-dialog`)
// → 双域窥视 (change `migrate-notice-to-notice-subsystem` design D6) ----------------
//
// 37 点迁 notice 后失败反馈分居两域, 但读口**签名与语义不变**("最新一条
// 失败反馈") —— 45 个调用点零改写。观测面两相位 × 两域：
// - **队列相位**：前台泵还没走拍（多数测试不 `advance_clock`），文案躺在
//   共享效果队列里，窥视（非破坏）即读；
// - **上屏相位**：泵走拍后 dialog 进 overlay 单槽（读 `DialogView::frame`）、
//   notice 进右下堆叠（读 `NoticeView::rows`）。

/// 效果队列里**最新一条**失败反馈文案（非破坏窥视；泵未走拍时的读口）。
pub fn queued_notice(app: &TerminalApp) -> Option<String> {
    queued_notices(app).pop()
}

/// 效果队列里全部失败反馈文案：dialog 非反馈条目在前、notice `Show` 条目
/// 在后（同域内按产生时序 = 队列序；跨域合并取此定序，末条 = 最新）。
fn queued_notices(app: &TerminalApp) -> Vec<String> {
    let mut out: Vec<String> = app
        .domains
        .dialog
        .peek_effects()
        .into_iter()
        .filter_map(|e| match e {
            dialog_subsystem::Effect::Open { spec, .. } if !spec.needs_feedback() => {
                Some(spec.message().to_string())
            }
            _ => None,
        })
        .collect();
    out.extend(
        app.domains
            .notice
            .peek_effects()
            .into_iter()
            .filter_map(|e| match e {
                notice_subsystem::Effect::Show { spec, .. } => Some(spec.message),
                _ => None,
            }),
    );
    out
}

/// 失败反馈读口（多条相位）：屏上那条（泵已走拍）在前、队列里未被泵取走
/// 的按产生时序在后 —— 末条 = 最新一条。dialog 与 notice 两域同拍合并。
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
        app.notice_view
            .read(cx)
            .rows()
            .iter()
            .map(|r| r.spec.message.clone()),
    );
    out.extend(queued_notices(app));
    out
}

/// 失败反馈读口（单条 = 最新）：队列里未被泵取走的最后一条优先（比屏上
/// 的更新），否则读 overlay 单槽 —— 两种相位都能断言。
pub fn notice_text(app: &TerminalApp, cx: &App) -> Option<String> {
    notice_texts(app, cx).pop()
}

/// 等失败反馈上屏/入队：两条前台泵同拍推进（`DIALOG_WAKE_INTERVAL_MS` 与
/// `NOTICE_WAKE_INTERVAL_MS` 取大者 —— 漏推任一条会让断言超时, D6）+
/// `poll_sessions` 冲一轮，直到**任一条**反馈文案满足 `pred`（超时 panic，
/// 带 `what`）。
pub fn wait_notice(
    cx: &mut TestAppContext,
    app: &Entity<TerminalApp>,
    pred: impl Fn(&str) -> bool,
    what: &str,
) -> String {
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(5);
    let step = crate::app::DIALOG_WAKE_INTERVAL_MS.max(crate::app::NOTICE_WAKE_INTERVAL_MS) + 5;
    loop {
        // 推虚拟时钟跑前台泵 (overlay_tests `drive()` 同款): 效果由真实线程
        // 上的 VM 落队, 泵拍要 advance_clock 才会走。
        cx.executor()
            .advance_clock(std::time::Duration::from_millis(step));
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

/// 换场清场：关掉当前呈现与排队的失败反馈（多场景测试里"上一条已被用户
/// 关掉"的等价）—— **两域都清**（D6）：dialog 走 `cancel(id)`，notice 走
/// 出槽（`notice.click` → VM discharge → `Close` 效果补位关屏）。
/// **会连带取走两边效果队列** —— 只用于纯失败反馈的测试场。
pub fn dismiss_notices(cx: &mut TestAppContext, app: &Entity<TerminalApp>) {
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(5);
    let step = crate::app::DIALOG_WAKE_INTERVAL_MS.max(crate::app::NOTICE_WAKE_INTERVAL_MS) + 5;
    // 上一轮点过名 → 这轮先不退（`click` 是异步 tell，VM 可能还没落 `Close`）。
    let mut clicked_last_round = false;
    loop {
        cx.executor()
            .advance_clock(std::time::Duration::from_millis(step));
        cx.run_until_parked();
        // dialog 侧: 取件（含开框 id）；屏上的通知框也算在场。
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
        // notice 侧: 取件（Show = 泵未走拍的待上屏 → 点名出槽; Close = 已出
        // 槽但取走了, 自己补关屏）；屏上行同样点名出槽。
        let (notice_clicks, notice_closes) = cx.update(|c| {
            let a = app.read(c);
            let mut clicks: Vec<notice_subsystem::NoticeId> = Vec::new();
            let mut closes: Vec<notice_subsystem::NoticeId> = Vec::new();
            for e in a.domains.notice.take_effects() {
                match e {
                    notice_subsystem::Effect::Show { id, .. } => clicks.push(id),
                    notice_subsystem::Effect::Close { id } => closes.push(id),
                }
            }
            clicks.extend(a.notice_view.read(c).rows().iter().map(|r| r.id));
            (clicks, closes)
        });
        let clicked_now = !notice_clicks.is_empty();
        for id in notice_closes {
            app.update(cx, |a, cx| {
                let _ = a.notice_view.update(cx, |v, cx| v.close(id, cx));
            });
        }
        for id in notice_clicks {
            app.update(cx, |a, _| {
                a.domains.notice.click(id);
            });
        }
        match open {
            Some(id) => {
                app.update(cx, |a, _| {
                    a.domains.dialog.cancel(id);
                });
            }
            None => {
                let clean = cx.update(|c| {
                    let a = app.read(c);
                    a.domains.dialog.pending_effects() == 0
                        && a.domains.notice.pending_effects() == 0
                        && a.notice_view.read(c).is_empty()
                });
                if clean && !clicked_last_round && !clicked_now {
                    return; // 两域队列与屏上都无失败反馈
                }
                clicked_last_round = clicked_now;
            }
        }
        assert!(
            std::time::Instant::now() < deadline,
            "失败反馈清场超时"
        );
        std::thread::sleep(std::time::Duration::from_millis(3));
    }
}
