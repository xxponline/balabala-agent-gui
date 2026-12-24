//! solution-config-tab 无头契约（tasks 2.3 / 3.2 / 3.3）。
//!
//! 场景（specs/center-tabs delta）：入口开签在 console 后、单实例再开选中
//! 既有签、关后重开 fresh；（specs/project-model delta）：预检三行与提交
//! 门控、提交成功自关 + 追加 item、失败行内显示且签保留、未提交关闭零
//! 写入、workspace 外 root 接受。
//!
//! rfd（browse 按钮）不触碰 — headed 冒烟覆盖（task 4.2）。
//! 显式导入, 不用 glob — 防 `gpui::gpui_kit::*` 把属性宏内层 `#[test]`
//! 解析到 `gpui::gpui_kit::test` → 递归爆（app.rs 同款教训）。

use std::fs;
use std::path::{Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};

use gpui::gpui_kit::base::dock::PanelId;
use gpui::gpui_kit::component::dock::DockPlacement;
use gpui::gpui_kit::test::TestWindowExt;
use gpui::gpui_kit::{
    AnyWindowHandle, AppContext, Bounds, Entity, Point, TestAppContext, WindowBounds,
    WindowOptions, px, size,
};

use crate::app::TerminalApp;
use crate::project_model;
use crate::view::solution_config::SOLUTION_CONFIG_TAB_KEY;
use crate::view::solution_config::SolutionConfigPanel;
use crate::vm::tabs::TabKind;
use gpui::gpui_kit::App;

// ---------- 样板（debug/panel_tests 同款本地副本 + hermetic 历史） ----------

fn fresh_history_path() -> PathBuf {
    let p = std::env::temp_dir().join(format!(
        "sct-hist-{}-{}.json",
        std::process::id(),
        SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap()
            .as_nanos()
    ));
    let _ = fs::remove_file(&p);
    p
}

fn open_app(cx: &mut TestAppContext) -> (AnyWindowHandle, Entity<TerminalApp>) {
    cx.update(gpui::gpui_kit::init);
    let history = fresh_history_path();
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

/// 中心 tab 组（panels 预序, active_ix）— 签序断言观测口。
fn center_tabs(cx: &mut TestAppContext, app: &Entity<TerminalApp>) -> (Vec<PanelId>, usize) {
    cx.update(|cx| {
        let app = app.read(cx);
        let area = app.dock_area.read(cx);
        let tree = area.layout(DockPlacement::Center).expect("center 槽在场");
        let mut found = (Vec::new(), 0usize);
        tree.root().walk(&mut |node| {
            if let gpui::gpui_kit::base::dock::layout::PaneRef::Tabs { panels, active_ix } =
                node.kind()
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
        gpui::gpui_kit::base::test_support::texts(window)
            .iter()
            .map(|t| t.text().to_string())
            .collect()
    })
    .expect("update window")
}

fn temp_dir(tag: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!(
        "sct-{tag}-{}-{}",
        std::process::id(),
        SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap()
            .as_nanos()
    ));
    fs::create_dir_all(&dir).unwrap();
    dir
}

/// 泵（poll_sessions 驱动 mailbox 消费; run_until_parked 只冲测试执行器）。
fn pump(cx: &mut TestAppContext, app: &Entity<TerminalApp>) {
    cx.run_until_parked();
    app.update(cx, |app, cx| {
        app.poll_sessions(cx);
    });
    cx.run_until_parked();
}

fn wait_for(
    cx: &mut TestAppContext,
    app: &Entity<TerminalApp>,
    mut pred: impl FnMut(&TerminalApp, &App) -> bool,
    what: &str,
) {
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(5);
    loop {
        pump(cx, app);
        // task 3.5: 谓词加 &App —— 签在/不在改读账本 (需 tabs 实体读口)
        if cx.update(|cx| pred(app.read(cx), cx)) {
            return;
        }
        assert!(std::time::Instant::now() < deadline, "未落定: {what}");
        std::thread::sleep(std::time::Duration::from_millis(5));
    }
}

/// 让服务落盘必败 (design D5): 把 solutions 文件换成同名目录 →
/// `fs::write` 必 EISDIR。落盘目标由服务绑定, 不能再靠改 view 侧的
/// `workspace.path` 来影响写入位置。
fn break_persist(ws: &std::path::Path) {
    let p = project_model::files::solutions_path(ws);
    let _ = fs::remove_file(&p);
    fs::create_dir_all(&p).unwrap();
}

/// 起一个空工作区并打开（hermetic）。
fn seed_and_open(cx: &mut TestAppContext, app: &Entity<TerminalApp>, tag: &str) -> PathBuf {
    let ws = temp_dir(tag);
    project_model::create_workspace_files(&ws).unwrap();
    app.update(cx, |app, cx| app.begin_open(ws.clone(), cx));
    wait_for(
        cx,
        app,
        |a, _| a.domains.workspace_of(None).workspace.is_some(),
        "打开空工作区",
    );
    ws
}

/// 走真实入口开签。
fn open_entry_in(cx: &mut TestAppContext, handle: AnyWindowHandle, app: &Entity<TerminalApp>) {
    cx.update_window(handle, |_, window, cx| {
        app.update(cx, |app, cx| app.open_solution_config_tab(None, window, cx));
    })
    .expect("update window");
    cx.run_until_parked();
}

/// 灌 path（测试缝 set_path; 需 window — update_window 内直调）。
///
/// change solution-multi-project D7: create 还要 name —— 这里顺手按根末段
/// 填 name（同 loader 的推导口径），调用点零改写。
fn set_path_in(
    cx: &mut TestAppContext,
    handle: AnyWindowHandle,
    app: &Entity<TerminalApp>,
    path: &Path,
) {
    cx.update_window(handle, |_, window, cx| {
        let panel = app
            .read(cx)
            .tab_entity::<SolutionConfigPanel>(TabKind::SolutionForm, SOLUTION_CONFIG_TAB_KEY, cx)
            .expect("表单签在场");
        let name = path
            .file_name()
            .map(|s| s.to_string_lossy().into_owned())
            .unwrap_or_default();
        panel.update(cx, |panel, cx| {
            panel.set_name(&name, window, cx);
            panel.set_path(&path.to_string_lossy(), window, cx);
        });
    })
    .expect("update window");
    cx.run_until_parked();
}

/// 模拟用户关签：**不经 TerminalApp 租约**直接 remove（租约纪律,
/// 见 close 文档）。
fn close_tab_user_style(
    cx: &mut TestAppContext,
    handle: AnyWindowHandle,
    app: &Entity<TerminalApp>,
) {
    cx.update_window(handle, |_, window, cx| {
        let (dock, panel) = {
            let a = app.read(cx);
            (
                a.dock_area.clone(),
                a.tab_entity::<SolutionConfigPanel>(
                    TabKind::SolutionForm,
                    SOLUTION_CONFIG_TAB_KEY,
                    cx,
                )
                .expect("表单签在场"),
            )
        };
        dock.update(cx, |area, cx| area.remove_panel(panel, window, cx));
    })
    .expect("update window");
    cx.run_until_parked();
}

fn solutions_json(ws: &Path) -> String {
    fs::read_to_string(project_model::files::solutions_path(ws)).unwrap_or_default()
}

// ---------- 2.3: 入口开签 / 单实例 / 关后重开 ----------

#[gpui::gpui_kit::test]
fn entry_opens_tab_after_console_and_dedups(cx: &mut TestAppContext) {
    let (handle, app) = open_app(cx);
    cx.run_until_parked();

    open_entry_in(cx, handle, &app);
    let (panels, active) = center_tabs(cx, &app);
    assert_eq!(panels.len(), 2, "console + solution-config 各一签");
    assert_eq!(panels[0], console_id(cx, &app), "console 恒 index 0");
    assert_eq!(panels[1], panels[active], "新签即 active");
    assert!(
        cx.update(|cx| app
            .read(cx)
            .tab_open(TabKind::SolutionForm, SOLUTION_CONFIG_TAB_KEY, cx)),
        "dedup key 已登记"
    );
    let texts = render_texts(handle, cx);
    assert!(
        texts.iter().any(|t| t.contains("project path")),
        "表单骨架应渲染: {texts:?}"
    );
    assert!(
        texts.iter().any(|t| t.contains("path not empty")),
        "预检行应渲染: {texts:?}"
    );

    // 切回 console 后再点入口 → 选中既有签, 不新建 (单实例)
    let config = panels[1];
    let console = console_id(cx, &app);
    cx.update_window(handle, |_, window, cx| {
        app.update(cx, |app, cx| {
            app.dock_area
                .update(cx, |area, cx| area.select_panel(console, window, cx));
        });
    })
    .expect("update window");
    open_entry_in(cx, handle, &app);
    let (panels2, active2) = center_tabs(cx, &app);
    assert_eq!(
        panels2.len(),
        2,
        "再开不新建 (spec: Re-entry selects the single tab)"
    );
    assert_eq!(panels2[active2], config, "选中既有签");
}

#[gpui::gpui_kit::test]
fn close_tab_reopens_fresh(cx: &mut TestAppContext) {
    let (handle, app) = open_app(cx);
    cx.run_until_parked();

    open_entry_in(cx, handle, &app);
    let (panels, _) = center_tabs(cx, &app);
    let first = panels[1];

    close_tab_user_style(cx, handle, &app);
    assert!(
        !cx.update(|cx| app
            .read(cx)
            .tab_open(TabKind::SolutionForm, SOLUTION_CONFIG_TAB_KEY, cx)),
        "关签摘 dedup (spec: Closing the form reopens fresh)"
    );
    assert_eq!(center_tabs(cx, &app).0.len(), 1, "回 console 单签");

    open_entry_in(cx, handle, &app);
    let (panels2, active2) = center_tabs(cx, &app);
    assert_eq!(panels2.len(), 2, "重开成功");
    assert_ne!(panels2[active2], first, "fresh = 新 PanelId");
}

// ---------- 3.3: 预检三行与门控 ----------

#[gpui::gpui_kit::test]
fn precheck_rows_gate_submit(cx: &mut TestAppContext) {
    let (handle, app) = open_app(cx);
    cx.run_until_parked();
    seed_and_open(cx, &app, "precheck");

    // 空输入: not_empty fail → 门控
    open_entry_in(cx, handle, &app);
    assert!(
        cx.update(|cx| {
            let a = app.read(cx);
            let p = a
                .tab_entity::<SolutionConfigPanel>(
                    TabKind::SolutionForm,
                    SOLUTION_CONFIG_TAB_KEY,
                    cx,
                )
                .expect("签在场");
            !p.read(cx).can_submit(cx)
        }),
        "空输入不可提交"
    );
    let texts = render_texts(handle, cx);
    assert!(
        texts.iter().any(|t| t.contains("path not empty: fail")),
        "空输入失败行可见: {texts:?}"
    );

    // 非法路径 (不存在): existing_dir fail
    let ghost = std::env::temp_dir().join(format!("sct-ghost-{}", std::process::id()));
    set_path_in(cx, handle, &app, &ghost);
    assert!(
        cx.update(|cx| {
            let a = app.read(cx);
            !a.tab_entity::<SolutionConfigPanel>(TabKind::SolutionForm, SOLUTION_CONFIG_TAB_KEY, cx)
                .unwrap()
                .read(cx)
                .can_submit(cx)
        }),
        "不存在路径不可提交 (防下次装载 MissingPath 阻断)"
    );
    let texts = render_texts(handle, cx);
    assert!(
        texts.iter().any(|t| t.contains("existing directory: fail")),
        "合法性失败行可见: {texts:?}"
    );

    // 合法且在 workspace 外 (决策 2026-11-23: root 只需合法) → 全过
    let outside = temp_dir("outside");
    set_path_in(cx, handle, &app, &outside);
    assert!(
        cx.update(|cx| {
            let a = app.read(cx);
            let p = a
                .tab_entity::<SolutionConfigPanel>(
                    TabKind::SolutionForm,
                    SOLUTION_CONFIG_TAB_KEY,
                    cx,
                )
                .unwrap();
            p.read(cx).can_submit(cx) && p.read(cx).prechecks(cx).all_pass()
        }),
        "workspace 外的合法 root 全过 (spec: Root outside the workspace is accepted)"
    );
    let texts = render_texts(handle, cx);
    assert!(
        texts.iter().any(|t| t.contains("existing directory: ok")),
        "{texts:?}"
    );
    assert!(
        texts.iter().any(|t| t.contains("unique solution: ok")),
        "{texts:?}"
    );
}

// ---------- change solution-create-flags 3.1: 两个创建 flag 勾选框 ----------

#[gpui::gpui_kit::test]
fn flag_checkboxes_render_checked_by_default(cx: &mut TestAppContext) {
    let (handle, app) = open_app(cx);
    cx.run_until_parked();
    seed_and_open(cx, &app, "flags");
    open_entry_in(cx, handle, &app);

    // 默认勾选 (D4: 硬编码旧值 = 文件缺省口径)
    assert!(
        cx.update(|cx| {
            let a = app.read(cx);
            let p = a
                .tab_entity::<SolutionConfigPanel>(
                    TabKind::SolutionForm,
                    SOLUTION_CONFIG_TAB_KEY,
                    cx,
                )
                .expect("签在场");
            let pr = p.read(cx);
            pr.register_to_asset_manager && pr.git_enabled
        }),
        "两 flag 默认勾选"
    );
    let texts = render_texts(handle, cx);
    assert!(
        texts.iter().any(|t| t.contains("[x] 注册到资产树")),
        "注册勾选框应渲染: {texts:?}"
    );
    assert!(
        texts.iter().any(|t| t.contains("[x] git 管理")),
        "git 勾选框应渲染: {texts:?}"
    );

    // 点击 → 局部状态翻转 + 文案变 [ ] (另一 flag 不受影响)
    cx.update_window(handle, |_, window, cx| {
        window.click("solution-config-flag-register".to_string(), cx);
    })
    .expect("click flag");
    assert!(
        cx.update(|cx| {
            let a = app.read(cx);
            !a.tab_entity::<SolutionConfigPanel>(TabKind::SolutionForm, SOLUTION_CONFIG_TAB_KEY, cx)
                .unwrap()
                .read(cx)
                .register_to_asset_manager
        }),
        "点击取消勾选"
    );
    let texts = render_texts(handle, cx);
    assert!(
        texts.iter().any(|t| t.contains("[ ] 注册到资产树")),
        "取消后文案: {texts:?}"
    );
    assert!(
        texts.iter().any(|t| t.contains("[x] git 管理")),
        "另一 flag 不受影响: {texts:?}"
    );
}

// ---------- 3.3: 提交成功 → 自关 + 追加 item（外部 root 接受） ----------

#[gpui::gpui_kit::test]
fn submit_success_closes_tab_and_appends(cx: &mut TestAppContext) {
    let (handle, app) = open_app(cx);
    cx.run_until_parked();
    let ws = seed_and_open(cx, &app, "submit");
    let outside = temp_dir("submit-root"); // workspace 外

    open_entry_in(cx, handle, &app);
    set_path_in(cx, handle, &app, &outside);

    // 提交（panel 缝 = click 监听器主体, design D3）
    let panel = cx.update(|cx| {
        app.read(cx)
            .tab_entity::<SolutionConfigPanel>(TabKind::SolutionForm, SOLUTION_CONFIG_TAB_KEY, cx)
            .expect("签在场")
    });
    panel.update(cx, |panel, cx| panel.submit(cx));

    wait_for(
        cx,
        &app,
        |a, _| {
            a.domains
                .tree_view(None)
                .is_some_and(|t| t.tree().projects.len() == 1)
        },
        "create 落定",
    );
    // 成功自关 (spec: Successful creation closes the tab)
    wait_for(
        cx,
        &app,
        |a, cx| !a.tab_open(TabKind::SolutionForm, SOLUTION_CONFIG_TAB_KEY, cx),
        "成功自关签",
    );
    assert!(
        !cx.update(|cx| app.read(cx).domains.workspace_of(None).sol_config_inflight),
        "inflight 已清"
    );
    assert_eq!(
        center_tabs(cx, &app).0.len(),
        1,
        "签已移除, 回 console 单签"
    );
    // 文件落盘 (spec: append + Root outside the workspace is accepted)
    let json = solutions_json(&ws);
    // 文件落盘 (spec: append + Root outside the workspace is accepted)。
    // 按 JSON 解析后按 Path 比对 —— 文件文本里反斜杠是转义形态 (\\)，
    // 裸 contains 在 Windows 恒假（Unix 的 / 无转义，历史上掩盖了这点）
    let items: Vec<app_core::serde_json::Value> = app_core::serde_json::from_str(&json)
        .unwrap_or_else(|e| panic!("文件应是合法 JSON: {e}: {json}"));
    // 落盘写新形态 (`name` + `paths`) —— 从 paths 列表里取根
    let paths: Vec<&str> = items
        .iter()
        .filter_map(|v| v.get("paths").and_then(|p| p.as_array()))
        .flatten()
        .filter_map(|p| p.as_str())
        .collect();
    // 落盘侧经服务 canonicalize（macOS /var → /private/var 符号链接、
    // Windows 盘符形态同理）—— 断言侧同口径归一后再比，两形态都认。
    let outside_canon = std::fs::canonicalize(&outside).unwrap_or_else(|_| outside.clone());
    assert!(
        paths
            .iter()
            .any(|p| Path::new(p) == outside.as_path() || Path::new(p) == outside_canon),
        "solutions 文件应含该 root: outside={outside:?} paths={paths:?}"
    );
    assert!(
        cx.update(|cx| app
            .read(cx)
            .domains
            .workspace_of(None)
            .sol_config_error
            .is_none()),
        "成功无行内错误"
    );
}

// ---------- 3.3: 重名预检 → 重复提交零变化 ----------

#[gpui::gpui_kit::test]
fn duplicate_root_blocks_second_submit(cx: &mut TestAppContext) {
    let (handle, app) = open_app(cx);
    cx.run_until_parked();
    let ws = seed_and_open(cx, &app, "dup");
    let root = temp_dir("dup-root");

    // 先经既有缝建一次 (项目在树)
    app.update(cx, |app, cx| {
        app.request_create_solution_at(root.clone(), true, true, cx)
    });
    wait_for(
        cx,
        &app,
        |a, _| {
            a.domains
                .tree_view(None)
                .is_some_and(|t| t.tree().projects.len() == 1)
        },
        "首次 create 落定",
    );

    // 新签同 path → 重名 fail, 提交被门控拦下
    open_entry_in(cx, handle, &app);
    set_path_in(cx, handle, &app, &root);
    assert!(
        cx.update(|cx| {
            let a = app.read(cx);
            !a.tab_entity::<SolutionConfigPanel>(TabKind::SolutionForm, SOLUTION_CONFIG_TAB_KEY, cx)
                .unwrap()
                .read(cx)
                .can_submit(cx)
        }),
        "重名 root 不可提交 (spec: Failed precheck blocks submission)"
    );
    let texts = render_texts(handle, cx);
    assert!(
        texts.iter().any(|t| t.contains("unique solution: fail")),
        "重名失败行可见: {texts:?}"
    );
    let panel = cx.update(|cx| {
        app.read(cx)
            .tab_entity::<SolutionConfigPanel>(TabKind::SolutionForm, SOLUTION_CONFIG_TAB_KEY, cx)
            .unwrap()
    });
    panel.update(cx, |panel, cx| panel.submit(cx)); // 门控: 无动作
    wait_for(cx, &app, |_, _| true, "泵一轮");
    cx.update(|cx| {
        let a = app.read(cx);
        let t = a.domains.tree_view(None).expect("镜像在场");
        assert_eq!(
            t.tree().projects.len(),
            1,
            "重复提交零变化 (spec: Re-adding …)"
        );
    });
    let json = solutions_json(&ws);
    // 按 JSON 解析后比对（反斜杠在文件文本里是转义形态, 裸 matches 恒 0）
    let items: Vec<app_core::serde_json::Value> = app_core::serde_json::from_str(&json)
        .unwrap_or_else(|e| panic!("文件应是合法 JSON: {e}: {json}"));
    assert_eq!(items.len(), 1, "文件仅一条 item: {json}");
    let p = items[0]
        .get("paths")
        .and_then(|v| v.as_array())
        .and_then(|a| a.first())
        .and_then(|v| v.as_str())
        .unwrap_or_default();
    assert_eq!(Path::new(p), root.as_path(), "唯一条目应是该 root: {json}");
    assert_eq!(
        items[0].get("name").and_then(|v| v.as_str()),
        root.file_name().map(|s| s.to_string_lossy()).as_deref(),
        "name 由根末段推导: {json}"
    );
}

// ---------- change solution-create-flags 3.2: 提交透传勾选值 ----------

#[gpui::gpui_kit::test]
fn submit_passes_checkbox_values(cx: &mut TestAppContext) {
    let (handle, app) = open_app(cx);
    cx.run_until_parked();
    let ws = seed_and_open(cx, &app, "flags-submit");
    let flags = |items: &[app_core::serde_json::Value], i: usize| {
        (
            items[i]
                .get("register_to_asset_manager")
                .and_then(|v| v.as_bool()),
            items[i].get("git_enabled").and_then(|v| v.as_bool()),
        )
    };

    // (a) 默认勾选提交 → 两 flag 皆 Some(true)
    let root_a = temp_dir("flags-root-a");
    open_entry_in(cx, handle, &app);
    set_path_in(cx, handle, &app, &root_a);
    let panel = cx.update(|cx| {
        app.read(cx)
            .tab_entity::<SolutionConfigPanel>(TabKind::SolutionForm, SOLUTION_CONFIG_TAB_KEY, cx)
            .unwrap()
    });
    panel.update(cx, |panel, cx| panel.submit(cx));
    wait_for(
        cx,
        &app,
        |a, _| {
            a.domains
                .tree_view(None)
                .is_some_and(|t| t.solutions.len() == 1)
        },
        "默认勾选提交落定",
    );
    let items: Vec<app_core::serde_json::Value> =
        app_core::serde_json::from_str(&solutions_json(&ws))
            .unwrap_or_else(|e| panic!("合法 JSON: {e}"));
    assert_eq!(items.len(), 1, "一条 item");
    assert_eq!(flags(&items, 0), (Some(true), Some(true)), "默认 → 双 true");
    wait_for(
        cx,
        &app,
        |a, cx| !a.tab_open(TabKind::SolutionForm, SOLUTION_CONFIG_TAB_KEY, cx),
        "成功自关",
    );

    // (b) 取消注册勾选 → register Some(false), git 不动
    let root_b = temp_dir("flags-root-b");
    open_entry_in(cx, handle, &app);
    set_path_in(cx, handle, &app, &root_b);
    render_texts(handle, cx); // 框架落帧, 观测口可用
    cx.update_window(handle, |_, window, cx| {
        window.click("solution-config-flag-register".to_string(), cx);
    })
    .expect("click register flag");
    let panel = cx.update(|cx| {
        app.read(cx)
            .tab_entity::<SolutionConfigPanel>(TabKind::SolutionForm, SOLUTION_CONFIG_TAB_KEY, cx)
            .unwrap()
    });
    panel.update(cx, |panel, cx| panel.submit(cx));
    wait_for(
        cx,
        &app,
        |a, _| {
            a.domains
                .tree_view(None)
                .is_some_and(|t| t.solutions.len() == 2)
        },
        "取消勾选后提交落定",
    );
    let items: Vec<app_core::serde_json::Value> =
        app_core::serde_json::from_str(&solutions_json(&ws))
            .unwrap_or_else(|e| panic!("合法 JSON: {e}"));
    assert_eq!(items.len(), 2, "两条 item");
    assert_eq!(
        flags(&items, 1),
        (Some(false), Some(true)),
        "取消注册 → false, git 未动 → true"
    );
}

// ---------- change solution-create-flags 3.3: 规格场景端到端 ----------

/// spec delta 场景: Unchecking registration keeps the project out of the
/// asset tree — 左槽两行照常出现, 资产侧不注册; 尾部正对照证明资产
/// 管道本身在本 harness 里是通的 (防空洞断言)。
#[gpui::gpui_kit::test]
fn unchecking_registration_keeps_project_out_of_asset_tree(cx: &mut TestAppContext) {
    use asset_subsystem::contract::AssetState;

    let (handle, app) = open_app(cx);
    cx.run_until_parked();
    let _ws = seed_and_open(cx, &app, "e2e-noreg");
    let root = temp_dir("e2e-noreg-root");
    let canon = fs::canonicalize(&root).unwrap_or_else(|_| root.clone());

    open_entry_in(cx, handle, &app);
    set_path_in(cx, handle, &app, &root);
    render_texts(handle, cx); // 落帧, 观测口可用
    cx.update_window(handle, |_, window, cx| {
        window.click("solution-config-flag-register".to_string(), cx);
    })
    .expect("click register flag");
    let panel = cx.update(|cx| {
        app.read(cx)
            .tab_entity::<SolutionConfigPanel>(TabKind::SolutionForm, SOLUTION_CONFIG_TAB_KEY, cx)
            .unwrap()
    });
    panel.update(cx, |panel, cx| panel.submit(cx));

    // solution 行 + project 行出现在左槽 (mirror 落定)
    wait_for(
        cx,
        &app,
        |a, _| {
            a.domains
                .tree_view(None)
                .is_some_and(|t| t.tree().projects.iter().any(|p| p.root == canon))
        },
        "create 落定",
    );
    let rows = cx
        .update_window(handle, |_, window, cx| {
            window.render_frame(cx);
            (
                window
                    .try_find(format!("solution-name-{}", crate::app::sol_node_id(&canon)))
                    .is_some(),
                window
                    .try_find(format!("project-name-{}", canon.display()))
                    .is_some(),
            )
        })
        .expect("render");
    assert!(rows.0, "左槽 solution 行出现");
    assert!(rows.1, "左槽 project 行出现");

    // 泵若干轮 → 资产侧始终无该项目 (不注册)
    for _ in 0..5 {
        pump(cx, &app);
    }
    cx.update(|cx| {
        let a = app.read(cx);
        match a.domains.asset_view(None).map(|s| s.state.clone()) {
            None | Some(AssetState::Empty) => {}
            Some(AssetState::Forest { nodes }) => {
                panic!("未注册却落树: {nodes:?}")
            }
            Some(other) => panic!("未注册却进入 {other:?}"),
        }
    });

    // 正对照: 默认勾选创建的第二项照常注册 → 管道通, 上面的空态非空洞
    let root2 = temp_dir("e2e-reg-root");
    app.update(cx, |app, cx| {
        app.request_create_solution_at(root2.clone(), true, true, cx)
    });
    wait_for(
        cx,
        &app,
        |a, _| {
            a.domains
                .asset_view(None)
                .is_some_and(|s| matches!(s.state, AssetState::Forest { .. }))
        },
        "对照项照常注册落树",
    );
}

// ---------- 3.3: 未提交关闭 → 零写入 ----------

#[gpui::gpui_kit::test]
fn close_without_submit_writes_nothing(cx: &mut TestAppContext) {
    let (handle, app) = open_app(cx);
    cx.run_until_parked();
    let ws = seed_and_open(cx, &app, "close-零写");
    let outside = temp_dir("close-root");
    let before = solutions_json(&ws);

    open_entry_in(cx, handle, &app);
    set_path_in(cx, handle, &app, &outside);
    close_tab_user_style(cx, handle, &app);

    assert_eq!(
        solutions_json(&ws),
        before,
        "关签不写文件 (spec: Closing the tab writes nothing)"
    );
    cx.update(|cx| {
        let a = app.read(cx);
        assert!(
            a.domains
                .tree_view(None,)
                .is_none_or(|t| t.tree().projects.is_empty()),
            "无项目行出现"
        );
    });
}

// ---------- 3.1/3.2: 写失败 → 行内错误 + 签保留 ----------

#[gpui::gpui_kit::test]
fn write_failure_shows_inline_and_tab_stays(cx: &mut TestAppContext) {
    let (handle, app) = open_app(cx);
    cx.run_until_parked();
    let ws = seed_and_open(cx, &app, "fail-行内");
    let outside = temp_dir("fail-root");

    // 服务落盘必败: solutions 文件换成同名目录 (design D5 后落盘目标由
    // 服务绑定, 改 view 侧 `workspace.path` 已不影响写入位置)
    break_persist(&ws);

    open_entry_in(cx, handle, &app);
    set_path_in(cx, handle, &app, &outside);
    let panel = cx.update(|cx| {
        app.read(cx)
            .tab_entity::<SolutionConfigPanel>(TabKind::SolutionForm, SOLUTION_CONFIG_TAB_KEY, cx)
            .unwrap()
    });
    panel.update(cx, |panel, cx| panel.submit(cx));

    wait_for(
        cx,
        &app,
        |a, cx| crate::view::test_kit::notice_text(a, cx).is_some(),
        "写失败 notice",
    );
    cx.update(|cx| {
        let a = app.read(cx);
        // 路由按 action_id (design D7) — 落签即证明, 不再匹配文案
        assert!(
            a.domains.workspace_of(None).sol_config_error.is_some(),
            "行内错误落签 (spec: failure → error shown in the tab): {:?}",
            a.domains.workspace_of(None).sol_config_error
        );
        assert!(
            a.tab_open(TabKind::SolutionForm, SOLUTION_CONFIG_TAB_KEY, cx),
            "失败时签保留 (spec: the tab stays)"
        );
        assert!(
            !a.domains.workspace_of(None).sol_config_inflight,
            "失败回执清 inflight"
        );
        assert!(
            a.domains
                .tree_view(None,)
                .is_some_and(|t| t.tree().projects.len() == 1),
            "内存变更保留 (spec: in-memory state keeps the change)"
        );
    });
    // 可见性按元素 id 断言 — label 只是显示, 文案匹配是 D7 要拆的坏味道
    let visible = cx
        .update_window(handle, |_, window, cx| {
            window.render_frame(cx);
            window.try_find("solution-config-error").is_some()
        })
        .expect("update window");
    assert!(visible, "错误行内可见 (按 id 断言)");
}

// ---------- 3.2: 关签后才到的失败回执 → notice 不丢 ----------

#[gpui::gpui_kit::test]
fn failure_reply_after_close_still_surfaces_notice(cx: &mut TestAppContext) {
    let (handle, app) = open_app(cx);
    cx.run_until_parked();
    let ws = seed_and_open(cx, &app, "fail-关签竞态");
    let outside = temp_dir("fail-late-root");

    // 落盘必败: solutions 文件换成同名目录 (同 write_failure 同款)
    break_persist(&ws);

    open_entry_in(cx, handle, &app);
    set_path_in(cx, handle, &app, &outside);
    let panel = cx.update(|cx| {
        app.read(cx)
            .tab_entity::<SolutionConfigPanel>(TabKind::SolutionForm, SOLUTION_CONFIG_TAB_KEY, cx)
            .unwrap()
    });
    panel.update(cx, |panel, cx| panel.submit(cx));
    // 回执到达前关签 (kick 的 8ms 快泵尚未让时 — 关在先, 回执晚到)
    close_tab_user_style(cx, handle, &app);

    wait_for(
        cx,
        &app,
        |a, cx| crate::view::test_kit::notice_text(a, cx).is_some(),
        "关签后失败回执仍落 notice",
    );
    cx.update(|cx| {
        let a = app.read(cx);
        let notice = crate::view::test_kit::notice_text(a, cx).expect("通知框在场");
        assert!(!notice.is_empty(), "关签后通知框不丢: {notice}");
        // 路由按 action_id (design D7): 签虽已关, 行内错误仍按 id 落定
        assert!(
            a.domains.workspace_of(None).sol_config_error.is_some(),
            "失败按 action_id 路由到表单签: {:?}",
            a.domains.workspace_of(None).sol_config_error
        );
        assert!(
            !a.tab_open(TabKind::SolutionForm, SOLUTION_CONFIG_TAB_KEY, cx),
            "签已关"
        );
        assert!(
            !a.domains.workspace_of(None).sol_config_inflight,
            "回执已消费"
        );
        assert!(
            a.domains
                .tree_view(None,)
                .is_some_and(|t| t.tree().projects.len() == 1),
            "内存变更保留 (spec)"
        );
    });
}

/// task 3.7 (D22 场景钉): 焦点在表单输入框时, 无关对齐不得抢焦。
/// 开签后焦点即输入框 (一步焦点); 随后 ① 泵拍尾全量对齐 (账本与树
/// 均未变) ② 右槽选签 (他槽操作, 不翻中槽 active) —— 焦点必须原地。
#[gpui::gpui_kit::test]
fn unrelated_align_keeps_form_input_focus(cx: &mut TestAppContext) {
    use gpui::gpui_kit::Focusable;

    let (handle, app) = open_app(cx);
    cx.run_until_parked();
    open_entry_in(cx, handle, &app);

    let input_focus = cx.update(|cx| {
        app.read(cx)
            .tab_entity::<SolutionConfigPanel>(TabKind::SolutionForm, SOLUTION_CONFIG_TAB_KEY, cx)
            .expect("表单签在场")
            .focus_handle(cx)
    });
    let focused = cx
        .update_window(handle, |_, window, cx| window.focused(cx))
        .expect("window");
    assert_eq!(focused, Some(input_focus.clone()), "基线: 开签焦点在输入框");

    // ① 拍尾兜对齐: 无事之拍 (差集空, applied==active) 不得重交焦
    app.update(cx, |app, cx| {
        app.poll_sessions(cx);
    });
    cx.run_until_parked();
    // ② 右槽选签: 他槽操作 (中槽树不动)
    cx.update_window(handle, |_, window, cx| {
        app.update(cx, |app, cx| app.show_missives_panel(window, cx));
    })
    .expect("right select");
    cx.run_until_parked();

    let focused2 = cx
        .update_window(handle, |_, window, cx| window.focused(cx))
        .expect("window");
    assert_eq!(
        focused2,
        Some(input_focus),
        "D22: 无关对齐/他槽操作不得抢走表单输入焦点"
    );
}

// ---------- change solution-config-panel 4.2/4.3: edit 签 ----------

/// 4.2: 两个 solution → 两个 `TabKind::SolutionForm` 成员 (key = 节点 id
/// 逐字, D2 两个命名空间); 同一 solution 再入 → 选中既有签, 不开第二张。
#[gpui::gpui_kit::test]
fn two_solutions_yield_two_form_tabs_and_reentry_selects(cx: &mut TestAppContext) {
    let (handle, app) = open_app(cx);
    cx.run_until_parked();
    let ws = seed_and_open(cx, &app, "edit-two");

    // 两个真实 solution (create 落快照 → 镜像在场)
    let a = ws.join("alpha");
    let b = ws.join("beta");
    fs::create_dir_all(&a).unwrap();
    fs::create_dir_all(&b).unwrap();
    app.update(cx, |app, cx| {
        app.request_create_solution_at(a.clone(), true, true, cx);
    });
    wait_for(
        cx,
        &app,
        |a, _| {
            a.domains
                .tree_view(None)
                .is_some_and(|t| t.solutions.len() == 1)
        },
        "create alpha",
    );
    app.update(cx, |app, cx| {
        app.request_create_solution_at(b.clone(), true, true, cx);
    });
    wait_for(
        cx,
        &app,
        |a, _| {
            a.domains
                .tree_view(None)
                .is_some_and(|t| t.solutions.len() == 2)
        },
        "create beta",
    );

    let node_a = crate::app::sol_node_id(&a);
    let node_b = crate::app::sol_node_id(&b);

    // 经账本开 A 的 edit 签 (真实入口, 非菜单)
    let open_edit = |cx: &mut TestAppContext, node: String| {
        cx.update_window(handle, |_, window, cx| {
            app.update(cx, |app, cx| {
                app.open_solution_config_tab(Some(node), window, cx)
            });
        })
        .expect("open edit tab");
        cx.run_until_parked();
    };
    open_edit(cx, node_a.clone());
    assert_eq!(
        cx.update(|cx| app.read(cx).tab_count(TabKind::SolutionForm, cx)),
        1,
        "A 的 edit 签恰一张"
    );

    // 再开 B → 第二张共存 (spec: entries for different solutions SHALL coexist)
    open_edit(cx, node_b.clone());
    assert_eq!(
        cx.update(|cx| app.read(cx).tab_count(TabKind::SolutionForm, cx)),
        2,
        "两个 solution 两张签, 互不替代"
    );
    assert!(
        cx.update(|cx| app.read(cx).tab_open(TabKind::SolutionForm, &node_a, cx))
            && cx.update(|cx| app.read(cx).tab_open(TabKind::SolutionForm, &node_b, cx)),
        "两把 key 都在账本"
    );

    // 切回 console 后再入 A → 选中既有签, 不开第三张
    let console = console_id(cx, &app);
    cx.update_window(handle, |_, window, cx| {
        app.update(cx, |app, cx| {
            app.dock_area
                .update(cx, |area, cx| area.select_panel(console, window, cx));
        })
    })
    .expect("select console");
    open_edit(cx, node_a.clone());
    let (panels, active) = center_tabs(cx, &app);
    assert_eq!(
        cx.update(|cx| app.read(cx).tab_count(TabKind::SolutionForm, cx)),
        2,
        "再入不开第三张 (spec: re-entry selects its tab)"
    );
    let active_key = cx.update(|cx| {
        let app_ref = app.read(cx);
        app_ref
            .tab_entity::<SolutionConfigPanel>(TabKind::SolutionForm, &node_a, cx)
            .map(|p| p.read(cx).mode.clone())
    });
    assert_eq!(
        active_key,
        Some(crate::view::solution_config::FormMode::Edit {
            node: node_a.clone()
        }),
        "选中的是 A 的 edit 签"
    );
    assert_eq!(panels.len(), 3, "console + 两张 edit 签");
    assert_ne!(panels[active], console_id(cx, &app), "A 签即 active");

    std::fs::remove_dir_all(&ws).ok();
}

/// 4.3: **建面器而非调用方解模式** — 只经账本开签 (零菜单), 观察到
/// 镜像预填的 flag 文案 → `build_solution_form` 按 key 前缀分派成功。
#[gpui::gpui_kit::test]
fn builder_resolves_edit_mode_from_key_alone(cx: &mut TestAppContext) {
    let (handle, app) = open_app(cx);
    cx.run_until_parked();
    let ws = seed_and_open(cx, &app, "edit-build");

    // git=false 创建 → 预填可观察 (register=true / git=false)
    let p = ws.join("mixed");
    fs::create_dir_all(&p).unwrap();
    app.update(cx, |app, cx| {
        app.request_create_solution_at(p.clone(), true, false, cx);
    });
    wait_for(
        cx,
        &app,
        |a, _| {
            a.domains
                .tree_view(None)
                .is_some_and(|t| !t.solutions.is_empty())
        },
        "create mixed",
    );

    let node = crate::app::sol_node_id(&p);
    cx.update_window(handle, |_, window, cx| {
        app.update(cx, |app, cx| {
            app.open_solution_config_tab(Some(node.clone()), window, cx)
        });
    })
    .expect("open edit tab via ledger");
    cx.run_until_parked();

    // 面板模式由建面器从 key 解出 (edit), 非调用方注入
    let mode = cx.update(|cx| {
        app.read(cx)
            .tab_entity::<SolutionConfigPanel>(TabKind::SolutionForm, &node, cx)
            .map(|p| p.read(cx).mode.clone())
    });
    assert_eq!(
        mode,
        Some(crate::view::solution_config::FormMode::Edit { node }),
        "建面器按 SOLUTION_NODE_PREFIX 前缀解出 edit 模式"
    );

    // 渲染: 镜像预填文案 (只读 path 行 + 两 flag), 无 create 的预检行
    let texts = render_texts(handle, cx);
    for expect in ["[x] 注册到资产树", "[ ] git 管理", "save"] {
        assert!(
            texts.iter().any(|t| t.contains(expect)),
            "缺 {expect:?}: {texts:?}"
        );
    }
    for absent in ["path not empty", "unique solution", "add solution"] {
        assert!(
            !texts.iter().any(|t| t.contains(absent)),
            "edit 签不得出现 {absent:?}: {texts:?}"
        );
    }

    std::fs::remove_dir_all(&ws).ok();
}

// ---------- change solution-multi-project D6: 摘除会话门 ----------

/// D6（与 delete-worktree 的 `worktree_gate` 同纪律）：被摘 root 下有
/// **任意状态**（含 `Exited`）的会话 → 提交**不发 invoke**、notice 点名
/// 占住它的会话、存储成员一字不动；清掉会话后同一表单再提交即落地。
#[gpui::gpui_kit::test]
fn removal_gate_blocks_configure_and_names_the_session(cx: &mut TestAppContext) {
    use agent_subsystem::contract::{SessionId, SessionInfo, SessionStatus, SessionView};

    let (handle, app) = open_app(cx);
    cx.run_until_parked();
    let _ws = seed_and_open(cx, &app, "rm-gate");
    let keep = temp_dir("rm-keep");
    let drop = temp_dir("rm-drop");

    // 一个 solution 两个成员
    app.update(cx, |app, cx| {
        app.request_create_solution(
            "web".into(),
            vec![keep.clone(), drop.clone()],
            true,
            true,
            cx,
        );
    });
    wait_for(
        cx,
        &app,
        |a, _| {
            a.domains
                .tree_view(None)
                .is_some_and(|t| t.tree().projects.len() == 2)
        },
        "两成员落定",
    );

    // 被摘 root 下挂一个 **Exited** 会话（严格口径: 任意状态都拦）
    app.update(cx, |app, _cx| {
        app.domains.set_sessions_view_for_test(SessionView {
            sessions: std::sync::Arc::from(vec![SessionInfo {
                id: SessionId(7),
                name: "ghost/pi-1".into(),
                display_name: None,
                location: agent_subsystem::contract::SessionLocation::from_working_dir(
                    drop.clone(),
                ),
                status: SessionStatus::Exited,
                busy: false,
            }]),
            active: None,
        });
    });
    // 换场清场: 上一条通知框已关 (retire-notice-merge-dialog)
    crate::view::test_kit::dismiss_notices(cx, &app);

    // edit 签: 摘掉 drop 行 → 提交
    let node = workspace_subsystem::contract::solution_node_id("web");
    cx.update_window(handle, |_, window, cx| {
        app.update(cx, |app, cx| {
            app.open_solution_config_tab(Some(node.clone()), window, cx)
        });
    })
    .expect("open edit tab");
    cx.run_until_parked();
    cx.update_window(handle, |_, window, cx| {
        let panel = app
            .read(cx)
            .tab_entity::<SolutionConfigPanel>(TabKind::SolutionForm, &node, cx)
            .expect("edit 签在场");
        panel.update(cx, |panel, cx| {
            panel.set_paths(&[keep.to_string_lossy().to_string()], window, cx);
        });
    })
    .expect("set paths");
    cx.run_until_parked();

    // 门命中: notice 点名会话, **零 invoke**（成员不变）
    cx.update_window(handle, |_, _window, cx| {
        let panel = app
            .read(cx)
            .tab_entity::<SolutionConfigPanel>(TabKind::SolutionForm, &node, cx)
            .expect("edit 签在场");
        panel.update(cx, |panel, cx| panel.submit(cx));
    })
    .expect("submit");
    wait_for(
        cx,
        &app,
        |a, cx| crate::view::test_kit::notice_text(a, cx).is_some(),
        "拦下时出通知框",
    );
    cx.update(|cx| {
        let a = app.read(cx);
        let notice = crate::view::test_kit::notice_text(a, cx).expect("通知框在场");
        assert!(
            notice.contains("ghost/pi-1"),
            "notice 点名占住它的会话: {notice}"
        );
        assert!(
            notice.contains("drop") || notice.contains("rm-drop"),
            "notice 点名被摘的 project: {notice}"
        );
        let t = a.domains.tree_view(None).expect("镜像在场");
        assert_eq!(
            t.solutions[0].paths().len(),
            2,
            "拒绝的提交什么也不改 (零 invoke)"
        );
        assert_eq!(t.tree().projects.len(), 2, "两行 project 都在");
    });

    // 清掉会话 → 同一表单再提交 → 落地（摘除生效）
    app.update(cx, |app, _cx| {
        app.domains.set_sessions_view_for_test(SessionView {
            sessions: std::sync::Arc::from(vec![]),
            active: None,
        });
    });
    // 换场清场: 拦下的那条通知框得先关掉 (串行单槽, 不关则后续不呈现)
    crate::view::test_kit::dismiss_notices(cx, &app);
    cx.update_window(handle, |_, _window, cx| {
        let panel = app
            .read(cx)
            .tab_entity::<SolutionConfigPanel>(TabKind::SolutionForm, &node, cx)
            .expect("edit 签在场");
        panel.update(cx, |panel, cx| panel.submit(cx));
    })
    .expect("submit after gate clears");
    wait_for(
        cx,
        &app,
        |a, _| {
            a.domains
                .tree_view(None)
                .is_some_and(|t| t.tree().projects.len() == 1)
        },
        "清场后摘除落地",
    );
    cx.update(|cx| {
        let a = app.read(cx);
        let t = a.domains.tree_view(None).expect("镜像在场");
        // 落盘经归一（symlink 写法两种都认）—— 断言侧同口径
        let keep_canon = std::fs::canonicalize(&keep).unwrap_or_else(|_| keep.clone());
        assert_eq!(t.solutions[0].paths(), [keep_canon.as_path()], "只剩 keep");
        assert!(
            crate::view::test_kit::notice_text(a, cx).is_none(),
            "成功无通知框"
        );
    });
}
