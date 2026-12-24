//! General 设置面板契约 (change add-global-settings task 3.2): 无效保存 →
//! 行内错误点名 + 存储值不动; 有效保存 → 落盘 + 句柄更新 + 重开可见;
//! Browse 取消 (= 测试构建门控回 None) → 字段不动。
//!
//! 样板 (settings/panel_tests + cpp view/panel_tests 同款, 本地副本 —
//! 各测试文件自带 helpers 是本仓惯例): open_app_with_settings 注入临时
//! settings 路径 (写纪律: 不碰进程共享 default_path), 经注册表开签 →
//! `SettingsPanel::inner_view` 下钻到视图实体直驱 save/browse 缝。

use std::path::PathBuf;
use std::time::{SystemTime, UNIX_EPOCH};

use gpui::gpui_kit::component::dock::PanelHandle;
use gpui::gpui_kit::test::TestWindowExt;
use gpui::gpui_kit::{
    AnyWindowHandle, AppContext, Bounds, Entity, Point, TestAppContext, WindowBounds,
    WindowOptions, px, size,
};

use super::GeneralSettingsView;
use crate::app::TerminalApp;
use crate::host::settings_file;
use crate::view::settings::panel::SettingsPanel;
use crate::vm::settings::AppSettings;

// ---------- 样板 ----------

/// 每测独享 settings 路径 (pid + 纳秒, theme_preference 同款) —— 并行不互踩,
/// 先删旧文件保证"无文件 → 默认值"前提。
fn fresh_settings_path(tag: &str) -> PathBuf {
    let p = std::env::temp_dir().join(format!(
        "settings-panel-{tag}-{}-{}.json",
        std::process::id(),
        SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap()
            .as_nanos()
    ));
    let _ = std::fs::remove_file(&p);
    p
}

/// 指向一个真实存在文件的临时路径 (保存校验要 existing file)。
fn fresh_existing_file(tag: &str) -> PathBuf {
    let p = std::env::temp_dir().join(format!(
        "settings-panel-pi-{tag}-{}-{}",
        std::process::id(),
        SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap()
            .as_nanos()
    ));
    std::fs::write(&p, "#!/bin/sh\n").expect("写桩 pi 文件");
    p
}

/// 起 app 并**注入** settings 路径 (new_inner 缝; 写纪律: 写测试不碰
/// 进程共享的 default_path)。
fn open_app_with_settings(
    cx: &mut TestAppContext,
    settings_path: PathBuf,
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
            |window, cx| {
                let settings_path = settings_path.clone();
                cx.new(move |cx| {
                    TerminalApp::new_inner(
                        window,
                        cx,
                        crate::launcher::history::default_path(),
                        crate::host::theme_preference::default_path(),
                        settings_path,
                        None,
                    )
                    .expect("new_inner 启动")
                })
            },
        )
        .expect("open test window")
    });
    (handle, app)
}

/// 面板实体 → 内层 General 视图 (SettingsPanel::inner_view 下钻)。
fn general_view(cx: &mut TestAppContext, app: &Entity<TerminalApp>) -> Entity<GeneralSettingsView> {
    cx.update(|cx| {
        let app = app.read(cx);
        let panel_id = app
            .tab_panel_id(crate::vm::tabs::TabKind::ConfigPanel, "app.general", cx)
            .expect("账本登记 General 面板");
        let area = app.dock_area.read(cx);
        let handle = area.panel(panel_id).expect("面板在 dock 中");
        let wrapped = PanelHandle::of(handle).expect("panel_handle 包装");
        let panel = wrapped
            .panel()
            .as_any()
            .downcast_ref::<Entity<SettingsPanel>>()
            .expect("inner 是 Entity<SettingsPanel>")
            .clone();
        panel
            .read(cx)
            .inner_view()
            .downcast::<GeneralSettingsView>()
            .expect("inner 是 GeneralSettingsView")
    })
}

/// 渲染一帧并取全部文本 (panel_tests 同款)。
fn render_texts(handle: AnyWindowHandle, cx: &mut TestAppContext) -> Vec<String> {
    cx.update_window(handle, |_, window, cx| {
        window.render_frame(cx);
        gpui::gpui_kit::base::test_support::texts(window)
            .iter()
            .map(|t| t.text().to_string())
            .collect()
    })
    .expect("render frame")
}

/// 设路径输入值 (set_value 需 window — update_window 缝, cpp set_dir 同款)。
fn set_path(
    handle: AnyWindowHandle,
    view: &Entity<GeneralSettingsView>,
    text: &str,
    cx: &mut TestAppContext,
) {
    let text = text.to_string();
    cx.update_window(handle, |_, window, cx| {
        view.update(cx, |view, cx| {
            let input = view.path_input.clone().expect("首帧已建路径输入");
            input.update(cx, |state, cx| state.set_value(text.as_str(), window, cx));
        });
    })
    .expect("set input");
    cx.run_until_parked();
}

/// 读路径输入当前值。
fn path_value(view: &Entity<GeneralSettingsView>, cx: &mut TestAppContext) -> String {
    cx.update(|cx| {
        view.read(cx)
            .path_input
            .clone()
            .expect("首帧已建路径输入")
            .read(cx)
            .value()
            .to_string()
    })
}

/// 点 save (走 view 缝, 不模拟命中测试 — 缝本身即契约面)。
fn click_save(view: &Entity<GeneralSettingsView>, cx: &mut TestAppContext) {
    cx.update(|cx| {
        view.update(cx, |view, cx| view.save(cx));
    });
}

// ---------- task 3.2: 保存校验 ----------

/// task 3.2: 无效保存 → 行内错误点名路径, 存储值 (句柄 + 文件) 不动
/// (spec: the panel shows an error naming the invalid path and the stored
/// setting keeps its previous value)。
#[gpui::gpui_kit::test]
fn invalid_save_shows_error_and_keeps_stored_value(cx: &mut TestAppContext) {
    let settings_path = fresh_settings_path("invalid");
    let (handle, app) = open_app_with_settings(cx, settings_path.clone());

    // 开签 → 首帧建输入
    cx.update_window(handle, |_, window, cx| {
        app.update(cx, |app, cx| {
            app.open_config_panel("app.general", window, cx)
        });
    })
    .expect("open panel");
    cx.run_until_parked();
    let _ = render_texts(handle, cx);
    let view = general_view(cx, &app);

    // 保存一个不存在的路径 → 错误行点名 + 存储值不动
    set_path(handle, &view, "/nonexistent/stale-pi-binary", cx);
    click_save(&view, cx);
    let texts = render_texts(handle, cx);
    assert!(
        texts
            .iter()
            .any(|t| t.contains("error:") && t.contains("/nonexistent/stale-pi-binary")),
        "行内错误须点名无效路径: {texts:?}"
    );

    // 存储值不动: 句柄仍默认 (空) + 文件未被创建
    let stored = cx.update(|cx| {
        app.read(cx)
            .domains
            .settings
            .read()
            .expect("settings handle poisoned")
            .pi_agent_path
            .clone()
    });
    assert_eq!(
        stored, "",
        "无效保存不得改句柄 (stored setting keeps previous value)"
    );
    assert!(
        settings_file::load_at(&settings_path) == AppSettings::default(),
        "无效保存不得落盘"
    );
}

/// task 3.2: 有效保存 → 立即落盘 + 句柄更新; 关签重开 (reload) → 输入
/// 预填已存值 (spec: A valid value SHALL be persisted immediately /
/// valid save persists and is visible after reload)。
#[gpui::gpui_kit::test]
fn valid_save_persists_and_visible_after_reload(cx: &mut TestAppContext) {
    let settings_path = fresh_settings_path("valid");
    let pi_file = fresh_existing_file("valid");
    let (handle, app) = open_app_with_settings(cx, settings_path.clone());

    cx.update_window(handle, |_, window, cx| {
        app.update(cx, |app, cx| {
            app.open_config_panel("app.general", window, cx)
        });
    })
    .expect("open panel");
    cx.run_until_parked();
    let _ = render_texts(handle, cx);
    let view = general_view(cx, &app);

    // 保存存在的文件 → 无错误 + 落盘 + 句柄更新
    set_path(handle, &view, pi_file.to_str().unwrap(), cx);
    click_save(&view, cx);
    let texts = render_texts(handle, cx);
    assert!(
        !texts.iter().any(|t| t.starts_with("error:")),
        "有效保存不出错误行: {texts:?}"
    );
    let saved = pi_file.to_string_lossy().into_owned();
    assert_eq!(
        settings_file::load_at(&settings_path).pi_agent_path,
        saved,
        "有效保存立即落盘"
    );
    let stored = cx.update(|cx| {
        app.read(cx)
            .domains
            .settings
            .read()
            .expect("settings handle poisoned")
            .pi_agent_path
            .clone()
    });
    assert_eq!(stored, saved, "句柄同步更新 (工厂下一 spawn 即用)");

    // reload: 关签 → 重开 → 新视图预填已存值
    let panel = cx.update(|cx| {
        let app = app.read(cx);
        let panel_id = app
            .tab_panel_id(crate::vm::tabs::TabKind::ConfigPanel, "app.general", cx)
            .expect("账本登记面板");
        let area = app.dock_area.read(cx);
        let handle = area.panel(panel_id).expect("面板在 dock 中");
        let wrapped = PanelHandle::of(handle).expect("panel_handle 包装");
        wrapped
            .panel()
            .as_any()
            .downcast_ref::<Entity<SettingsPanel>>()
            .expect("inner 是 Entity<SettingsPanel>")
            .clone()
    });
    cx.update_window(handle, |_, window, cx| {
        let area = app.read(cx).dock_area.clone();
        area.update(cx, |area, cx| area.remove_panel(panel, window, cx));
    })
    .expect("remove panel");
    cx.run_until_parked();

    cx.update_window(handle, |_, window, cx| {
        app.update(cx, |app, cx| {
            app.open_config_panel("app.general", window, cx)
        });
    })
    .expect("reopen panel");
    cx.run_until_parked();
    let _ = render_texts(handle, cx);
    let reopened = general_view(cx, &app);
    assert_eq!(
        path_value(&reopened, cx),
        saved,
        "重开 (reload) 后输入预填已存值"
    );

    let _ = std::fs::remove_file(&settings_path);
    let _ = std::fs::remove_file(&pi_file);
}

// ---------- task 3.2: Browse 取消 ----------

/// task 3.2: Browse 取消 (测试构建门控恒回 None = 用户取消) → 字段不动
/// (spec: Canceling the picker changes nothing)。
#[gpui::gpui_kit::test]
fn browse_cancel_leaves_field_untouched(cx: &mut TestAppContext) {
    let settings_path = fresh_settings_path("browse");
    let (handle, app) = open_app_with_settings(cx, settings_path.clone());

    cx.update_window(handle, |_, window, cx| {
        app.update(cx, |app, cx| {
            app.open_config_panel("app.general", window, cx)
        });
    })
    .expect("open panel");
    cx.run_until_parked();
    let _ = render_texts(handle, cx);
    let view = general_view(cx, &app);

    set_path(handle, &view, "/typed/before/browse", cx);
    // 测试构建 pick_file = None (= 取消) — 字段必须原样
    cx.update(|cx| {
        view.update(cx, |view, cx| view.browse(cx));
    });
    cx.run_until_parked();

    assert_eq!(
        path_value(&view, cx),
        "/typed/before/browse",
        "取消 picker 不得改字段 (Canceling changes nothing)"
    );
    assert!(
        settings_file::load_at(&settings_path) == AppSettings::default(),
        "取消不得触发保存"
    );

    let _ = std::fs::remove_file(&settings_path);
}

/// 注册链路冒烟: 面板标题/预填来自共享句柄 (装配注入不脱钩 — Default
/// 新句柄的回归面)。
#[gpui::gpui_kit::test]
fn panel_prefills_from_shared_handle(cx: &mut TestAppContext) {
    let settings_path = fresh_settings_path("prefill");
    let (handle, app) = open_app_with_settings(cx, settings_path.clone());

    // 装配前写入句柄 (等价于上一会话已存值) — 面板须读到同一份 Arc
    let pre = "/prefill/from/handle".to_string();
    cx.update(|cx| {
        app.read(cx)
            .domains
            .settings
            .write()
            .expect("settings handle poisoned")
            .pi_agent_path = pre.clone();
    });

    cx.update_window(handle, |_, window, cx| {
        app.update(cx, |app, cx| {
            app.open_config_panel("app.general", window, cx)
        });
    })
    .expect("open panel");
    cx.run_until_parked();
    let _ = render_texts(handle, cx);
    let view = general_view(cx, &app);

    assert_eq!(
        path_value(&view, cx),
        pre,
        "预填读共享句柄 (与工厂同一份 Arc, 装配不脱钩)"
    );

    let _ = std::fs::remove_file(&settings_path);
}

/// spec global-settings 场景 "Saved value survives restart": 上一会话存的
/// 值落盘后, **新起的 app 实例** (装配期回灌 file → 句柄) 开面板即预填
/// —— 端到端覆盖 文件 → new_inner 回灌 → 面板预填 (4.3 手动冒烟的
/// "persists across restart" 自动面)。
#[gpui::gpui_kit::test]
fn saved_value_survives_restart_via_new_app_instance(cx: &mut TestAppContext) {
    let settings_path = fresh_settings_path("restart");
    let pi_file = fresh_existing_file("restart");
    let saved = pi_file.to_string_lossy().into_owned();

    // 上一会话: 落盘 (直接写文件 = 等价于面板保存后的磁盘状态)
    settings_file::save_at(
        &AppSettings {
            pi_agent_path: saved.clone(),
        },
        &settings_path,
    )
    .expect("写入设置文件");

    // "重启": 新 app 实例读同一路径 → 装配期回灌句柄
    let (handle, app) = open_app_with_settings(cx, settings_path.clone());
    let stored = cx.update(|cx| {
        app.read(cx)
            .domains
            .settings
            .read()
            .expect("settings handle poisoned")
            .pi_agent_path
            .clone()
    });
    assert_eq!(
        stored, saved,
        "新实例装配期回灌已存值 (Saved value survives restart)"
    );

    // 开面板 → 输入预填该值
    cx.update_window(handle, |_, window, cx| {
        app.update(cx, |app, cx| {
            app.open_config_panel("app.general", window, cx)
        });
    })
    .expect("open panel");
    cx.run_until_parked();
    let _ = render_texts(handle, cx);
    let view = general_view(cx, &app);
    assert_eq!(path_value(&view, cx), saved, "重启后面板预填已存值");

    let _ = std::fs::remove_file(&settings_path);
    let _ = std::fs::remove_file(&pi_file);
}
