//! service-config change: 配置面板开签的无头契约 (tasks 2.2/3.1/3.2)。
//!
//! 场景: 装配期注册探针 (2.2) / 菜单 action → 开签入口 (3.1 dispatch) /
//! 开两次得单签且聚焦 (3.2)。样板 (debug panel_tests / menu_tests 同款,
//! 本地副本 — 各测试文件自带 helpers 是本仓惯例)。

use gpui::gpui_kit::App;
use gpui::gpui_kit::base::dock::PanelId;
use gpui::gpui_kit::component::dock::{DockPlacement, PanelHandle};
use gpui::gpui_kit::test::TestWindowExt;
use gpui::gpui_kit::{
    AnyView, AnyWindowHandle, AppContext, Context, Entity, Focusable, IntoElement, OwnedMenuItem,
    ParentElement, Render, TestAppContext, Window, div,
};

use crate::app::TerminalApp;
use crate::view::settings::{self, ConfigPanel, OpenConfigPanel, panel::SettingsPanel};

// ---------- 测试替身 ----------

/// 测试用面板视图: 固定文本 (渲染断言观测点)。
struct StubPanel;

impl Render for StubPanel {
    fn render(&mut self, _window: &mut Window, _cx: &mut Context<Self>) -> impl IntoElement {
        div().child("stub-settings-body")
    }
}

fn stub_factory(
    _: &'static str,
    cx: &mut App,
    _: gpui::gpui_kit::WeakEntity<TerminalApp>,
    _: &crate::vm::handles::DomainHandles,
) -> AnyView {
    cx.new(|_| StubPanel).into()
}

fn register_stub(id: &'static str, title: &'static str) {
    settings::register(ConfigPanel {
        id,
        title,
        factory: stub_factory,
    });
}

// ---------- 样板 (menu_tests/panel_tests 同款, 本地副本) ----------

/// 中心 tab 组 (panels 预序, active_ix) — 签序断言的观测口。
fn center_tabs(cx: &mut TestAppContext, app: &Entity<TerminalApp>) -> (Vec<PanelId>, usize) {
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

fn console_id(cx: &mut TestAppContext, app: &Entity<TerminalApp>) -> PanelId {
    cx.update(|cx| PanelId::from(app.read(cx).console_surface.entity_id()))
}

/// 渲染一帧 (menu_tests 同款)。
fn render(handle: AnyWindowHandle, cx: &mut TestAppContext) {
    cx.update_window(handle, |_, window, cx| {
        window.render_frame(cx);
    })
    .expect("render frame");
}

/// 走真实调用链开一个配置面板 (update_window → app.update)。
fn open_panel_in(
    cx: &mut TestAppContext,
    handle: AnyWindowHandle,
    app: &Entity<TerminalApp>,
    id: &str,
) {
    cx.update_window(handle, |_, window, cx| {
        app.update(cx, |app, cx| app.open_config_panel(id, window, cx));
    })
    .expect("update window");
    cx.run_until_parked();
}

/// 面板实体 (dedup 表 → dock → 两跳 downcast, debug section_entity 同款)。
fn panel_entity(
    cx: &mut TestAppContext,
    app: &Entity<TerminalApp>,
    id: &str,
) -> Entity<SettingsPanel> {
    cx.update(|cx| {
        let app = app.read(cx);
        let panel_id = app
            .tab_panel_id(crate::vm::tabs::TabKind::ConfigPanel, id, cx)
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
    })
}

// ---------- 2.2: 装配期注册 ----------

/// task 2.2: `TerminalApp::new` → `settings::register_builtin` 接线 —
/// 装配后注册表含探针面板 (cfg(test) 探针; 调用点被删则断言失败)。
#[gpui::gpui_kit::test]
fn assembly_registers_settings_probe(cx: &mut TestAppContext) {
    let (_handle, _app) = open_app(cx);

    let probe = settings::panel_by_id("settings::probe").expect("装配后注册表含测试面板");
    assert_eq!(probe.title, "Probe Settings");
}

// ---------- 3.1 dispatch: 菜单 action → 开签 ----------

/// task 3.1 (dispatch): 模拟点击 Settings… 菜单项 → 全局监听 → 开签入口
/// (与 Debug 菜单同链路: 平台 on_app_menu_action → cx.dispatch_action)。
#[gpui::gpui_kit::test]
fn settings_menu_item_opens_panel_tab(cx: &mut TestAppContext) {
    register_stub("test::cfg-menu-open", "Test Cfg Open");

    let (handle, app) = open_app(cx);
    let _ = render(handle, cx);

    // 激活窗口 — 监听体读 active_window, 菜单派发走活动窗口路径
    cx.update_window(handle, |_, window, _| window.activate_window())
        .expect("activate");
    cx.update(|cx| {
        cx.dispatch_action(&OpenConfigPanel {
            id: "test::cfg-menu-open".to_string(),
        })
    });
    cx.run_until_parked();
    let _ = render(handle, cx); // 泵帧: defer effect flush + 新签渲染

    let panel_id = cx.update(|cx| {
        app.read(cx)
            .tab_panel_id(
                crate::vm::tabs::TabKind::ConfigPanel,
                "test::cfg-menu-open",
                cx,
            )
            .expect("菜单项 action → 开签入口命中")
    });
    let (panels, _) = center_tabs(cx, &app);
    assert!(panels.contains(&panel_id), "面板签应在中心槽 (签打开)");
}

// ---------- 3.2: 开两次得单签且聚焦 ----------

/// task 3.2 (spec: opens as a center tab after the console / re-selecting
/// focuses it): 开一次 → console 后尾插且聚焦; 再开同 id → **单签**且
/// 再次聚焦 (dedup 命中走 select + focus, 不重复建签)。
#[gpui::gpui_kit::test]
fn open_twice_yields_single_tab_and_focus(cx: &mut TestAppContext) {
    register_stub("test::cfg-twice", "Cfg Twice");

    let (handle, app) = open_app(cx);

    let (before, _) = center_tabs(cx, &app);
    assert_eq!(before.len(), 1, "初始仅 console 签");
    assert_eq!(before[0], console_id(cx, &app), "console 恒 index 0");

    // 第一次开签: 尾插 console 后 + 聚焦
    open_panel_in(cx, handle, &app, "test::cfg-twice");
    let (after_first, active_first) = center_tabs(cx, &app);
    assert_eq!(after_first.len(), 2, "console + 面板两签");
    assert_eq!(
        after_first[0],
        console_id(cx, &app),
        "尾插: console 仍 index 0"
    );
    assert_eq!(active_first, 1, "新开签 active");

    let panel = panel_entity(cx, &app, "test::cfg-twice");
    let panel_focus = cx.update(|cx| panel.read(cx).focus_handle(cx));
    let focused = cx
        .update_window(handle, |_, window, cx| window.focused(cx))
        .expect("focused");
    assert_eq!(focused, Some(panel_focus.clone()), "开签即聚焦面板");

    // 第二次开同一面板: 不重复建签, 再聚焦既有签
    open_panel_in(cx, handle, &app, "test::cfg-twice");
    let (after_second, active_second) = center_tabs(cx, &app);
    assert_eq!(after_second.len(), 2, "二次开签不产生第三签 (dedup)");
    assert_eq!(active_second, 1, "既有签保持 active");
    let dedup_len = cx.update(|cx| {
        app.read(cx)
            .tab_count(crate::vm::tabs::TabKind::ConfigPanel, cx)
    });
    assert_eq!(dedup_len, 1, "账本族内单条登记");

    let focused_again = cx
        .update_window(handle, |_, window, cx| window.focused(cx))
        .expect("focused");
    assert_eq!(
        focused_again,
        Some(panel_focus),
        "再选中 → 聚焦既有签 (spec: focus the existing tab)"
    );
}

/// 关签后可重开 (specs/center-tabs: Closing a tab removes its entry
/// — 关签回写走 LayoutChanged 回边)。
#[gpui::gpui_kit::test]
fn close_then_reopen_yields_fresh_tab(cx: &mut TestAppContext) {
    register_stub("test::cfg-reopen", "Cfg Reopen");

    let (handle, app) = open_app(cx);
    open_panel_in(cx, handle, &app, "test::cfg-reopen");
    let (opened, _) = center_tabs(cx, &app);
    assert_eq!(opened.len(), 2, "开签");

    // 关签 (库公开 API — 不得包在 app.update 内, 租约纪律)
    let panel = panel_entity(cx, &app, "test::cfg-reopen");
    cx.update_window(handle, |_, window, cx| {
        let area = app.read(cx).dock_area.clone();
        area.update(cx, |area, cx| area.remove_panel(panel, window, cx));
    })
    .expect("remove panel");
    cx.run_until_parked();
    assert!(
        cx.update(|cx| {
            !app.read(cx).tab_open(
                crate::vm::tabs::TabKind::ConfigPanel,
                "test::cfg-reopen",
                cx,
            )
        }),
        "关签即账本摘除"
    );

    open_panel_in(cx, handle, &app, "test::cfg-reopen");
    let (reopened, _) = center_tabs(cx, &app);
    assert_eq!(reopened.len(), 2, "重开得新签 (console + 面板)");
    assert!(
        cx.update(|cx| {
            app.read(cx).tab_open(
                crate::vm::tabs::TabKind::ConfigPanel,
                "test::cfg-reopen",
                cx,
            )
        }),
        "重开后账本重登记"
    );
}

// ---------- change cpp-language-subsystem 5.2: 首个真实注册者 ----------

/// task 5.2: 装配链注册 — `TerminalApp::new` 把 clangd 配置面板登记进
/// service-config 注册表 (design D1/D8: release 级, 经注册表开签)。
#[gpui::gpui_kit::test]
fn assembly_registers_cpp_clangd_panel(cx: &mut TestAppContext) {
    let (_handle, _app) = open_app(cx);

    let panel =
        settings::panel_by_id("cpp.clangd").expect("装配后注册表含 clangd 面板 (首个真实注册者)");
    assert_eq!(panel.title, "C++ (clangd)", "标题 = Settings… 与签标题");
}

/// task 5.2 (菜单 + 开签): View > Settings… 列出面板标题; 菜单 action
/// 派发 → 中槽开签 (console 后尾插 + 激活 + 标题)。
#[gpui::gpui_kit::test]
fn cpp_clangd_panel_lists_in_menu_and_opens_via_action(cx: &mut TestAppContext) {
    let (handle, app) = open_app(cx);
    let _ = render(handle, cx);

    // ---- 菜单: View → Settings… 含 "C++ (clangd)" ----
    let menus = cx.update(|cx| cx.get_menus()).expect("菜单已安装");
    let view = menus
        .iter()
        .find(|m| m.name.as_str() == "View")
        .expect("View 菜单在场");
    let settings_menu = view
        .items
        .iter()
        .find_map(|item| match item {
            OwnedMenuItem::Submenu(sub) if sub.name.as_str() == "Settings…" => Some(sub),
            _ => None,
        })
        .expect("Settings… 子菜单在场");
    let titles: Vec<&str> = settings_menu
        .items
        .iter()
        .filter_map(|i| match i {
            OwnedMenuItem::Action { name, .. } => Some(name.as_str()),
            _ => None,
        })
        .collect();
    assert!(
        titles.contains(&"C++ (clangd)"),
        "菜单按注册表列出面板: {titles:?}"
    );

    // ---- 派发 action → 开签 (真实链路: 全局监听 → open_config_panel) ----
    cx.update_window(handle, |_, window, _| window.activate_window())
        .expect("activate");
    cx.update(|cx| {
        cx.dispatch_action(&OpenConfigPanel {
            id: "cpp.clangd".to_string(),
        })
    });
    cx.run_until_parked();
    let _ = render(handle, cx);

    let panel_id = cx.update(|cx| {
        app.read(cx)
            .tab_panel_id(crate::vm::tabs::TabKind::ConfigPanel, "cpp.clangd", cx)
            .expect("菜单项 action → 开签入口命中")
    });
    let (panels, active) = center_tabs(cx, &app);
    assert_eq!(panels.len(), 2, "console + 面板签: {panels:?}");
    assert!(panels.contains(&panel_id), "面板签在中心槽 (签打开)");
    assert_eq!(
        panels[0],
        console_id(cx, &app),
        "面板尾插 console 后 (spec: after the console)"
    );
    assert_eq!(active, 1, "新签激活");
    let panel = panel_entity(cx, &app, "cpp.clangd");
    let title = cx.update(|cx| panel.read(cx).title.clone());
    assert_eq!(title.as_str(), "C++ (clangd)", "签标题 = 注册标题");
}

fn open_app(cx: &mut TestAppContext) -> (AnyWindowHandle, Entity<TerminalApp>) {
    // task 4.2: 样板单源 `crate::view::test_kit` (空态钉口径)
    crate::view::test_kit::open_app(cx)
}

// ---------- change add-global-settings 3.3: General 面板注册 ----------

/// task 3.3: 装配链注册 — `TerminalApp::new` 把 General 设置面板登记进
/// service-config 注册表 (release 级, 与 clangd 同位, 菜单构建前)。
#[gpui::gpui_kit::test]
fn assembly_registers_general_panel(cx: &mut TestAppContext) {
    let (_handle, _app) = open_app(cx);

    let panel = settings::panel_by_id("app.general").expect("装配后注册表含 General 面板");
    assert_eq!(panel.title, "General", "标题 = Settings… 与签标题");
}

/// task 3.3 (菜单 + 开签 + dedup): View > Settings… 按**注册序**列出
/// General (在 clangd 之后); action 派发 → 中槽开签 (console 后尾插 +
/// 激活); 再选中 → 单签 + 聚焦既有签 (spec: re-selecting focuses the
/// open panel)。
#[gpui::gpui_kit::test]
fn general_panel_lists_in_menu_and_opens_via_action(cx: &mut TestAppContext) {
    let (handle, app) = open_app(cx);
    render(handle, cx);

    // ---- 菜单: View → Settings… 含 "General", 注册序在 clangd 之后 ----
    let menus = cx.update(|cx| cx.get_menus()).expect("菜单已安装");
    let view = menus
        .iter()
        .find(|m| m.name.as_str() == "View")
        .expect("View 菜单在场");
    let settings_menu = view
        .items
        .iter()
        .find_map(|item| match item {
            OwnedMenuItem::Submenu(sub) if sub.name.as_str() == "Settings…" => Some(sub),
            _ => None,
        })
        .expect("Settings… 子菜单在场");
    let titles: Vec<&str> = settings_menu
        .items
        .iter()
        .filter_map(|i| match i {
            OwnedMenuItem::Action { name, .. } => Some(name.as_str()),
            _ => None,
        })
        .collect();
    let general_ix = titles
        .iter()
        .position(|t| *t == "General")
        .expect("菜单按注册表列出 General");
    let clangd_ix = titles
        .iter()
        .position(|t| *t == "C++ (clangd)")
        .expect("clangd 也在场");
    assert!(
        general_ix > clangd_ix,
        "注册序: General 在 clangd 之后 (装配序 clangd → general): {titles:?}"
    );

    // ---- 派发 action → 开签 (真实链路: 全局监听 → open_config_panel) ----
    cx.update_window(handle, |_, window, _| window.activate_window())
        .expect("activate");
    cx.update(|cx| {
        cx.dispatch_action(&OpenConfigPanel {
            id: "app.general".to_string(),
        })
    });
    cx.run_until_parked();
    render(handle, cx);

    let panel_id = cx.update(|cx| {
        app.read(cx)
            .tab_panel_id(crate::vm::tabs::TabKind::ConfigPanel, "app.general", cx)
            .expect("菜单项 action → 开签入口命中")
    });
    let (panels, active) = center_tabs(cx, &app);
    assert_eq!(panels.len(), 2, "console + 面板签: {panels:?}");
    assert!(panels.contains(&panel_id), "面板签在中心槽 (签打开)");
    assert_eq!(
        panels[0],
        console_id(cx, &app),
        "面板尾插 console 后 (spec: after the console)"
    );
    assert_eq!(active, 1, "新签激活");
    let panel = panel_entity(cx, &app, "app.general");
    let title = cx.update(|cx| panel.read(cx).title.clone());
    assert_eq!(title.as_str(), "General", "签标题 = 注册标题");

    // ---- 再选中 → 单签 + 聚焦既有签 (dedup) ----
    cx.update_window(handle, |_, window, _| window.activate_window())
        .expect("activate");
    cx.update(|cx| {
        cx.dispatch_action(&OpenConfigPanel {
            id: "app.general".to_string(),
        })
    });
    cx.run_until_parked();
    let (panels2, active2) = center_tabs(cx, &app);
    assert_eq!(panels2.len(), 2, "二次开签不产生第三签 (dedup)");
    assert_eq!(active2, 1, "既有签保持 active");
    let panel_focus = cx.update(|cx| panel.read(cx).focus_handle(cx));
    let focused = cx
        .update_window(handle, |_, window, cx| window.focused(cx))
        .expect("focused");
    assert_eq!(
        focused,
        Some(panel_focus),
        "再选中 → 聚焦既有签 (spec: re-selecting focuses it)"
    );
}

// ---------- change add-agent-templates D6: Agent Templates 面板 ----------

#[gpui::gpui_kit::test]
fn agent_templates_panel_opens_and_mirror_updates_without_restart(cx: &mut TestAppContext) {
    use agent_subsystem::contract::{TemplateDraft, TemplateKind, ToolSwitches};

    let (handle, app) = open_app(cx);
    let panel =
        settings::panel_by_id("agent.templates").expect("装配后注册表含 Agent Templates 面板");
    assert_eq!(panel.title, "Agent Templates");

    cx.update_window(handle, |_, window, _| window.activate_window())
        .expect("activate");
    cx.update(|cx| {
        cx.dispatch_action(&OpenConfigPanel {
            id: "agent.templates".to_string(),
        })
    });
    cx.run_until_parked();
    let _ = render(handle, cx);
    let panel_id = cx.update(|cx| {
        app.read(cx)
            .tab_panel_id(crate::vm::tabs::TabKind::ConfigPanel, "agent.templates", cx)
            .expect("Agent Templates 签打开")
    });
    let (panels, active) = center_tabs(cx, &app);
    assert_eq!(panels.len(), 2, "console + 面板签");
    assert_eq!(panels[0], console_id(cx, &app), "面板尾插 console 后");
    assert!(panels.contains(&panel_id));
    assert_eq!(active, 1, "新签激活");
    let entity = panel_entity(cx, &app, "agent.templates");
    let title = cx.update(|cx| entity.read(cx).title.clone());
    assert_eq!(title.as_str(), "Agent Templates");

    // 绑定工作区并保存自定义模板 → 镜像无需重启即更新
    let ws = std::env::temp_dir().join(format!(
        "agent-templates-app-{}-{}",
        std::process::id(),
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos()
    ));
    std::fs::create_dir_all(&ws).unwrap();
    app.update(cx, |app, _| {
        assert!(app.domains.sessions.bind_workspace(ws.clone()));
    });
    // 等绑定落定（模板镜像含 Default）
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(3);
    loop {
        cx.run_until_parked();
        app.update(cx, |app, cx| {
            app.poll_sessions(cx);
        });
        let bound = app.read_with(cx, |app, _| {
            app.domains.sessions.snapshot().templates.is_some()
        });
        if bound {
            break;
        }
        assert!(std::time::Instant::now() < deadline, "模板镜像未就绪");
        std::thread::sleep(std::time::Duration::from_millis(5));
    }
    let mut tools = ToolSwitches::default();
    tools.read = true;
    app.update(cx, |app, _| {
        assert!(app.submit_agent_template_save(TemplateDraft::new(
            "Reader",
            TemplateKind::Explorer,
            "be brief",
            tools,
            false,
        )));
    });
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(3);
    loop {
        cx.run_until_parked();
        app.update(cx, |app, cx| {
            app.poll_sessions(cx);
        });
        let has = app.read_with(cx, |app, _| {
            app.domains
                .sessions
                .snapshot()
                .templates
                .as_ref()
                .is_some_and(|s| s.templates.iter().any(|t| t.name == "Reader"))
        });
        if has {
            break;
        }
        assert!(std::time::Instant::now() < deadline, "保存后镜像未更新");
        std::thread::sleep(std::time::Duration::from_millis(5));
    }
    assert!(
        cx.update(|cx| app.read(cx).tab_open(
            crate::vm::tabs::TabKind::ConfigPanel,
            "agent.templates",
            cx
        )),
        "面板签保持打开 (无需重启)"
    );
    let _ = std::fs::remove_dir_all(&ws);
}

// ---------- change add-mcp-settings-panel 4.1: MCP 设置面板 ----------

/// task 4.1: `mcp` 进注册表（title = MCP），`OpenConfigPanel { id: "mcp" }`
/// 开中槽签；再开一次走 dedup 聚焦既有签。
#[gpui::gpui_kit::test]
fn mcp_settings_panel_registered_and_opens_as_center_tab(cx: &mut TestAppContext) {
    let (handle, app) = open_app(cx);
    let panel = settings::panel_by_id("mcp").expect("装配后注册表含 MCP 设置面板");
    assert_eq!(panel.title, "MCP");
    assert!(
        settings::sections().iter().any(|p| p.id == "mcp"),
        "sections() 是 View > Settings… 子菜单数据源"
    );

    cx.update_window(handle, |_, window, _| window.activate_window())
        .expect("activate");
    cx.update(|cx| {
        cx.dispatch_action(&OpenConfigPanel {
            id: "mcp".to_string(),
        })
    });
    cx.run_until_parked();
    let _ = render(handle, cx);
    let panel_id = cx.update(|cx| {
        app.read(cx)
            .tab_panel_id(crate::vm::tabs::TabKind::ConfigPanel, "mcp", cx)
            .expect("MCP 设置签打开")
    });
    let (panels, active) = center_tabs(cx, &app);
    assert_eq!(panels.len(), 2, "console + 面板签");
    assert_eq!(panels[0], console_id(cx, &app), "面板尾插 console 后");
    assert!(panels.contains(&panel_id));
    assert_eq!(active, 1, "新签激活");

    let entity = panel_entity(cx, &app, "mcp");
    let title = cx.update(|cx| entity.read(cx).title.clone());
    assert_eq!(title.as_str(), "MCP");

    // 再开一次：不产生第三签，聚焦既有签
    cx.update_window(handle, |_, window, _| window.activate_window())
        .expect("activate");
    cx.update(|cx| {
        cx.dispatch_action(&OpenConfigPanel {
            id: "mcp".to_string(),
        })
    });
    cx.run_until_parked();
    let (panels2, active2) = center_tabs(cx, &app);
    assert_eq!(panels2.len(), 2, "dedup: 仍只有 console + MCP 设置签");
    assert_eq!(active2, 1, "既有签保持 active");
    let panel_focus = cx.update(|cx| entity.read(cx).focus_handle(cx));
    let focused = cx
        .update_window(handle, |_, window, cx| window.focused(cx))
        .expect("focused");
    assert_eq!(
        focused,
        Some(panel_focus),
        "重选 MCP 设置条目 → 聚焦既有签 (spec: re-selecting focuses it)"
    );
    let _ = render(handle, cx);
}
