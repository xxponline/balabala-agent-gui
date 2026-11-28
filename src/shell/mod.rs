//! 外壳装配：DockArea 三槽（左 solution-overview | 中心终端 |
//! 右 asset-overview 资产树）。
//!
//! design D1（采用 gpui-component DockArea）/ D5（左 dock 不可关）/
//! D8（左右槽 title_bar=false; 中槽 console title_bar=true — 2026-11-10
//! 验收追加顶栏常驻, 方案 B）；spike §10.5 关键实证：
//! - **注册必须 `panel_handle` 包装**（`add_panel_view` / `panel_view`）——
//!   裸 entity 绕过 title_bar 判断, 每槽多画 30px 标题栏，
//!   压住 spec 置顶的 `+ new workspace`；
//! - 顺序：先 add（按需建 dock）再 `set_dock_collapsible`（对不存在的
//!   dock 是 no-op）。
//!
//! R3 外壳：`TerminalApp::render` 的外层容器承载本模块产出的 DockArea，
//! 未来 titlebar/状态栏/覆盖层挂同一容器。

use gpui_kit::component::dock::{panel_handle, DockArea, DockLayout, DockPlacement, DockSkin};
use gpui_kit::*;

use crate::app::TerminalApp;
use crate::solution_overview::SolutionOverviewPanel;
use agent_service::terminal::{AgentTerminal, TerminalBus};
use std::sync::Arc;
use asset_service::contract::{AssetKind, TreeSnapshot};
use asset_service::panel::{AssetHost, AssetOverview};
use crate::property_detail_manager::OpenObject;
use std::path::PathBuf;

/// AgentTerminal 出站窄缝的 GUI 实现 (change agent-service design D7):
/// 面板语义 → TerminalApp 控制方法 (ask/tell 由 app 内部走服务消息)。
struct AppTerminalBus {
    app: WeakEntity<TerminalApp>,
}

impl AppTerminalBus {
    fn new(app: WeakEntity<TerminalApp>) -> Arc<Self> {
        Arc::new(Self { app })
    }
}

/// `AssetOverview` 出站窄缝的 GUI 实现 (change asset-service 5.1;
/// 形态对齐上方 `AppTerminalBus` —— 面板只表达语义, 不触 `TerminalApp`)。
struct AppAssetHost {
    app: WeakEntity<TerminalApp>,
}

impl AppAssetHost {
    fn new(app: WeakEntity<TerminalApp>) -> Arc<Self> {
        Arc::new(Self { app })
    }
}

impl AssetHost for AppAssetHost {
    fn right_dock_open(&self, cx: &App) -> bool {
        self.app.upgrade().is_some_and(|app| {
            app.read(cx)
                .dock_area
                .read(cx)
                .is_dock_open(DockPlacement::Right)
        })
    }

    fn asset_view(&self, cx: &App) -> Option<TreeSnapshot> {
        self.app
            .upgrade()?
            .read(cx)
            .service_layer
            .asset_view()
            .cloned()
    }

    fn open_object(&self, path: PathBuf, kind: AssetKind, window: &mut Window, cx: &mut App) {
        let obj = OpenObject { path, kind };
        self.app
            .update(cx, |app, cx| app.open_object(obj, window, cx))
            .ok();
    }

    fn focus_active_center_panel(&self, window: &mut Window, cx: &mut App) {
        self.app
            .update(cx, |app, cx| app.focus_active_center_panel(window, cx))
            .ok();
    }

    fn refresh_assets(&self, cx: &mut App) {
        self.app.update(cx, |app, cx| app.refresh_assets(cx)).ok();
    }

    fn close_right_dock(&self, window: &mut Window, cx: &mut App) {
        self.app
            .update(cx, |app, cx| app.close_right_dock(window, cx))
            .ok();
    }
}

/// `LuaIndexView` 出站窄缝的 GUI 实现 (change lua-language-service-bus
/// task 3.2; 形态对齐上方 `AppAssetHost` —— 读 `service_layer` 镜像、
/// 转 ask, 面板只表达语义)。
///
/// **cfg 门控**: 宿主 trait (`lua_language_service::LuaHost`) 随 view
/// 模块是 debug-only——release 无消费方 (section absent in release)。
#[cfg(debug_assertions)]
pub struct AppLuaHost {
    app: WeakEntity<TerminalApp>,
}

#[cfg(debug_assertions)]
impl AppLuaHost {
    pub fn new(app: WeakEntity<TerminalApp>) -> Arc<Self> {
        Arc::new(Self { app })
    }
}

#[cfg(debug_assertions)]
impl lua_language_service::LuaHost for AppLuaHost {
    fn snapshot(&self, cx: &App) -> Option<lua_language_service::contract::IndexSnapshot> {
        self.app
            .upgrade()?
            .read(cx)
            .service_layer
            .lua_view()
            .cloned()
    }

    fn hits(&self, cx: &App) -> Option<(String, Vec<lua_language_service::SymbolHit>)> {
        self.app
            .upgrade()?
            .read(cx)
            .service_layer
            .lua_hits()
            .cloned()
    }

    fn set_roots(&self, roots: Vec<PathBuf>, cx: &mut App) {
        // 同步失败已在 submit 内点名 notice (spec: naming the operation);
        // 受理回执由 pump 配对。
        let _ = self
            .app
            .update(cx, |app, _| app.service_layer.submit_lua_set_roots(roots));
    }

    fn search(&self, query: String, cx: &mut App) {
        // search 失败静默 (spec: no error is shown)。
        let _ = self.app.update(cx, |app, _| {
            let _ = app.service_layer.submit_lua_search(query);
        });
    }
}

/// change cpp-language-service 4.2: cpp-index section 的宿主窄缝实现。
/// **cfg 门控**: 宿主 trait (`cpp_language_service::CppHost`) 随 view
/// 模块 debug-only——release 无消费方 (section absent in release)。
#[cfg(debug_assertions)]
pub struct AppCppHost {
    app: WeakEntity<TerminalApp>,
}

#[cfg(debug_assertions)]
impl AppCppHost {
    pub fn new(app: WeakEntity<TerminalApp>) -> Arc<Self> {
        Arc::new(Self { app })
    }
}

#[cfg(debug_assertions)]
impl cpp_language_service::CppHost for AppCppHost {
    fn snapshot(&self, cx: &App) -> Option<cpp_language_service::contract::IndexSnapshot> {
        self.app
            .upgrade()?
            .read(cx)
            .service_layer
            .cpp_view()
            .cloned()
    }

    fn hits(&self, cx: &App) -> Option<(String, Vec<cpp_language_service::SymbolHit>)> {
        self.app
            .upgrade()?
            .read(cx)
            .service_layer
            .cpp_hits()
            .cloned()
    }

    fn set_roots(&self, roots: Vec<PathBuf>, cx: &mut App) {
        // workspace 随 ask 携带 (design D10 — 服务据此读配置); 同步失败
        // 已在 submit 内点名 notice (spec: naming the operation)。
        let ws = self
            .app
            .upgrade()
            .and_then(|a| a.read(cx).workspace.as_ref().map(|w| w.path.clone()));
        let _ = self
            .app
            .update(cx, |app, _| app.service_layer.submit_cpp_set_roots(roots, ws));
    }

    fn search(&self, query: String, cx: &mut App) {
        // search 同步失败静默 (lua 同款 — 服务常驻, 实际不发生)。
        let _ = self.app.update(cx, |app, _| {
            let _ = app.service_layer.submit_cpp_search(query);
        });
    }
}

/// change cpp-language-service 5.1: clangd 配置面板的宿主窄缝实现。
/// **release 级** (无 cfg 门控) — 面板经 service-config 注册表从
/// View > Settings… 开签, release 也要能建 (service-config design D3)。
pub struct AppClangdHost {
    app: WeakEntity<TerminalApp>,
}

impl AppClangdHost {
    pub fn new(app: WeakEntity<TerminalApp>) -> Arc<Self> {
        Arc::new(Self { app })
    }
}

impl cpp_language_service::ClangdConfigHost for AppClangdHost {
    fn snapshot(&self, cx: &App) -> Option<cpp_language_service::contract::IndexSnapshot> {
        self.app
            .upgrade()?
            .read(cx)
            .service_layer
            .cpp_view()
            .cloned()
    }

    fn bind(&self, cx: &mut App) {
        // 开面板绑定 (design D10): watch 带当前 workspace — 服务重载
        // `.balabala.clangd.json` 并即推 (面板预填源); 无 workspace →
        // ws=None (服务不绑不推配置, 面板显 unresolved)。
        let ws = self
            .app
            .upgrade()
            .and_then(|a| a.read(cx).workspace.as_ref().map(|w| w.path.clone()));
        let _ = self.app.update(cx, |app, _| {
            let _ = app.service_layer.submit_cpp_watch(ws);
        });
    }

    fn set_clangd_path(&self, clangd_dir: PathBuf, cx: &mut App) {
        // 提交 ask (面板零写路径): 校验/落盘全在服务, 拒绝 → notice
        // 点名 (spec: failure naming the operation); 无 workspace →
        // 空 ws 由服务拒绝并点名。
        let ws = self
            .app
            .upgrade()
            .and_then(|a| a.read(cx).workspace.as_ref().map(|w| w.path.clone()))
            .unwrap_or_default();
        let _ = self.app.update(cx, |app, _| {
            let _ = app
                .service_layer
                .submit_cpp_set_clangd_path(ws, clangd_dir);
        });
    }
}

impl TerminalBus for AppTerminalBus {
    fn send_key(&self, cx: &mut App, key: crossterm::event::KeyEvent) {
        self.app
            .update(cx, |app, cx| app.send_key(key, cx))
            .ok();
    }

    fn send_text(&self, cx: &mut App, text: &str) {
        self.app
            .update(cx, |app, cx| app.send_text(text, cx))
            .ok();
    }

    fn send_wheel(&self, cx: &mut App, lines: i16) {
        self.app
            .update(cx, |app, cx| app.send_wheel(lines, cx))
            .ok();
    }

    fn send_click(&self, cx: &mut App, x: u16, y: u16) {
        self.app
            .update(cx, |app, cx| app.send_click(x, y, cx))
            .ok();
    }

    fn propagate_grid_size(
        &self,
        cx: &mut App,
        cols: u16,
        rows: u16,
        w: f32,
        h: f32,
        cell_w: gpui_kit::Pixels,
        line_h: gpui_kit::Pixels,
    ) {
        self.app
            .update(cx, |app, cx| {
                app.propagate_grid_size(cols, rows, w, h, cell_w, line_h, cx)
            })
            .ok();
    }
}

/// `shell::build` 的产出；TerminalApp 保存实体句柄
/// （solution-overview 用于 notify 转发，terminal 用于一步切焦点/关闭右 dock 后回焦点）。
pub struct ShellParts {
    pub dock_area: Entity<DockArea>,
    pub solution_overview: Entity<SolutionOverviewPanel>,
    pub terminal: Entity<AgentTerminal>,
    /// 资产树面板 (notify 转发名单 + 一步焦点目标; app 持实体)。
    /// 改名 `asset_view` → `asset_overview`（task 5.3：与镜像字段
    /// `service_layer.asset_view` 区分开 —— 那个才是数据）。
    pub asset_overview: Entity<AssetOverview>,
}

/// 在 `TerminalApp::new(window, cx, None)` 内调用。
///
/// DockSkin 的 Rc 由 DockArea 持有（`with_renderer`），此处不保留。
/// 面板数据源 = `service_layer.asset_view()` 镜像 (change asset-service 4.4)
/// — 不再注入 `AssetManager`。
pub fn build(
    weak_app: WeakEntity<TerminalApp>,
    window: &mut Window,
    cx: &mut Context<TerminalApp>,
) -> ShellParts {
    let (dock_area, skin) = DockSkin::dock_area("main", Some(1), window, cx);
    // Some(1) = 持久化 schema 版本 (D6: 本轮不 load/dump, 先占位)
    // 关闭按钮默认关 (gpui-component: close_button_visible=false) —
    // 多签后 viewer 签必须可关 (spec: 签关闭与去重表生命周期); gate
    // 仍是 `closable`, console (closable=false) 不会出 ×。
    skin.set_close_button_visible(true, cx);

    let solution_overview = cx.new(|cx| SolutionOverviewPanel::new(weak_app.clone(), cx));
    let terminal = cx.new(|cx| AgentTerminal::new(AppTerminalBus::new(weak_app.clone()), cx));
    let right = cx.new(|cx| {
        AssetOverview::new(AppAssetHost::new(weak_app.clone()), cx)
    });

    dock_area.update(cx, |area, cx| {
        // 必须 panel_handle 包装（spike §10.5）；先 add 建 dock,
        // 再 set_collapsible（对不存在的 dock 是 no-op）
        area.add_panel_view(
            panel_handle(solution_overview.clone()),
            DockPlacement::Left,
            Some(px(240.)), // = 现 solution-overview 宽 (design D7 播种)
            window,
            cx,
        );
        area.add_panel_view(
            panel_handle(right.clone()),
            DockPlacement::Right,
            Some(px(240.)),
            window,
            cx,
        );
        // D5: 左 dock 是 spec 固定家具（+ new workspace / [+ agent] 必须可达）
        area.set_dock_collapsible(DockPlacement::Left, false, window, cx);
        // R5: 中心主面板 = DockLayout 单 pane（未来分屏用 h_split()）
        area.set_center(
            DockLayout::tabs().panel_view(panel_handle(terminal.clone()), cx),
            window,
            cx,
        );
    });

    ShellParts {
        dock_area,
        solution_overview,
        terminal,
        asset_overview: right,
    }
}

// 右槽面板的 **bin 侧集成测试**（task 5.5 修订）：它驱动
// `TerminalApp::new` / `begin_open` / `request_create_solution` 等二进制
// 类型，crate 依赖不了 ⇒ 留在 `src/` 测「crate 的面板在真实 app 里」。
#[cfg(test)]
#[path = "asset_overview_tests.rs"]
mod asset_overview_tests;
