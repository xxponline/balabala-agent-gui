//! 外壳装配：DockArea 三槽（左 workspace-overview | 中心终端 |
//! 右 asset-overview 资产树）。
//!
//! 阶段 C：boot 3 族（Console / AssetTree / Missives）由 shell 在启动期
//! 经已注册 `PanelFactory` 预建并 seed；不再硬编码子系统 view 类型，
//! `App*Host` 全数退役（视图只持注入端口）。

use std::sync::Arc;

use app_core::skeleton::SealedSkeleton;
use app_core::vocab::{PanelKey, PanelKind};
use gpui::gpui_kit::base::dock::PanelId;
use gpui::gpui_kit::component::dock::{DockArea, DockLayout, DockPlacement, DockSkin, PanelHandle};
use gpui::gpui_kit::{App, AppContext, Context, Entity, WeakEntity, Window, px};
use gpui::panel::{BuiltPanel, PanelBuildCtx, PanelFactory};

use crate::app::TerminalApp;
use crate::view::center::surface::BootViews;
use crate::vm::handles::DomainHandles;
use asset_subsystem::view::AssetOverview;
use mcp_subsystem::view::McpPanel;
use missive_subsystem::panel::MissivesPanel;
use workspace_subsystem::view::WorkspaceOverviewPanel;

/// `shell::build` 的产出；含三槽 boot 族的 `BuiltPanel` 与 typed 实体
/// （TerminalApp 既有字段/测试面保真）。
pub struct ShellParts {
    pub dock_area: Entity<DockArea>,
    pub workspace_overview: Entity<WorkspaceOverviewPanel>,
    pub console_surface: Entity<crate::view::console_surface::ConsoleSurface>,
    pub asset_overview: Entity<AssetOverview>,
    pub missives_panel: Entity<MissivesPanel>,
    pub mcp_panel: Entity<McpPanel>,
    pub boot: BootViews,
}

fn build_registered_panel(
    sealed: &SealedSkeleton,
    key: &PanelKey,
    ui: &Arc<dyn app_core::contract::host_ui::HostUiPort>,
    window: &mut Window,
    cx: &mut Context<TerminalApp>,
) -> BuiltPanel {
    let factory = sealed
        .panels()
        .factory_for_key::<dyn PanelFactory>(key)
        .unwrap_or_else(|e| panic!("启动面板工厂缺失: {e}"));
    let app: &mut App = &mut *cx;
    let mut ctx = PanelBuildCtx {
        key,
        window,
        cx: app,
        ui,
    };
    factory
        .build(&mut ctx)
        .unwrap_or_else(|| panic!("启动面板 build 失败: {:?}:{}", key.kind, key.key))
}

fn panel_entity<P: 'static>(built: &BuiltPanel, _cx: &App) -> Entity<P> {
    let handle = PanelHandle::of(&built.view).expect("BuiltPanel.view 必须是 panel_handle 包装");
    handle
        .panel()
        .as_any()
        .downcast_ref::<Entity<P>>()
        .unwrap_or_else(|| panic!("启动面板类型不符: {}", std::any::type_name::<P>()))
        .clone()
}

/// 在 `TerminalApp::new(window, cx, None)` 内调用。
pub fn build(
    weak_app: WeakEntity<TerminalApp>,
    window: &mut Window,
    cx: &mut Context<TerminalApp>,
    handles: &DomainHandles,
    sealed: &Arc<SealedSkeleton>,
) -> ShellParts {
    let (dock_area, skin) = DockSkin::dock_area("main", Some(1), window, cx);
    skin.set_close_button_visible(true, cx);

    let workspace_overview = cx.new(|cx| {
        WorkspaceOverviewPanel::new(
            handles.workspace.clone(),
            handles.sessions.clone(),
            handles.tabs.clone(),
            handles.ui.clone(),
            cx,
        )
    });

    let console_key = PanelKey::new(PanelKind::Console, "main");
    let asset_key = PanelKey::new(PanelKind::AssetTree, "asset");
    let missives_key = PanelKey::new(PanelKind::Missives, "inbox");
    let mcp_key = PanelKey::new(PanelKind::Mcp, "mcp");
    let _ = &weak_app;

    let console_built = build_registered_panel(sealed, &console_key, &handles.ui, window, cx);
    let asset_built = build_registered_panel(sealed, &asset_key, &handles.ui, window, cx);
    let missives_built = build_registered_panel(sealed, &missives_key, &handles.ui, window, cx);
    let mcp_built = build_registered_panel(sealed, &mcp_key, &handles.ui, window, cx);
    let console_surface =
        panel_entity::<crate::view::console_surface::ConsoleSurface>(&console_built, cx);
    let asset_overview = panel_entity::<AssetOverview>(&asset_built, cx);
    let missives_panel = panel_entity::<MissivesPanel>(&missives_built, cx);
    let mcp_panel = panel_entity::<McpPanel>(&mcp_built, cx);

    dock_area.update(cx, |area, cx| {
        area.add_panel_view(
            gpui::gpui_kit::component::dock::panel_handle(workspace_overview.clone()),
            DockPlacement::Left,
            Some(px(240.)),
            window,
            cx,
        );
        area.add_panel_view(
            asset_built.view.clone(),
            DockPlacement::Right,
            Some(px(240.)),
            window,
            cx,
        );
        let asset_panel_id = PanelId::from(asset_overview.entity_id());
        area.add_panel_view(
            missives_built.view.clone(),
            DockPlacement::Right,
            Some(px(240.)),
            window,
            cx,
        );
        area.add_panel_view(
            mcp_built.view.clone(),
            DockPlacement::Right,
            Some(px(240.)),
            window,
            cx,
        );
        area.select_panel(asset_panel_id, window, cx);
        area.set_dock_collapsible(DockPlacement::Left, false, window, cx);
        area.set_center(
            DockLayout::tabs().panel_view(console_built.view.clone(), cx),
            window,
            cx,
        );
    });

    let _ui_ref = handles.ui.clone();
    ShellParts {
        dock_area,
        workspace_overview,
        console_surface,
        asset_overview,
        missives_panel,
        mcp_panel,
        boot: BootViews {
            console: console_built,
            asset: asset_built,
            missives: missives_built,
            mcp: mcp_built,
        },
    }
}

// 右槽面板的 **bin 侧集成测试**（task 5.5 修订）：它驱动
// `TerminalApp::new` / `begin_open` / `request_create_solution` 等二进制
// 类型，crate 依赖不了 ⇒ 留在 `src/` 测「crate 的面板在真实 app 里」。
#[cfg(test)]
#[path = "asset_overview_tests.rs"]
mod asset_overview_tests;

// 书信面板/右槽 tab group 的 bin 侧集成测试（change add-missive-subsystem
// 4.4/5.2/5.3）：驱动 TerminalApp + 真实书信服务。
#[cfg(test)]
#[path = "missives_tests.rs"]
mod missives_tests;
