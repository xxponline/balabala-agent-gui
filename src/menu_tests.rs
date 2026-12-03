//! 无头验收 (add-debug-console 6.1): 菜单内容在场 + Copy 可用性随选区灰显。
//!
//! 显式导入, 不用 glob — 防 `gpui_kit::*` 把 `#[test]` 宏遮蔽掉
//! (app.rs / pdm tests 同款教训)。

use crate::app::TerminalApp;
// popup 查询扩展 (try_find/within/find_by_label) 仅非 macOS popup 路径用
#[cfg(not(target_os = "macos"))]
use gpui_kit::test::TestQueryExt;
use gpui_kit::App;
use gpui_kit::test::TestWindowExt;
use gpui_kit::{
    AnyWindowHandle, AppContext, Bounds, Focusable, OwnedMenu, OwnedMenuItem, Point,
    TestAppContext, WindowBounds, WindowOptions, px, size,
};

/// 起完整 app（隔离全局历史/外部配置, 模式同 pdm/tree tests）。
fn open_app(cx: &mut TestAppContext) -> (AnyWindowHandle, gpui_kit::Entity<TerminalApp>) {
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
            |window, cx| cx.new(|cx| TerminalApp::new(window, cx, None).expect("app 启动")),
        )
        .expect("open test window")
    });
    app.update(cx, |app, _| {
        app.service_layer.workspace.workspace = None;
    });
    (handle, app)
}

fn render(handle: AnyWindowHandle, cx: &mut TestAppContext) {
    cx.update_window(handle, |_, window, cx| {
        window.render_frame(cx);
    })
    .expect("update window");
    cx.run_until_parked();
}

/// win-in-window-app-menu-bar task 2.3 (spec 场景: Windowed menu bar is
/// visible above the dock on Windows): 帧内 `Edit` 菜单在场, debug 构建另含
/// `Debug`, 且菜单栏落在 dock 之上。
///
/// 取元素用 accessibility label (`find_by_label`) 而非 `texts()` ——
/// Button 的 label 走 a11y label 路径, `texts()` 只收 `ObservedText` 绘的
/// 字串 (与 assets/panel_tests 同款取法)。
///
/// cfg 门控 (design D6): 窗口内菜单栏只在非 mac 挂载 — macOS 走原生
/// `set_menus`, 帧里本就没有这些元素, 同一份断言在 macOS 必挂。
#[cfg(not(target_os = "macos"))]
#[gpui_kit::test]
fn windowed_menu_bar_renders_above_dock(cx: &mut TestAppContext) {
    let (handle, _app) = open_app(cx);
    render(handle, cx); // 建观测注册表 (find_by_label 查上一帧)

    let (edit_y, dock_y, debug_present) = cx
        .update_window(handle, |_, window, _cx| {
            let edit = window.find_by_label("Edit");
            let dock = window.find("dock-slot");
            // debug 构建才产 Debug 菜单 (design D5); release 反向断言缺席
            let debug_present = window.try_find_by_label("Debug").is_some();
            (
                f32::from(edit.bounds().origin.y),
                f32::from(dock.bounds().origin.y),
                debug_present,
            )
        })
        .expect("query menu bar");

    // spec: 至少一个菜单, 且 Debug 子菜单只在 debug 构建 (design D5)
    #[cfg(debug_assertions)]
    assert!(debug_present, "debug 构建帧内应含 Debug 菜单");
    #[cfg(not(debug_assertions))]
    assert!(!debug_present, "release 帧内不应含 Debug 菜单");

    // 位置: 菜单栏必须落在 dock 之上 (spec: rendered inside the window
    // above the dock layout) — 菜单栏 wrapper 高 28px, dock 紧接其下
    assert!(
        edit_y < dock_y,
        "Edit 应画在 dock 之上: edit.y={edit_y} dock.y={dock_y}"
    );
}

/// 3.1: View > Theme 三选一 (specs/app-menu-bar: View menu carries theme
/// selection) — 纯函数 `build` × 三偏好: 子菜单在场、项序固定、恰一项
/// 勾选且勾的正是当前偏好。
#[test]
fn theme_checkmark_tracks_preference() {
    use crate::theme_preference::ThemePreference;

    for (pref, expected) in [
        (ThemePreference::System, "Follow System"),
        (ThemePreference::Light, "Light"),
        (ThemePreference::Dark, "Dark"),
    ] {
        let menus: Vec<OwnedMenu> = super::build(false, pref)
            .into_iter()
            .map(|m| m.owned())
            .collect();
        let view = menus
            .iter()
            .find(|m| m.name.as_str() == "View")
            .unwrap_or_else(|| panic!("View 菜单在场 (pref={pref:?})"));
        let theme = view
            .items
            .iter()
            .find_map(|item| match item {
                OwnedMenuItem::Submenu(sub) if sub.name.as_str() == "Theme" => Some(sub),
                _ => None,
            })
            .unwrap_or_else(|| panic!("Theme 子菜单在场 (pref={pref:?})"));
        let checks: Vec<(&str, bool)> = theme
            .items
            .iter()
            .filter_map(|i| match i {
                OwnedMenuItem::Action { name, checked, .. } => Some((name.as_str(), *checked)),
                _ => None,
            })
            .collect();
        assert_eq!(
            checks.iter().map(|(n, _)| *n).collect::<Vec<_>>(),
            vec!["Follow System", "Light", "Dark"],
            "项序固定 (pref={pref:?})"
        );
        let checked: Vec<&str> = checks.iter().filter(|(_, c)| *c).map(|(n, _)| *n).collect();
        assert_eq!(
            checked,
            vec![expected],
            "恰一项勾选且为当前偏好 (pref={pref:?})"
        );
    }
}

/// 3.1: 装配期贯通 — 默认偏好 (无文件 → System) 下**已装**菜单带
/// View > Theme 且 Follow System 勾选 (spec: check mark reflects the
/// active preference)。
#[gpui_kit::test]
fn installed_menu_carries_theme_checkmark(cx: &mut TestAppContext) {
    let (_handle, _app) = open_app(cx);

    let menus = cx
        .update(|cx| cx.get_menus())
        .expect("菜单已安装 (装配期 set_menus)");
    let view = menus
        .iter()
        .find(|m| m.name.as_str() == "View")
        .expect("View 菜单在场");
    let theme = view
        .items
        .iter()
        .find_map(|item| match item {
            OwnedMenuItem::Submenu(sub) if sub.name.as_str() == "Theme" => Some(sub),
            _ => None,
        })
        .expect("Theme 子菜单在场");
    let checked: Vec<&str> = theme
        .items
        .iter()
        .filter_map(|i| match i {
            OwnedMenuItem::Action {
                name,
                checked: true,
                ..
            } => Some(name.as_str()),
            _ => None,
        })
        .collect();
    assert_eq!(
        checked,
        vec!["Follow System"],
        "默认偏好 System → 勾 Follow System"
    );
}

/// task 3.1 (pure): Settings… 子菜单按**注册序**列面板标题 (spec: listing
/// the registered configuration panels by title … in registration order)。
/// 纯函数直测 — 不碰全局注册表 (进程全局 + 并行测试纪律, debug 同款)。
#[test]
fn settings_submenu_lists_panels_in_registration_order() {
    use crate::settings::ConfigPanel;

    fn never(
        _: &'static str,
        _: &mut gpui_kit::App,
        _: gpui_kit::WeakEntity<TerminalApp>,
    ) -> gpui_kit::AnyView {
        unimplemented!("菜单构建不调工厂")
    }
    let panels = vec![
        ConfigPanel {
            id: "test::cfg-order-a",
            title: "Cfg Alpha",
            factory: never,
        },
        ConfigPanel {
            id: "test::cfg-order-b",
            title: "Cfg Beta",
            factory: never,
        },
    ];

    let menu = gpui_kit::Menu::new("View")
        .items([super::settings_submenu(&panels)])
        .owned();
    let settings = menu
        .items
        .iter()
        .find_map(|item| match item {
            OwnedMenuItem::Submenu(sub) if sub.name.as_str() == "Settings…" => Some(sub),
            _ => None,
        })
        .expect("Settings… 子菜单在场");
    let titles: Vec<&str> = settings
        .items
        .iter()
        .filter_map(|i| match i {
            OwnedMenuItem::Action { name, .. } => Some(name.as_str()),
            _ => None,
        })
        .collect();
    assert_eq!(titles, vec!["Cfg Alpha", "Cfg Beta"], "子菜单标题按注册序");
}

/// task 3.1 (pure): 空注册表 → Settings… 在场但零子项 (spec: No registered
/// panels yields an inert entry — item present, selecting opens nothing)。
#[test]
fn settings_submenu_empty_registry_is_inert() {
    let menu = gpui_kit::Menu::new("View")
        .items([super::settings_submenu(&[])])
        .owned();
    let settings = menu
        .items
        .iter()
        .find_map(|item| match item {
            OwnedMenuItem::Submenu(sub) if sub.name.as_str() == "Settings…" => Some(sub),
            _ => None,
        })
        .expect("空表时 Settings… 项仍在场");
    assert!(settings.items.is_empty(), "零子项 = 选择开不出任何签");
}

/// task 3.1 (integration): 装配后已装菜单的 View 带 Settings… 子菜单,
/// 且并行 change add-theme-preference 的 Theme 条目同存 (task 3.3 对账:
/// 两 change 的 View 条目不重叠、合并顺序无关)。
#[gpui_kit::test]
fn installed_view_menu_carries_both_theme_and_settings(cx: &mut TestAppContext) {
    let (_handle, _app) = open_app(cx);

    let menus = cx.update(|cx| cx.get_menus()).expect("菜单已安装");
    let view = menus
        .iter()
        .find(|m| m.name.as_str() == "View")
        .expect("View 菜单在场");
    let submenus: Vec<&str> = view
        .items
        .iter()
        .filter_map(|i| match i {
            OwnedMenuItem::Submenu(sub) => Some(sub.name.as_str()),
            _ => None,
        })
        .collect();
    assert!(
        submenus.contains(&"Theme") && submenus.contains(&"Settings…"),
        "View 同时含 Theme (add-theme-preference) 与 Settings… (service-config): {submenus:?}"
    );
}

/// embed group5 (task 5.2): Edit 菜单 Copy 项接**框架** `Copy` action ——
/// 与 Root 的 cmd-c/ctrl-c 绑定同一 action（单通路，快捷键提示与实际
/// 键位同源；宿主不注册任何 Copy 键位）。
#[gpui_kit::test]
fn menu_bar_has_edit_copy(cx: &mut TestAppContext) {
    use gpui_kit::base::input::Copy;

    let (_handle, _app) = open_app(cx);

    let menus = cx
        .update(|cx| cx.get_menus())
        .expect("菜单已安装 (装配期 set_menus)");
    let edit = menus
        .iter()
        .find(|m| m.name.as_str() == "Edit")
        .expect("Edit 菜单在场");
    let copy = edit
        .items
        .iter()
        .find_map(|item| match item {
            OwnedMenuItem::Action { name, action, .. } if name.as_str() == "Copy" => Some(action),
            _ => None,
        })
        .expect("Copy 项在场");
    assert!(
        copy.partial_eq(&Copy),
        "Copy 项应接框架 Copy action (单通路, 实际: {})",
        copy.name()
    );
}

/// embed group5 (spec: Copy selection with Cmd+C — Shortcut resolves to
/// Ctrl+C on Windows / Cmd+C on macOS)：绑定**双修饰词**随平台解析 ——
/// 框架 Root 绑 cmd-c + ctrl-c → 同一 `Copy`（宿主不注册第二通路）。
#[gpui_kit::test]
fn terminal_copy_binding_resolves_per_platform(cx: &mut TestAppContext) {
    use gpui_kit::base::input::Copy;

    let (_handle, _app) = open_app(cx);

    let (has_platform, has_ctrl) = cx.update(|cx| {
        let keymap = cx.key_bindings();
        let keymap = keymap.borrow();
        let (mut has_platform, mut has_ctrl) = (false, false);
        for binding in keymap.bindings_for_action(&Copy) {
            let Some(keystroke) = binding.keystrokes().first() else {
                continue;
            };
            if keystroke.inner().key != "c" {
                continue;
            }
            has_platform |= keystroke.inner().modifiers.platform;
            has_ctrl |= keystroke.inner().modifiers.control;
        }
        (has_platform, has_ctrl)
    });
    // 框架 Root 按平台门控绑**单条**（macOS: cmd-c / 其余: ctrl-c）——
    // "resolve per platform rather than being fixed to a single modifier"
    // 即"本平台的主修饰词那条在场"（Windows 侧 Win+C 不触发由此而来）。
    #[cfg(target_os = "macos")]
    assert!(
        has_platform && !has_ctrl,
        "macOS 应绑 cmd-c → Copy (spec: resolves to Cmd+C on macOS): platform={has_platform} ctrl={has_ctrl}"
    );
    #[cfg(not(target_os = "macos"))]
    assert!(
        has_ctrl && !has_platform,
        "Windows/Linux 应绑 ctrl-c → Copy (spec: resolves to Ctrl+C on Windows): platform={has_platform} ctrl={has_ctrl}"
    );
}

/// 3.1: Launcher 期菜单无 View (specs/app-menu-bar: while only the
/// Launcher is open the menu bar SHALL remain valid without it)。
#[test]
fn launcher_menus_have_no_view_menu() {
    let menus: Vec<OwnedMenu> = super::build_launcher()
        .into_iter()
        .map(|m| m.owned())
        .collect();
    assert_eq!(menus.len(), 1, "Launcher 期只有 Edit 一个菜单");
    assert_eq!(menus[0].name.as_str(), "Edit");
    assert!(
        !menus.iter().any(|m| m.name.as_str() == "View"),
        "Launcher 菜单不得含 View"
    );
}

#[gpui_kit::test]

/// task 6.2: Debug 子菜单从注册表产出 section 项 (spec: Menu bar exists in
/// debug builds → including the Debug menu)。
///
/// `#[cfg(debug_assertions)]` 随 `crate::debug` 门控 — `cargo test --release`
/// 下注册表不存在, 整测试不编译。注册表是进程全局 (与 debug 模块测试
/// 共享): 用独立 id, 断言"包含"而不假设全集, 并发注册不干扰。
#[cfg(debug_assertions)]
#[gpui_kit::test]
fn debug_submenu_lists_registered_sections(cx: &mut TestAppContext) {
    fn never_called(
        _: &'static str,
        _: &mut gpui_kit::App,
        _: gpui_kit::WeakEntity<TerminalApp>,
    ) -> gpui_kit::AnyView {
        unimplemented!("菜单构建不调工厂 (开签才建视图)")
    }
    crate::debug::register(crate::debug::DebugSection {
        id: "test::menu-sec",
        title: "Test Menu Section",
        factory: never_called,
    });

    let (_handle, _app) = open_app(cx);
    let menus = cx.update(|cx| cx.get_menus()).expect("菜单已安装");

    // embed group4：Edit 已随旧渲染层删除（group5 回归）；Debug 追加在场
    // Debug 菜单在场
    let debug_menu = menus
        .iter()
        .find(|m| m.name.as_ref() == "Debug")
        .expect("Debug 菜单在场 (debug 构建)");
    // 节标题 → 菜单项 (注册表 → 菜单内容)
    assert!(
        debug_menu.items.iter().any(|item| matches!(
            item,
            OwnedMenuItem::Action { name, .. } if name == "Test Menu Section"
        )),
        "注册表 section 应产出 Debug 菜单项"
    );
}

/// task 6.3: 菜单项 action → `cx.on_action` 全局监听 → 5.1 开签入口。
///
/// 整块随 `crate::debug` 门控 (`OpenDebugSection`/`register` release 不存在,
/// `cargo test --release` 下不编译)。注册表进程全局 — 独立 id, 断言"命中"。
#[cfg(debug_assertions)]
mod dispatch_tests {
    use super::*;
    use crate::debug::{DebugSection, register};
    use gpui_kit::base::dock::PanelId;
    use gpui_kit::component::dock::DockPlacement;
    use gpui_kit::{AnyView, Context, Entity, IntoElement, ParentElement, Render, Window, div};

    /// 测试用 section 视图 (panel_tests StubSection 同款, 本地副本)。
    struct MenuStubSection;

    impl Render for MenuStubSection {
        fn render(&mut self, _window: &mut Window, _cx: &mut Context<Self>) -> impl IntoElement {
            div().child("menu-stub-section-body")
        }
    }

    fn stub_factory(
        _: &'static str,
        cx: &mut App,
        _: gpui_kit::WeakEntity<TerminalApp>,
    ) -> AnyView {
        cx.new(|_| MenuStubSection).into()
    }

    /// 中心 tab 组 (panel_tests center_tabs 同款副本) — 签是否真进中心槽。
    fn center_tabs(cx: &mut TestAppContext, app: &Entity<TerminalApp>) -> Vec<PanelId> {
        cx.update(|cx| {
            let app = app.read(cx);
            let area = app.dock_area.read(cx);
            let tree = area.layout(DockPlacement::Center).expect("center 槽在场");
            let mut panels = Vec::new();
            tree.root().walk(&mut |node| {
                if let gpui_kit::base::dock::layout::PaneRef::Tabs { panels: ps, .. } = node.kind()
                {
                    if panels.is_empty() {
                        panels = ps.to_vec();
                    }
                }
            });
            panels
        })
    }

    #[gpui_kit::test]
    fn debug_menu_item_opens_section_tab(cx: &mut TestAppContext) {
        register(DebugSection {
            id: "test::menu-open",
            title: "Test Menu Open",
            factory: stub_factory,
        });

        let (handle, app) = open_app(cx);
        let _ = render(handle, cx);

        // 激活窗口 — 监听体读 active_window, 菜单派发走活动窗口路径
        cx.update_window(handle, |_, window, _| window.activate_window())
            .expect("activate");

        // 模拟点击菜单项: 平台 on_app_menu_action 回调 → cx.dispatch_action
        // (与真实点击同一接缝 — 仅平台原生点击本身无法无头驱动)
        cx.update(|cx| {
            cx.dispatch_action(&crate::debug::OpenDebugSection {
                id: "test::menu-open".to_string(),
            })
        });
        cx.run_until_parked();
        let _ = render(handle, cx); // 泵帧: defer effect flush + 新签渲染

        // 5.1 入口命中 (dedup 表登记) + 签真进了中心槽 (非只记表)
        let section_panel = cx.update(|cx| {
            app.read(cx)
                .tab_panel_id(
                    view_model_layer::TabKind::DebugSection,
                    "test::menu-open",
                    cx,
                )
                .expect("菜单项 action → 开签入口命中")
        });
        let panels = center_tabs(cx, &app);
        assert!(
            panels.contains(&section_panel),
            "section 签应在中心槽 (签打开)"
        );
    }

    /// task 8.1: 装配期注册 (design D11) — debug 构建启动后 Debug 菜单
    /// 列出内置两节, 依次开签正常 (菜单项 action → 6.3 分发 → 5.1 入口
    /// → 中心槽依次尾插在 console 后)。
    #[gpui_kit::test]
    fn builtin_sections_listed_and_open_in_turn(cx: &mut TestAppContext) {
        // open_app = 真实装配链: TerminalApp::new → register_builtin →
        // menu::install (注册表先于菜单构建 — D11 顺序)。
        let (handle, app) = open_app(cx);

        let menus = cx.update(|cx| cx.get_menus()).expect("菜单已安装");
        let debug_menu = menus
            .iter()
            .find(|m| m.name.as_str() == "Debug")
            .expect("Debug 菜单在场 (debug 构建)");
        // embed group4：term-rate section 随网格渲染层删除（诊断面板只余
        // pipeline/lua/cpp 等非渲染 section）。
        let title = "threads/pipeline";
        assert!(
            debug_menu.items.iter().any(|item| matches!(
                item,
                OwnedMenuItem::Action { name, .. } if name == title
            )),
            "内置 section 应列出在 Debug 菜单: {title}"
        );

        // 激活窗口 — 菜单 action 派发走活动窗口路径 (6.3 同款)
        cx.update_window(handle, |_, window, _| window.activate_window())
            .expect("activate");

        // 依次开签: 菜单项 action → 6.3 分发 → 5.1 入口
        let mut opened = Vec::new();
        // embed group4：term-rate section 随网格层删除
        let id = "threads-pipeline";
        cx.update(|cx| cx.dispatch_action(&crate::debug::OpenDebugSection { id: id.to_string() }));
        cx.run_until_parked();
        let _ = render(handle, cx); // 泵帧: defer flush + 新签渲染
        opened.push(
            cx.update(|cx| {
                app.read(cx)
                    .tab_panel_id(view_model_layer::TabKind::DebugSection, id, cx)
                    .expect("开签命中标记 (账本)")
            }),
        );

        // 中心槽 = [console, threads] — 依次尾插且顺序正确
        let console = cx.update(|cx| PanelId::from(app.read(cx).console_surface.entity_id()));
        let mut expected = vec![console];
        expected.extend(opened);
        assert_eq!(center_tabs(cx, &app), expected, "依次开签尾插且顺序正确");
    }
}

/// change add-lua-language-service 3.2 + spec *Debug menu lists a lua-index
/// section*: debug 构建 Debug 菜单列出 `lua-index` 节 (注册表 → 菜单链路)。
#[cfg(debug_assertions)]
#[gpui_kit::test]
fn debug_menu_lists_lua_index(cx: &mut TestAppContext) {
    let (_handle, _app) = open_app(cx); // TerminalApp::new → register_builtin → 菜单构建
    let menus = cx.update(|cx| cx.get_menus()).expect("菜单已安装");
    let debug_menu = menus
        .iter()
        .find(|m| m.name.as_str() == "Debug")
        .expect("Debug 菜单在场 (debug 构建)");
    assert!(
        debug_menu.items.iter().any(|item| matches!(
            item,
            OwnedMenuItem::Action { name, .. } if name == "lua-index"
        )),
        "Debug 菜单须列出 lua-index 节 (spec: Debug menu lists a lua-index section)"
    );
}

/// change add-lua-language-service 3.2 + spec *Section appears only in debug
/// builds*: release 下注册表随 `crate::debug` 整体消失 — 任何菜单不得出现
/// `lua-index` 项 (Debug 菜单本身也不存在, 由下个测试覆盖)。
/// 仅 `cargo test --release` 编译 (debug_assertions 关)。
#[cfg(not(debug_assertions))]
#[gpui_kit::test]
fn release_menus_have_no_lua_index(cx: &mut TestAppContext) {
    let (_handle, _app) = open_app(cx);
    let menus = cx.update(|cx| cx.get_menus()).expect("菜单已安装");
    for menu in &menus {
        assert!(
            !menu.items.iter().any(|item| matches!(
                item,
                OwnedMenuItem::Action { name, .. } if name == "lua-index"
            )),
            "release 菜单 {} 不得含 lua-index 项 (spec: Section appears only in debug builds)",
            menu.name
        );
    }
}

/// task 8.2 + spec *No Debug menu in release*: release 构建菜单栏无 Debug
/// 菜单, Edit/Copy 仍在 (design D6 常驻)。仅 `cargo test --release`
/// 编译 (debug_assertions 关) — debug 测试构建里 Debug 菜单本就在场,
/// 反向断言会失败。
#[cfg(not(debug_assertions))]
#[gpui_kit::test]
fn release_menu_has_no_debug_and_keeps_edit_copy(cx: &mut TestAppContext) {
    let (_handle, _app) = open_app(cx);
    let menus = cx.update(|cx| cx.get_menus()).expect("菜单已安装");
    assert!(
        !menus.iter().any(|m| m.name.as_str() == "Debug"),
        "release 菜单不得有 Debug (spec: No Debug menu in release)"
    );
    let edit = menus
        .iter()
        .find(|m| m.name.as_str() == "Edit")
        .expect("Edit 菜单仍在 (design D6 常驻)");
    assert!(
        edit.items.iter().any(|item| matches!(
            item,
            OwnedMenuItem::Action { name, .. } if name == "Copy"
        )),
        "Edit/Copy 仍在 (spec: release 菜单栏含 Copy)"
    );
}

/// GlobalState 快照 (菜单名, action 项名列表) — 非 Action 项（分隔线/子菜单）
/// 不参与顺序断言。
fn global_menus(cx: &mut TestAppContext) -> Vec<(String, Vec<String>)> {
    cx.update(|cx| {
        gpui_kit::base::GlobalState::global(cx)
            .app_menus()
            .iter()
            .map(|m| {
                (
                    m.name.to_string(),
                    m.items
                        .iter()
                        .filter_map(|i| match i {
                            OwnedMenuItem::Action { name, .. } => Some(name.clone()),
                            _ => None,
                        })
                        .collect(),
                )
            })
            .collect()
    })
}

fn menu_names(s: &[(String, Vec<String>)]) -> Vec<&str> {
    s.iter().map(|(n, _)| n.as_str()).collect()
}

fn menu_items<'a>(s: &'a [(String, Vec<String>)], name: &str) -> &'a [String] {
    &s.iter()
        .find(|(n, _)| n == name)
        .unwrap_or_else(|| panic!("{name} 菜单在场"))
        .1
}

/// win-in-window-app-menu-bar task 3.1 (design D3): 统一重建函数两步通路 ——
/// 先 `set_app_menus` 喂 GlobalState, 再 `AppMenuBar::reload`。
///
/// 断言 ① 源变化后第一次重建让 GlobalState **内容更新**;
/// 断言 ② 第二次重建**不改变已有项的顺序**。
///
/// 注册表是**进程全局**的（与 panel_tests / dispatch_tests 并发共享）,
/// `register` 只追加或同 id 原地覆盖 → 已有项的顺序与内容恒定。故用
/// **前缀**断言而非全等: 并发注册只会往后追加, 打不破前缀; 全等断言
/// 会被并发追加打 flake。
#[cfg(debug_assertions)]
#[gpui_kit::test]
fn rebuild_menus_updates_content_then_keeps_order(cx: &mut TestAppContext) {
    /// 只建菜单、不打开 section — 本测试不碰视图工厂
    fn probe_factory(
        _: &'static str,
        _: &mut gpui_kit::App,
        _: gpui_kit::WeakEntity<TerminalApp>,
    ) -> gpui_kit::AnyView {
        unimplemented!("本测试只重建菜单, 不打开 section")
    }

    let (_handle, app) = open_app(cx);

    // 源侧变化: 注册新 section。GlobalState 此刻仍是 install 时的旧快照
    crate::debug::register(crate::debug::DebugSection {
        id: "test::rebuild-probe",
        title: "Rebuild Probe",
        factory: probe_factory,
    });
    assert!(
        !global_menus(&mut *cx)
            .iter()
            .any(|(_, items)| items.iter().any(|i| i == "Rebuild Probe")),
        "注册后重建前 GlobalState 应仍是旧快照 (否则下面的内容更新断言无意义)"
    );

    // ① 第一次重建 → 内容更新
    app.update(cx, |app, cx| app.rebuild_menus(cx));
    let first = global_menus(cx);
    assert_eq!(
        menu_names(&first),
        vec!["Edit", "View", "Debug"],
        "菜单序列 = build() 产出 (design D6: Edit 常驻 + Debug debug-only; add-theme-preference 3.1: View 常驻)"
    );
    let debug1 = menu_items(&first, "Debug").to_vec();
    assert!(
        debug1.iter().any(|i| i == "Rebuild Probe"),
        "第一次重建后新 section 应进 GlobalState, 得 {debug1:?}"
    );

    // ② 第二次重建 → 已有项顺序不变 (前缀)
    app.update(cx, |app, cx| app.rebuild_menus(cx));
    let second = global_menus(cx);
    let debug2 = menu_items(&second, "Debug");
    assert!(
        debug2.starts_with(&debug1),
        "第二次重建不得改变已有项顺序:\n  before = {debug1:?}\n  after  = {debug2:?}"
    );
    assert_eq!(
        menu_items(&second, "View"),
        menu_items(&first, "View"),
        "Edit/Copy 不受 Debug 注册影响"
    );
}

/// 打开下标 ix 的菜单（popup 未开时点击 menu-bar 项 + 泵帧）。
/// `cfg(not(macos))`: 窗口内 popup 仅非 macOS 存在 (macOS 走原生
/// set_menus) — 调用方全部同门控, 避免 macOS never-used 警告 (D3)。
#[cfg(not(target_os = "macos"))]
fn open_menu_at(cx: &mut TestAppContext, handle: AnyWindowHandle, ix: usize) {
    let is_open = cx
        .update_window(handle, |_, window, _cx| {
            window.try_find("popup-menu").is_some()
        })
        .expect("query popup");
    if !is_open {
        cx.update_window(handle, |_, window, cx| window.within(ix).click("menu", cx))
            .expect("click menu-bar item");
        cx.run_until_parked();
        render(handle, cx);
    }
}

/// 打开 Edit 菜单, 断言 popup 内 Copy 项在场; 返回 popup 是否开着。
///
/// 「未开会 panic」本身就是菜单没开的信号 —— `find_by_label` 找不到即报
/// missing accessible label, 不用另设布尔。
#[cfg(not(target_os = "macos"))]
fn open_edit_menu(cx: &mut TestAppContext, handle: AnyWindowHandle) -> bool {
    open_menu_at(cx, handle, 0);
    cx.update_window(handle, |_, window, _cx| {
        assert!(
            window.try_find_by_label("Copy").is_some(),
            "popup 应含 Copy 项 (未开时 find_by_label 会 panic, 故兼证菜单已开)"
        );
        window.try_find("popup-menu").is_some()
    })
    .expect("query popup after open")
}

/// Copy 项的灰显**源值** — 读 `GlobalState` 的 `OwnedMenuItem::Action.disabled`。
///
/// **为什么不读 popup 项的 a11y `disabled()`**: `MenuItemElement::render`
/// 只写 `role`/`aria_label`/`aria_selected`/`aria_toggled`, **不把
/// `disabled` 写进 a11y node** (`self.disabled` 只控 hover/click 分支与前景色)
/// —— gpui-component 0.9.0 的观测盲区, `find_by_label("Copy").disabled()`
/// 恒 `None`, 与灰不灰无关。
///
/// 源值即渲染值: `PopupMenu::with_menu_items` 把该 `disabled` **逐字**拷进
/// popup 项 (popup_menu.rs:811-817), 无二次计算。
fn copy_disabled(cx: &mut TestAppContext) -> bool {
    cx.update(|cx| {
        gpui_kit::base::GlobalState::global(cx)
            .app_menus()
            .iter()
            .find(|m| m.name.as_str() == "Edit")
            .expect("Edit 菜单在 GlobalState 内")
            .items
            .iter()
            .find_map(|item| match item {
                OwnedMenuItem::Action { name, disabled, .. } if name == "Copy" => Some(*disabled),
                _ => None,
            })
            .expect("Copy 项在 Edit 菜单内")
    })
}

/// win-in-window-app-menu-bar task 3.2 (spec 场景: Copy item enabled state
/// follows selection changes): Copy 灰显只随**选区**翻转, 且重建不打乱
/// 菜单/菜单项顺序 (spec: Rebuild preserves unchanged items)。
///
/// 观测口径分两半 (见 helper 文档):
/// - **菜单真的开了 + Copy 项在场** → `open_edit_menu` (popup a11y);
/// - **灰显值** → `copy_disabled` (GlobalState 源, `with_menu_items` 逐字拷
///   进 popup) — gpui-component 的 MenuItemElement 不把 `disabled` 写进
///   a11y node, 故 popup 侧的 `.disabled()` 恒 None, 不能作断言依据。
#[gpui_kit::test]
fn copy_disabled_follows_selection(cx: &mut TestAppContext) {
    use crate::app::tests::{inject_test_workspace, write_restore_stub};
    use gpui_kit::base::TextSelection;
    use gpui_kit::{
        MouseButton, MouseDownEvent, MouseMoveEvent, MouseUpEvent, PlatformInput, point, px,
    };
    use std::time::{Duration, Instant};

    // embed group5 换底座：灰显源 = 框架窗口选区 `TextSelection`（spec:
    // Copy disabled without a selection）。选区由真实拖选建立（组件消息
    // 文本是 SelectableText 参与者）—— 旧 `t.selection` 字段随旧层删除。
    cx.executor().allow_parking();
    let (handle, app) = open_app(cx);
    let ws = std::env::temp_dir().join(format!("menu-dis-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&ws);
    std::fs::create_dir_all(&ws).unwrap();
    app.update(cx, |app, _cx| {
        inject_test_workspace(app, "copy-dis");
    });
    let root = std::env::temp_dir().join(format!(
        "menu-dis-root-{}-{}",
        std::process::id(),
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos()
    ));
    std::fs::create_dir_all(&root).unwrap();
    let stub = write_restore_stub(&root, "cd", 1, false);
    std::fs::write(root.join(".rpc_bin"), stub.to_str().unwrap()).unwrap();
    let _ = crate::service_layer::test_sessions::create_session(cx, &app, &root);
    let deadline = Instant::now() + Duration::from_secs(5);
    while cx.update(|cx| app.read(cx).console_surface.read(cx).components.len()) < 1 {
        cx.run_until_parked();
        app.update(cx, |app, cx| app.poll_sessions(cx));
        assert!(Instant::now() < deadline, "组件未挂载");
        std::thread::sleep(Duration::from_millis(20));
    }
    let _ = render(handle, cx);

    let first = global_menus(cx);
    let baseline = menu_names(&first).to_vec();
    #[cfg(debug_assertions)]
    assert_eq!(
        baseline,
        vec!["Edit", "View", "Debug"],
        "debug 构建菜单序列 = Edit/View 常驻 + Debug (design D5/D6 + add-theme-preference 3.1)"
    );
    #[cfg(not(debug_assertions))]
    assert_eq!(
        baseline,
        vec!["Edit", "View"],
        "release 构建不得含 Debug 菜单 (design D5); View 恒常驻 (3.1)"
    );

    // ① 无选区 → Copy 灰显（Copy 项在场由 copy_disabled 的 expect 钉住；
    // popup 开合机制留 cfg(not(macos)) 的既有测试，本测核心链全平台跑）
    assert!(
        copy_disabled(cx),
        "无选区 Copy 应灰显 (spec: Copy disabled without a selection)"
    );

    // ② 真实拖选（消息文本 bounds 内 hover→down→move×2→up，上游选区
    // spike 同口径）→ 窗口选区建立 → 灰显翻转 → 重建
    let hit = cx
        .update_window(handle, |_, window, _| {
            gpui_kit::base::test_support::texts(window)
                .iter()
                .find(|t| t.text().contains("q0") || t.text().contains("a0"))
                .map(|t| t.bounds())
        })
        .expect("locate text");
    let b = hit.expect("组件消息文本应已渲染");
    let from = point(b.origin.x + px(2.), b.origin.y + b.size.height * 0.5);
    let to = point(
        (b.origin.x + b.size.width - px(2.)).max(b.origin.x + px(20.)),
        b.origin.y + b.size.height * 0.5,
    );
    let mods = gpui_kit::Modifiers::default();
    cx.update_window(handle, |_, window, cx| {
        let _ = window.dispatch_event(
            PlatformInput::MouseMove(MouseMoveEvent {
                position: from,
                pressed_button: None,
                modifiers: mods,
            }),
            cx,
        );
        let _ = window.dispatch_event(
            PlatformInput::MouseDown(MouseDownEvent {
                button: MouseButton::Left,
                position: from,
                modifiers: mods,
                click_count: 1,
                first_mouse: true,
            }),
            cx,
        );
        for k in [0.5f32, 1.0] {
            let mid = point(from.x + (to.x - from.x) * k, from.y + (to.y - from.y) * k);
            let _ = window.dispatch_event(
                PlatformInput::MouseMove(MouseMoveEvent {
                    position: mid,
                    pressed_button: Some(MouseButton::Left),
                    modifiers: mods,
                }),
                cx,
            );
        }
        let _ = window.dispatch_event(
            PlatformInput::MouseUp(MouseUpEvent {
                button: MouseButton::Left,
                position: to,
                modifiers: mods,
                click_count: 1,
            }),
            cx,
        );
    })
    .expect("dispatch drag");
    cx.run_until_parked();
    let _ = render(handle, cx);
    let sel = cx
        .update_window(handle, |_, window, cx| {
            TextSelection::selected_text(window, cx)
        })
        .expect("read selection");
    assert!(!sel.trim().is_empty(), "拖选应建立窗口选区, 得 {sel:?}");
    assert!(
        !copy_disabled(cx),
        "有选区 Copy 应可用 (spec: Copy enabled with an active selection)"
    );

    // ③ 清选区（点击收拢选区 → selected_text 空）→ 再次翻转 → 灰显
    cx.update_window(handle, |_, window, cx| {
        let _ = window.dispatch_event(
            PlatformInput::MouseDown(MouseDownEvent {
                button: MouseButton::Left,
                position: to,
                modifiers: mods,
                click_count: 1,
                first_mouse: true,
            }),
            cx,
        );
        let _ = window.dispatch_event(
            PlatformInput::MouseUp(MouseUpEvent {
                button: MouseButton::Left,
                position: to,
                modifiers: mods,
                click_count: 1,
            }),
            cx,
        );
    })
    .expect("click clear");
    cx.run_until_parked();
    let _ = render(handle, cx);
    assert!(copy_disabled(cx), "清选区 Copy 应再次灰显");

    // ④ 全程菜单与已有项顺序不变 (spec: Rebuild preserves unchanged items)
    // 前缀口径（Debug 注册表进程全局、并发只追加 —— 见 rebuild_menus_...）。
    let last = global_menus(cx);
    assert!(
        menu_names(&last).starts_with(&baseline),
        "重建不得打乱已有项顺序:\n  before = {baseline:?}\n  after  = {:?}",
        menu_names(&last)
    );
    let _ = std::fs::remove_dir_all(&root);
    let _ = std::fs::remove_dir_all(&ws);
}

/// fix-nonmacos-embed-test-compile task 1.2（原 win-in-window task 3.3 移植）:
/// 验证选区变化的 notify 经祖先标脏链使 `TerminalApp::render` 自动重跑并
/// 推进 GlobalState (design Risks: render 是 memoized 的, 未必每次重跑)。
///
/// **本测试在选区建立后不调 `render()`、也不开菜单** —— `run_until_parked`
/// 之外无任何绘制推进, 画面只能来自拖选 notify 标脏后的重渲。
///
/// 移植要点 (design D1/D3): 旧 `t.selection = CellRange` 直赋随旧渲染层
/// 删除 (窗口选区无公开 setter) → 改真实拖选建立; 会话流换现行绿色模板
/// (`write_restore_stub` + `.rpc_bin` + `create_session`)。观测点不变:
/// `copy_disabled` (GlobalState) 只在 `TerminalApp::render` 的
/// `rebuild_menus` 更新 —— 不重跑就不会变。**去 cfg 全平台跑**: 观测面
/// 与平台无关, 且本机编译即死符号清除的证明 (design D5)。
#[gpui_kit::test]
fn render_reruns_on_selection_change_without_manual_render(cx: &mut TestAppContext) {
    use crate::app::tests::{drag_select, inject_test_workspace, write_restore_stub};
    use gpui_kit::{point, px};
    use std::time::{Duration, Instant};

    cx.executor().allow_parking();
    let (handle, app) = open_app(cx);
    app.update(cx, |app, _cx| {
        inject_test_workspace(app, "notify-chain");
    });
    let root = std::env::temp_dir().join(format!(
        "notify-chain-root-{}-{}",
        std::process::id(),
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos()
    ));
    std::fs::create_dir_all(&root).unwrap();
    let stub = write_restore_stub(&root, "cd", 1, false);
    std::fs::write(root.join(".rpc_bin"), stub.to_str().unwrap()).unwrap();
    let _ = crate::service_layer::test_sessions::create_session(cx, &app, &root);
    let deadline = Instant::now() + Duration::from_secs(5);
    while cx.update(|cx| app.read(cx).console_surface.read(cx).components.len()) < 1 {
        cx.run_until_parked();
        app.update(cx, |app, cx| app.poll_sessions(cx));
        assert!(Instant::now() < deadline, "组件未挂载");
        std::thread::sleep(Duration::from_millis(20));
    }
    let _ = render(handle, cx); // 首帧 (无选区 → 灰显)

    assert!(copy_disabled(cx), "前置: 无选区, Copy 应已灰显");

    // 选区建立: 真实拖选 (框架建选区 → notify), **不 render、不开菜单**
    let hit = cx
        .update_window(handle, |_, window, _| {
            gpui_kit::base::test_support::texts(window)
                .iter()
                .find(|t| t.text().contains("q0") || t.text().contains("a0"))
                .map(|t| t.bounds())
        })
        .expect("locate text");
    let b = hit.expect("组件消息文本应已渲染");
    let from = point(b.origin.x + px(2.), b.origin.y + b.size.height * 0.5);
    let to = point(
        (b.origin.x + b.size.width - px(2.)).max(b.origin.x + px(20.)),
        b.origin.y + b.size.height * 0.5,
    );
    drag_select(handle, cx, from, to);
    cx.run_until_parked();

    assert!(
        !copy_disabled(cx),
        "拖选 notify 应使 TerminalApp::render 重跑并重建菜单 (design Risks 末条); \
         若此处失败 = 祖先标脏链断了, 需在选区变化处补 TerminalApp 显式 notify"
    );
    let _ = std::fs::remove_dir_all(&root);
}

/// fix-nonmacos-embed-test-compile task 1.3（原 win-in-window task 3.4
/// 移植, spec 场景: Focus outside the console does not disable Copy）:
/// 灰显判定**只看选区, 焦点不参与**。
///
/// **对照重设计 (design D2)**: 旧反向对照 `is_action_available(&TerminalCopy)
/// == false` 已失效 —— 新架构 Copy 监听在 Root 根节点 (gpui-base
/// `on_action_copy`), 对任意焦点都在派发路径上, `is_action_available`
/// 恒真、无区分度。新对照 = 测试内自带翻转: ① 前置无选区 → 灰 (钉住
/// 灰显可为真, 断言非恒假) → ② 拖选 → 亮 (读数是活的) → ③ 焦点外移
/// **仍亮** (场景本体; 任何"灰显加焦点门"的回退都在此失败)。
///
/// popup 开合尾段保留 `cfg(not(macos))`: 窗口内 popup 仅非 macOS 存在
/// (macOS 走原生 set_menus), 走 GlobalState → popup 快照的递送链 (design
/// D3)。代价 (原 design D2 已接受): 焦点在侧栏 + 有选区时菜单显示可用,
/// 点下去路径上无 console 监听 → 静默无操作; `handle_copy` 无选区即返回,
/// 不会误写剪贴板。
#[gpui_kit::test]
fn focus_outside_console_does_not_disable_copy(cx: &mut TestAppContext) {
    use crate::app::tests::{drag_select, inject_test_workspace, write_restore_stub};
    use gpui_kit::{point, px};
    use std::time::{Duration, Instant};

    cx.executor().allow_parking();
    let (handle, app) = open_app(cx);
    app.update(cx, |app, _cx| {
        inject_test_workspace(app, "focus-out");
    });
    let root = std::env::temp_dir().join(format!(
        "focus-out-root-{}-{}",
        std::process::id(),
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos()
    ));
    std::fs::create_dir_all(&root).unwrap();
    let stub = write_restore_stub(&root, "cd", 1, false);
    std::fs::write(root.join(".rpc_bin"), stub.to_str().unwrap()).unwrap();
    let _ = crate::service_layer::test_sessions::create_session(cx, &app, &root);
    let deadline = Instant::now() + Duration::from_secs(5);
    while cx.update(|cx| app.read(cx).console_surface.read(cx).components.len()) < 1 {
        cx.run_until_parked();
        app.update(cx, |app, cx| app.poll_sessions(cx));
        assert!(Instant::now() < deadline, "组件未挂载");
        std::thread::sleep(Duration::from_millis(20));
    }
    let _ = render(handle, cx);

    // ① 前置: 无选区 → 灰 (钉住灰显可为真 — 断言非恒假)
    assert!(copy_disabled(cx), "前置: 无选区 Copy 应灰显");

    // ①b popup 快照段 (仅非 macOS): **无选区稳定态**开 Edit popup。有选区
    // 时首点菜单栏会清选区 → 灰显翻转 → rebuild_menus → AppMenuBar::
    // reload 清 selected_index → 刚开的 popup 秒关 (Windows 实测闪关,
    // kit reload 语义; 该段在 cfg 门内历史上任何平台都没跑过) —— 故
    // popup 只在稳定态开; spec 核心 (焦点在外不禁用 Copy) 由下方 ②③ 的
    // GlobalState 断言承载。
    #[cfg(not(target_os = "macos"))]
    {
        assert!(open_edit_menu(cx, handle), "无选区稳定态 Edit 菜单应能打开");
        assert!(
            copy_disabled(cx),
            "popup 快照同源: popup 开启时 GlobalState 读数 = 无选区灰显"
        );
        cx.update_window(handle, |_, window, cx| window.press("escape", cx))
            .expect("escape 关 popup");
        cx.run_until_parked();
        let _ = render(handle, cx);
        assert!(
            cx.update_window(handle, |_, window, _cx| {
                window.try_find("popup-menu").is_none()
            })
            .expect("query popup after escape"),
            "escape 应关掉 popup"
        );
    }

    // ② 拖选 → 亮 (灰→亮翻转: 读数是活的)
    let hit = cx
        .update_window(handle, |_, window, _| {
            gpui_kit::base::test_support::texts(window)
                .iter()
                .find(|t| t.text().contains("q0") || t.text().contains("a0"))
                .map(|t| t.bounds())
        })
        .expect("locate text");
    let b = hit.expect("组件消息文本应已渲染");
    let from = point(b.origin.x + px(2.), b.origin.y + b.size.height * 0.5);
    let to = point(
        (b.origin.x + b.size.width - px(2.)).max(b.origin.x + px(20.)),
        b.origin.y + b.size.height * 0.5,
    );
    drag_select(handle, cx, from, to);
    let _ = render(handle, cx);
    assert!(
        !copy_disabled(cx),
        "前置: 有选区 + 焦点在 console, Copy 应可用"
    );

    // ③ 焦点移至 solution-overview 面板 (程序化 — 不经鼠标, console 不收焦)
    let overview_focus = cx.update(|cx| app.read(cx).solution_overview.read(cx).focus_handle(cx));
    cx.update_window(handle, |_, window, cx| overview_focus.focus(window, cx))
        .expect("focus solution-overview");
    let _ = render(handle, cx);

    // 场景本体: 焦点在外, 灰显仍只看选区 → 不禁用
    assert!(
        !copy_disabled(cx),
        "焦点不参与灰显判定 (spec: Focus outside the console does not disable Copy)"
    );

    let _ = std::fs::remove_dir_all(&root);
}

/// win-in-window-app-menu-bar task 5.1 (spec: Menu content rebuild on change):
/// 启动后 `debug::register` 新 section → 走 **3.1 的同一重建函数** → 帧内
/// Debug 菜单列出该项, 且 `Edit`/`Debug` 顺序不变。
///
/// **补的是 3.1 未覆盖的后半段链路**: 3.1 断言到 `GlobalState` 为止, 本测试
/// 一路打到 popup 渲染 —— `GlobalState` → `AppMenuBar::reload` → `AppMenu`
/// 快照 → `PopupMenu::with_menu_items` → a11y label。
///
/// **含负向段 (证明 rebuild 必需而非碰巧)**: `AppMenu.menu` 是 `reload()`
/// 时刻从 GlobalState 拷的快照, popup 构建读该快照 —— 故注册后**不** rebuild
/// 时 popup 必不含新项; rebuild 后 `reload()` 会把 `selected_index` 清成
/// `None` (design D3 记录的行为) 自动关掉 popup, 重开即可看到新项。
#[cfg(debug_assertions)]
#[cfg(not(target_os = "macos"))]
#[gpui_kit::test]
fn register_then_rebuild_shows_section_in_debug_menu(cx: &mut TestAppContext) {
    /// 只建菜单、不打开 section — 本测试不碰视图工厂
    fn never_opened(_: &'static str, _: &mut gpui_kit::Context<TerminalApp>) -> gpui_kit::AnyView {
        unimplemented!("本测试只重建菜单, 不打开 section")
    }

    const TITLE: &str = "Registry Rebuild Probe";
    let (handle, app) = open_app(cx);
    render(handle, cx);

    let first = global_menus(cx);
    let baseline = menu_names(&first).to_vec();
    assert_eq!(
        baseline,
        vec!["Edit", "View", "Debug"],
        "菜单序列 = build() 产出 (design D5 + add-theme-preference 3.1: View 常驻)"
    );

    // 启动后注册 — 尚未 rebuild
    crate::debug::register(crate::debug::DebugSection {
        id: "test::registry-rebuild",
        title: TITLE,
        factory: never_opened,
    });

    // 负向: popup 快照是 reload 时刻的, 不含新 section
    // (menu 栏序: Edit=0, View=1, Debug=2 — add-theme-preference 3.1)
    open_menu_at(cx, handle, 2);
    assert!(
        cx.update_window(handle, |_, window, _| window
            .try_find_by_label(TITLE)
            .is_none())
            .expect("query"),
        "未 rebuild 时 popup 不应含新 section (AppMenu 缓存 reload 时刻快照)"
    );

    // 走 3.1 的同一重建函数 → reload() 清 selected_index → popup 自动关
    app.update(cx, |app, cx| app.rebuild_menus(cx));
    render(handle, cx);
    assert!(
        cx.update_window(handle, |_, window, _| window
            .try_find("popup-menu")
            .is_none())
            .expect("query"),
        "rebuild 应经 reload() 关掉开着的 popup (design D3)"
    );

    // 正向: 重开 Debug 菜单 → 新 section 帧级可见 (Debug = index 2)
    open_menu_at(cx, handle, 2);
    assert!(
        cx.update_window(handle, |_, window, _| window
            .try_find_by_label(TITLE)
            .is_some())
            .expect("query"),
        "重建后 Debug 菜单应列出新 section (spec: Registered section appears in the menu)"
    );

    // 菜单顺序不变 (spec: Rebuild preserves unchanged items)
    let last = global_menus(cx);
    assert_eq!(menu_names(&last).to_vec(), baseline, "重建不得改变菜单序列");
    assert_eq!(
        menu_items(&last, "View"),
        menu_items(&first, "View"),
        "Edit/Copy 项不得变"
    );
}

/// change add-missive-service 5.3 (specs/app-menu-bar delta): View 菜单含
/// Assets / Missives 项（release 常驻；Launcher 期无 View 菜单）。
#[test]
fn view_menu_carries_right_slot_items() {
    use crate::theme_preference::ThemePreference;

    let menus: Vec<OwnedMenu> = super::build(false, ThemePreference::System)
        .into_iter()
        .map(|m| m.owned())
        .collect();
    let view = menus
        .iter()
        .find(|m| m.name.as_str() == "View")
        .expect("View 菜单在场");
    for expected in ["Assets", "Missives"] {
        assert!(
            view.items.iter().any(|i| {
                matches!(i, OwnedMenuItem::Action { name, .. } if name.as_str() == expected)
            }),
            "View 菜单含 {expected} 项 (spec: right-slot panel items)"
        );
    }
    // 与既有条目共存（Theme / Settings… / Logs 不被替换）。
    for expected in ["Theme", "Settings…", "Logs"] {
        assert!(
            view.items.iter().any(|i| match i {
                OwnedMenuItem::Action { name, .. } => name.as_str() == expected,
                OwnedMenuItem::Submenu(sub) => sub.name.as_str() == expected,
                _ => false,
            }),
            "既有 View 条目 {expected} 仍在场"
        );
    }
}

/// add-core-logging 4.4 (specs/app-menu-bar delta): View 菜单含 Logs 项 —
/// 机制非 debug 专属 (release 常驻), 纯构建直测; Launcher 期无 View 菜单
/// (spec: waits for the main window)。
#[test]
fn view_menu_carries_logs_item() {
    use crate::theme_preference::ThemePreference;

    let menus: Vec<OwnedMenu> = super::build(false, ThemePreference::System)
        .into_iter()
        .map(|m| m.owned())
        .collect();
    let view = menus
        .iter()
        .find(|m| m.name.as_str() == "View")
        .expect("View 菜单在场");
    let has_logs = view
        .items
        .iter()
        .any(|i| matches!(i, OwnedMenuItem::Action { name, .. } if name.as_str() == "Logs"));
    assert!(has_logs, "View 菜单含 Logs 项 (spec: carry a Logs item)");

    let launcher: Vec<OwnedMenu> = crate::menu::build_launcher()
        .into_iter()
        .map(|m| m.owned())
        .collect();
    assert!(
        !launcher.iter().any(|m| m.name.as_str() == "View"),
        "Launcher 期无 View 菜单 (主窗才出现)"
    );
}
