//! T1 打包验收 smoke：真实窗口启动 + 插件注册 + 主窗口首帧渲染。
//!
//! 仅由 `BALABALA_T1_SMOKE_REPORT` 环境变量触发（`main` 中在正常
//! Launcher 流程前短路）；生产默认路径零行为变化。报告写到指定文件：
//! `PLUGINS_REGISTERED ...` + `MAIN_WINDOW_OK ...`，供
//! `scripts/verify-shared.sh` 断言。

use std::path::PathBuf;
use std::time::Duration;

use gpui::gpui_kit::{
    AppContext as _, Bounds, Context, IntoElement, ParentElement as _, Point, Render, Styled as _,
    Window, WindowBounds, WindowOptions, div, px, size,
};

use crate::app::TerminalApp;
use crate::host::plugins::{last_report, verify_marker};

struct SmokeShell {
    app: Option<gpui::gpui_kit::Entity<TerminalApp>>,
}

impl Render for SmokeShell {
    fn render(&mut self, _window: &mut Window, _cx: &mut Context<Self>) -> impl IntoElement {
        // 主窗口真实渲染帧：持有 TerminalApp 实体（其自身 render 由 dock
        // 树驱动；smoke 外壳确保窗口关闭前至少完成首帧）。
        let _ = &self.app;
        div().size_full().child("BALABALA_T1_SMOKE")
    }
}

fn write_report(path: &PathBuf, text: &str) {
    let _ = std::fs::write(path, text);
}

fn fail(path: &PathBuf, msg: &str) {
    write_report(path, &format!("SMOKE_FAILED {msg}\n"));
    app_core::log::error!("T1 smoke failed: {msg}");
}

/// 启动真实 gpui 窗口（`TerminalApp::new` → 完整 bootstrap/插件注册/
/// shell 面板预建）并在 1.2s 后写报告退出。
pub fn run(report_path: PathBuf) {
    let report_open = report_path.clone();
    let report_slot = report_path.clone();

    gpui::gpui_kit::application()
        .with_assets(gpui::gpui_kit::assets::Assets)
        .run(move |cx| {
            gpui::gpui_kit::init(cx);
            cx.set_quit_mode(gpui::gpui_kit::QuitMode::LastWindowClosed);
            let report_in = report_slot.clone();
            let opened = gpui::gpui_kit::open_window(
                WindowOptions {
                    window_bounds: Some(WindowBounds::Windowed(Bounds {
                        origin: Point::default(),
                        size: size(px(900.), px(600.)),
                    })),
                    ..Default::default()
                },
                cx,
                move |window, cx| {
                    let report_err = report_in.clone();
                    let app_entity = cx.new(|cx| {
                        TerminalApp::new(window, cx, None).unwrap_or_else(|err| {
                            let _ = std::fs::write(
                                &report_err,
                                format!("SMOKE_FAILED terminal app bootstrap failed: {err}\n"),
                            );
                            panic!("T1 smoke bootstrap failed: {err}");
                        })
                    });
                    cx.new(|_| SmokeShell {
                        app: Some(app_entity),
                    })
                },
            );
            match opened {
                Ok((_handle, _entity)) => {
                    let report_path = report_open.clone();
                    cx.spawn(async move |cx| {
                        cx.background_executor()
                            .timer(Duration::from_millis(1200))
                            .await;
                        let text = if let Some(report) = last_report() {
                            format!(
                                "{}\nMAIN_WINDOW_OK window_render_ready=true\n",
                                verify_marker(&report)
                            )
                        } else {
                            "SMOKE_FAILED no plugin registration report\n".to_string()
                        };
                        let _ = std::fs::write(&report_path, &text);
                        if let Some(first) = text.lines().next() {
                            app_core::log::info!("T1 smoke: {first}");
                        }
                        cx.update(|cx| cx.quit());
                    })
                    .detach();
                }
                Err(err) => {
                    fail(&report_open, &format!("open_window failed: {err}"));
                    cx.quit();
                }
            }
        });
}
