//! 外壳装配：DockArea 三槽（左 workspace-overview | 中心终端 |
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

use gpui::gpui_kit::base::dock::PanelId;
use gpui::gpui_kit::component::dock::{DockArea, DockLayout, DockPlacement, DockSkin, panel_handle};
use gpui::gpui_kit::{
    AnyElement, AnyView, App, AppContext, Bounds, ClickEvent, Context, Div, Element, Entity,
    EventEmitter, FocusHandle, Focusable, FontWeight, Hsla, InteractiveElement, IntoElement,
    ParentElement, Pixels, Render, SharedString, Stateful, StatefulInteractiveElement, Styled,
    Subscription, Window, anchored, deferred, div, point, px, size,
    WeakEntity,
};
use crate::app::TerminalApp;
use crate::view::center::OpenObject;
use workspace_subsystem::view::{
    SidebarSnapshot, SolutionConfigHost, WorkspaceOverviewEvent, WorkspaceOverviewHost,
    WorkspaceOverviewPanel,
};
use asset_subsystem::contract::{AssetKind, TreeSnapshot};
use asset_subsystem::view::{AssetHost, AssetOverview};
use missive_subsystem::contract::MissiveSnapshot;
use missive_subsystem::panel::{MissiveHost, MissivesPanel};
use std::path::PathBuf;
use std::sync::Arc;

/// `AssetOverview` 出站窄缝的 GUI 实现 (change asset-subsystem 5.1;
/// 窄缝原则: 面板只表达语义, 不直触 `TerminalApp`)。
struct AppAssetHost {
    app: WeakEntity<TerminalApp>,
    /// 构造期注入的域句柄 (task 5.3, spec R2)。
    handles: crate::vm::handles::DomainHandles,
}

impl AppAssetHost {
    fn new(app: WeakEntity<TerminalApp>, handles: crate::vm::handles::DomainHandles) -> Arc<Self> {
        Arc::new(Self { app, handles })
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
        let app = self.app.upgrade()?;
        self.handles.asset_view(app.read(cx), cx)
    }

    fn open_object(&self, path: PathBuf, kind: AssetKind, window: &mut Window, cx: &mut App) {
        // 注入口（决议 #1, task 4.2）: 只转发轻量 path —— asset 侧不经手
        // 文件数据; open_object → DetailContentVM（认领/读路/开签全链在域）。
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

/// `MissivesPanel` 出站窄缝的 GUI 实现（change add-missive-subsystem task 4.4；
/// 形态对齐上方 `AppAssetHost` —— 面板只表达语义，读镜像/关坞全经此处）。
struct AppMissiveHost {
    app: WeakEntity<TerminalApp>,
    /// 构造期注入的域句柄 (task 5.3, spec R2)。
    handles: crate::vm::handles::DomainHandles,
}

impl AppMissiveHost {
    fn new(app: WeakEntity<TerminalApp>, handles: crate::vm::handles::DomainHandles) -> Arc<Self> {
        Arc::new(Self { app, handles })
    }
}

impl MissiveHost for AppMissiveHost {
    fn right_dock_open(&self, cx: &App) -> bool {
        self.app.upgrade().is_some_and(|app| {
            app.read(cx)
                .dock_area
                .read(cx)
                .is_dock_open(DockPlacement::Right)
        })
    }

    fn missive_view(&self, cx: &App) -> Option<MissiveSnapshot> {
        let app = self.app.upgrade()?;
        self.handles.missive_view(app.read(cx), cx)
    }

    fn focus_active_center_panel(&self, window: &mut Window, cx: &mut App) {
        self.app
            .update(cx, |app, cx| app.focus_active_center_panel(window, cx))
            .ok();
    }

    fn close_right_dock(&self, window: &mut Window, cx: &mut App) {
        self.app
            .update(cx, |app, cx| app.close_right_dock(window, cx))
            .ok();
    }

    fn open_missive(&self, id: i64, cx: &mut App) {
        // 注入链（add-missive-chain-detail D4）：app 漏斗转达 detail 域 ——
        // 面板只表达语义，链读/开签/去重全在域内。
        self.app.update(cx, |app, _| app.open_missive_detail(id)).ok();
    }

    /// 触发一次转发（change `iterate-handoff-forward-dialog` D5）：面板
    /// `转发` 入口只发一个 `missive_id`，弹框/校验/投递全在书信域。
    fn request_forward(&self, missive_id: i64, cx: &mut App) {
        self.app
            .update(cx, |app, _| app.begin_forward(missive_id))
            .ok();
    }

    /// 直接完成一封 `new` 书信（change add-common-missive 2.3）：面板
    /// `完成` 入口只发一个 `missive_id`，complete 操作与失败提示在书信域。
    fn request_complete(&self, missive_id: i64, cx: &mut App) {
        self.app
            .update(cx, |app, _| app.complete_missive(missive_id))
            .ok();
    }
}

/// `WorkspaceOverviewPanel` 出站窄缝的 GUI 实现（change
/// workspace-view-crate-move 2.2；形态对齐上方 `AppAssetHost` —— 面板只
/// 表达语义，不触 `TerminalApp` 类型）。
pub struct AppWorkspaceHost {
    app: WeakEntity<TerminalApp>,
    /// 构造期注入的域句柄 (design D2: 快照三读经此)。
    handles: crate::vm::handles::DomainHandles,
}

impl AppWorkspaceHost {
    pub fn new(
        app: WeakEntity<TerminalApp>,
        handles: crate::vm::handles::DomainHandles,
    ) -> Arc<Self> {
        Arc::new(Self { app, handles })
    }
}

impl WorkspaceOverviewHost for AppWorkspaceHost {
    fn sidebar_snapshot(&self, cx: &App) -> Option<SidebarSnapshot> {
        let app = self.app.upgrade()?;
        let app_ref = app.read(cx);
        Some(SidebarSnapshot {
            save_error: self.handles.workspace_save_error(app_ref, cx),
            ws: self.handles.workspace_ws_view(app_ref, cx),
        })
    }

    fn dispatch(&self, ev: WorkspaceOverviewEvent, window: &mut Window, cx: &mut App) {
        self.app
            .update(cx, |app, cx| app.on_workspace_overview_event(ev, window, cx))
            .ok();
    }

    fn invoke_solution_action(
        &self,
        node: &str,
        action_id: &str,
        label: &str,
        checked: Option<bool>,
        cx: &mut App,
    ) {
        self.app
            .update(cx, |app, cx| app.invoke_solution_action(node, action_id, label, checked, cx))
            .ok();
    }
}

impl SolutionConfigHost for AppWorkspaceHost {
    fn tree_view(&self, cx: &App) -> Option<workspace_subsystem::TreeSnapshot> {
        let app = self.app.upgrade()?;
        self.handles.tree_view(app.read(cx), cx)
    }

    fn form_error(&self, cx: &App) -> Option<String> {
        let app = self.app.upgrade()?;
        self.handles.solution_form_error(app.read(cx), cx)
    }

    fn create_solution(
        &self,
        name: String,
        paths: Vec<PathBuf>,
        register: bool,
        git: bool,
        cx: &mut App,
    ) {
        self.app
            .update(cx, |app, cx| {
                app.request_create_solution(name, paths, register, git, cx)
            })
            .ok();
    }

    fn configure_solution(
        &self,
        node: &str,
        register: bool,
        git: bool,
        paths: Vec<PathBuf>,
        cx: &mut App,
    ) {
        let node = node.to_string();
        self.app
            .update(cx, |app, cx| {
                app.request_configure_solution(node, register, git, paths, cx)
            })
            .ok();
    }
}

/// change add-missive-subsystem 6.2: `missives` debug section 的宿主窄缝。
/// **cfg 门控**：view 模块是 debug-only（release 无消费方）。
#[cfg(debug_assertions)]
pub struct AppMissivesDebugHost {
    app: WeakEntity<TerminalApp>,
    /// 构造期注入的域句柄 (task 5.3, spec R2)。
    handles: crate::vm::handles::DomainHandles,
}

#[cfg(debug_assertions)]
impl AppMissivesDebugHost {
    pub fn new(app: WeakEntity<TerminalApp>, handles: crate::vm::handles::DomainHandles) -> Arc<Self> {
        Arc::new(Self { app, handles })
    }
}

#[cfg(debug_assertions)]
impl missive_subsystem::MissivesDebugHost for AppMissivesDebugHost {
    fn snapshot(&self, cx: &App) -> Option<MissiveSnapshot> {
        let app = self.app.upgrade()?;
        self.handles.missive_view(app.read(cx), cx)
    }

    fn dispatch(
        &self,
        request: missive_subsystem::ops::ParsedRequest,
        cx: &mut App,
    ) -> Result<(), String> {
        // 服务拒绝经嵌入式回执通道落 debug 结果（spec: visible error）；
        // 同步投递失败（VM 信箱满/actor 已停）直接作为可见错误返回。
        let ok = self
            .app
            .update(cx, |app, cx| app.submit_missive_op(cx, request))
            .map_err(|_| "app unavailable".to_string())?;
        if ok {
            Ok(())
        } else {
            Err("missive command rejected (mailbox full/stopped)".to_string())
        }
    }

    fn result(&self, cx: &App) -> Option<(u64, missive_subsystem::contract::OpResult)> {
        let app = self.app.upgrade()?;
        self.handles.missive_debug_result(app.read(cx), cx)
    }
}

/// `LuaIndexView` 出站窄缝的 GUI 实现 (change lua-language-subsystem-bus
/// task 3.2; 形态对齐上方 `AppAssetHost` —— 读注入域句柄的镜像、
/// 转 ask, 面板只表达语义)。
///
/// **cfg 门控**: 宿主 trait (`lua_language_subsystem::LuaHost`) 随 view
/// 模块是 debug-only——release 无消费方 (section absent in release)。
#[cfg(debug_assertions)]
pub struct AppLuaHost {
    app: WeakEntity<TerminalApp>,
    /// 构造期注入的域句柄 (task 5.3, spec R2)。
    handles: crate::vm::handles::DomainHandles,
}

#[cfg(debug_assertions)]
impl AppLuaHost {
    pub fn new(app: WeakEntity<TerminalApp>, handles: crate::vm::handles::DomainHandles) -> Arc<Self> {
        Arc::new(Self { app, handles })
    }
}

#[cfg(debug_assertions)]
impl lua_language_subsystem::LuaHost for AppLuaHost {
    fn snapshot(&self, cx: &App) -> Option<lua_language_subsystem::contract::IndexSnapshot> {
        let app = self.app.upgrade()?;
        self.handles.lua_view(app.read(cx), cx)
    }

    fn hits(&self, cx: &App) -> Option<(String, Vec<lua_language_subsystem::SymbolHit>)> {
        let app = self.app.upgrade()?;
        self.handles.lua_hits(app.read(cx), cx)
    }

    fn set_roots(&self, roots: Vec<PathBuf>, cx: &mut App) {
        // 同步失败已在 submit 内点名 notice (spec: naming the operation);
        // 受理回执由 pump 配对。
        let _ = self
            .app
            .update(cx, |app, cx| app.submit_lua_set_roots(cx, roots));
    }

    fn search(&self, query: String, cx: &mut App) {
        // search 失败静默 (spec: no error is shown)。
        let _ = self.app.update(cx, |app, cx| {
            let _ = app.submit_lua_search(cx, query);
        });
    }
}

/// change cpp-language-subsystem 4.2: cpp-index section 的宿主窄缝实现。
/// **cfg 门控**: 宿主 trait (`cpp_language_subsystem::CppHost`) 随 view
/// 模块 debug-only——release 无消费方 (section absent in release)。
#[cfg(debug_assertions)]
pub struct AppCppHost {
    app: WeakEntity<TerminalApp>,
    /// 构造期注入的域句柄 (task 5.3, spec R2)。
    handles: crate::vm::handles::DomainHandles,
}

#[cfg(debug_assertions)]
impl AppCppHost {
    pub fn new(app: WeakEntity<TerminalApp>, handles: crate::vm::handles::DomainHandles) -> Arc<Self> {
        Arc::new(Self { app, handles })
    }
}

#[cfg(debug_assertions)]
impl cpp_language_subsystem::CppHost for AppCppHost {
    fn snapshot(&self, cx: &App) -> Option<cpp_language_subsystem::contract::IndexSnapshot> {
        let app = self.app.upgrade()?;
        self.handles.cpp_view(app.read(cx), cx)
    }

    fn hits(&self, cx: &App) -> Option<(String, Vec<cpp_language_subsystem::SymbolHit>)> {
        let app = self.app.upgrade()?;
        self.handles.cpp_hits(app.read(cx), cx)
    }

    fn set_roots(&self, roots: Vec<PathBuf>, cx: &mut App) {
        // workspace 随 ask 携带 (design D10 — 服务据此读配置); 同步失败
        // 已在 submit 内点名 notice (spec: naming the operation)。
        let ws = self
            .app
            .upgrade()
            .and_then(|a| self.handles.workspace_path(a.read(cx), cx));
        let _ = self.app.update(cx, |app, cx| app.submit_cpp_set_roots(cx, roots, ws));
    }

    fn search(&self, query: String, cx: &mut App) {
        // search 同步失败静默 (lua 同款 — 服务常驻, 实际不发生)。
        let _ = self.app.update(cx, |app, cx| {
            let _ = app.submit_cpp_search(cx, query);
        });
    }
}

/// change cpp-language-subsystem 5.1: clangd 配置面板的宿主窄缝实现。
/// **release 级** (无 cfg 门控) — 面板经 service-config 注册表从
/// View > Settings… 开签, release 也要能建 (service-config design D3)。
pub struct AppClangdHost {
    app: WeakEntity<TerminalApp>,
    /// 构造期注入的域句柄 (task 5.3, spec R2)。
    handles: crate::vm::handles::DomainHandles,
}

impl AppClangdHost {
    pub fn new(app: WeakEntity<TerminalApp>, handles: crate::vm::handles::DomainHandles) -> Arc<Self> {
        Arc::new(Self { app, handles })
    }
}

impl cpp_language_subsystem::ClangdConfigHost for AppClangdHost {
    fn snapshot(&self, cx: &App) -> Option<cpp_language_subsystem::contract::IndexSnapshot> {
        let app = self.app.upgrade()?;
        self.handles.cpp_view(app.read(cx), cx)
    }

    fn bind(&self, cx: &mut App) {
        // 开面板绑定 (design D10): watch 带当前 workspace — 服务重载
        // `.balabala.clangd.json` 并即推 (面板预填源); 无 workspace →
        // ws=None (服务不绑不推配置, 面板显 unresolved)。
        let ws = self
            .app
            .upgrade()
            .and_then(|a| self.handles.workspace_path(a.read(cx), cx));
        let _ = self.app.update(cx, |app, _| {
            let _ = app.submit_cpp_watch(ws);
        });
    }

    fn set_clangd_path(&self, clangd_dir: PathBuf, cx: &mut App) {
        // 提交 ask (面板零写路径): 校验/落盘全在服务, 拒绝 → notice
        // 点名 (spec: failure naming the operation); 无 workspace →
        // 空 ws 由服务拒绝并点名。
        let ws = self
            .app
            .upgrade()
            .and_then(|a| self.handles.workspace_path(a.read(cx), cx))
            .unwrap_or_default();
        let _ = self.app.update(cx, |app, cx| {
            let _ = app.submit_cpp_set_clangd_path(cx, ws, clangd_dir);
        });
    }
}

/// change `add-agent-templates` D6: Agent Templates 配置面板的宿主窄缝实现
/// （release 级 —— 与 AppClangdHost 同形）：读 sessions 域镜像并提交服务 ask。
pub struct AppAgentTemplatesHost {
    app: WeakEntity<TerminalApp>,
    handles: crate::vm::handles::DomainHandles,
}

impl AppAgentTemplatesHost {
    pub fn new(app: WeakEntity<TerminalApp>, handles: crate::vm::handles::DomainHandles) -> Arc<Self> {
        Arc::new(Self { app, handles })
    }
}

impl agent_subsystem::AgentTemplatesHost for AppAgentTemplatesHost {
    fn snapshot(
        &self,
        cx: &App,
    ) -> Option<agent_subsystem::contract::TemplatesSnapshot> {
        let app = self.app.upgrade()?;
        self.handles.agent_templates(app.read(cx), cx)
    }

    fn save(&self, draft: agent_subsystem::contract::TemplateDraft, cx: &mut App) {
        let _ = self.app.update(cx, |app, _| {
            let _ = app.submit_agent_template_save(draft);
        });
    }

    fn delete(&self, id: agent_subsystem::contract::TemplateId, cx: &mut App) {
        let _ = self.app.update(cx, |app, _| {
            let _ = app.submit_agent_template_delete(id);
        });
    }
}

/// `shell::build` 的产出；TerminalApp 保存实体句柄
/// （workspace-overview 用于 notify 转发，console 容器用于一步切焦点/关闭右 dock 后回焦点）。
pub struct ShellParts {
    pub dock_area: Entity<DockArea>,
    pub workspace_overview: Entity<WorkspaceOverviewPanel>,
    /// console 容器面板（embed change task 2.4）：**embed group4 起即中槽
    /// 主面板**（旧终端已删，容器直挂中心签；组件挂载前渲染占位行）。
    pub console_surface: Entity<crate::view::console_surface::ConsoleSurface>,
    /// 资产树面板 (notify 转发名单 + 一步焦点目标; app 持实体)。
    /// 改名 `asset_view` → `asset_overview`（task 5.3：与镜像字段
    /// 域句柄的资产镜像区分开 —— 那个才是数据）。
    pub asset_overview: Entity<AssetOverview>,
    /// 书信面板（change add-missive-subsystem task 4.4/5.2）：右槽 tab group
    /// 的第二签，读注入句柄的书信镜像。
    pub missives_panel: Entity<MissivesPanel>,
}

/// 在 `TerminalApp::new(window, cx, None)` 内调用。
///
/// DockSkin 的 Rc 由 DockArea 持有（`with_renderer`），此处不保留。
/// 面板数据源 = `DomainHandles::asset_view` 镜像 (change asset-subsystem 4.4)
/// — 不再注入 `AssetManager`。
pub fn build(
    weak_app: WeakEntity<TerminalApp>,
    window: &mut Window,
    cx: &mut Context<TerminalApp>,
    handles: &crate::vm::handles::DomainHandles,
) -> ShellParts {
    let (dock_area, skin) = DockSkin::dock_area("main", Some(1), window, cx);
    // Some(1) = 持久化 schema 版本 (D6: 本轮不 load/dump, 先占位)
    // 关闭按钮默认关 (gpui-component: close_button_visible=false) —
    // 多签后 viewer 签必须可关 (spec: 签关闭与去重表生命周期); gate
    // 仍是 `closable`, console (closable=false) 不会出 ×。
    skin.set_close_button_visible(true, cx);

    let workspace_overview = cx.new(|cx| {
        WorkspaceOverviewPanel::new(AppWorkspaceHost::new(weak_app.clone(), handles.clone()), cx)
    });
    let console_surface =
        cx.new(|cx| crate::view::console_surface::ConsoleSurface::new(weak_app.clone(), cx));
    let right = cx.new(|cx| AssetOverview::new(AppAssetHost::new(weak_app.clone(), handles.clone()), cx));
    // change add-missive-subsystem 5.2: 第二签进同一右槽 tab group（gpui-base
    // `add_panel_inner` 的 first_tab_group → InsertTarget::Tabs）。
    let missives = cx.new(|cx| MissivesPanel::new(AppMissiveHost::new(weak_app.clone(), handles.clone()), cx));

    dock_area.update(cx, |area, cx| {
        // 必须 panel_handle 包装（spike §10.5）；先 add 建 dock,
        // 再 set_collapsible（对不存在的 dock 是 no-op）
        area.add_panel_view(
            panel_handle(workspace_overview.clone()),
            DockPlacement::Left,
            Some(px(240.)), // = 现 workspace-overview 宽 (design D7 播种)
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
        // add_panel_inner 的第二签默认 activate —— 显式选回资产签
        // （dock-layout spec: asset-overview tab active on startup）。
        let asset_panel_id = PanelId::from(right.entity_id());
        area.add_panel_view(
            panel_handle(missives.clone()),
            DockPlacement::Right,
            Some(px(240.)),
            window,
            cx,
        );
        area.select_panel(asset_panel_id, window, cx);
        // D5: 左 dock 是 spec 固定家具（+ new workspace / 节点右键的会话入口
        // 必须常可达, dock-layout: Left dock is not closable）
        area.set_dock_collapsible(DockPlacement::Left, false, window, cx);
        // R5: 中心主面板 = DockLayout 单 pane（未来分屏用 h_split()）
        area.set_center(
            DockLayout::tabs().panel_view(panel_handle(console_surface.clone()), cx),
            window,
            cx,
        );
    });

    ShellParts {
        dock_area,
        workspace_overview,
        console_surface,
        asset_overview: right,
        missives_panel: missives,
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
