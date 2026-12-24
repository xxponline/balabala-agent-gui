//! 主 App 状态: 单工作区 (workspace: Option), 以 gpui entity 形式渲染 shell。
//!
//! 行为规格见 openspec/specs/{agent-shell,workspace-management,project-model}。
//! 打开流程 (启动恢复/选择/切换门控) 见 design D5/D6; 加载失败经
//! `open_failure` 记录 + 正式构建对话框退出。

use std::path::{Path, PathBuf};
use std::time::Duration;

use gpui::gpui_kit::base::dock::PanelId;
use gpui::gpui_kit::component::dock::{DockArea, DockPlacement};
use gpui::gpui_kit::{
    App, AppContext, AsyncApp, Context, Entity, Focusable, InteractiveElement, IntoElement,
    KeyBinding, ParentElement, Render, Styled, Subscription, Task, TestSupportExt, Window, div, px,
};

use agent_subsystem::contract::{SessionId, TemplateDraft, TemplateId};
// change solution-service 2.3/5.2: 打开链路 load + create 均走服务 ask (design D8)
// solution-overview 2.5/3.x: create 经 `solution.action` 单点 (design D6),
// 回执按 action_id 路由 (design D7)
use workspace_subsystem::contract::{
    ACTION_CONFIGURE as SOL_ACTION_CONFIGURE, ACTION_CREATE as SOL_ACTION_CREATE,
    ConfigureReq as SolConfigureReq, CreateReq as SolCreateReq, ProjectTree,
};

use crate::launcher::history::{History, push_mru};
use crate::project_model::{self};
use crate::view::center::{OpenObject, active_center_panel_id};
use crate::view::shell;
use crate::vm::CtrlOp;
use crate::vm::theme_pref::ThemePreference;
use asset_subsystem::view::AssetOverview;
use mcp_subsystem::view::McpPanel;
use missive_subsystem::panel::MissivesPanel;
use pi_shell_rs::gpui_agent::terminal::{Event as TerminalEvent, GPUIAgentTerminal};
use workspace_subsystem::view::{WorkspaceOverviewEvent, WorkspaceOverviewPanel};

// Tab 在 Terminal context 下的转发动作: gpui-base 的 Root 全局绑定
// `tab` → 焦点遍历会吞掉 Tab (原始 key event 不再派发), 更深的
// Terminal context 绑定胜出 (design D5, spike 已验证)。
use detail_content_subsystem::view::md::ToggleMdView;

/// 窗口内应用菜单栏 (spec: Application menu bar is always present — 非原生
/// 平台渲染在 dock 之上) 的定高, 单位 px。
///
/// 初值取 28px: 菜单项是 `Button::small()` = `size_6` = 24px, `AppMenu`
/// 又叠 `.py_0p5()` (design D5 Open Question — 真机目视后可调)。
pub const MENU_BAR_HEIGHT: f32 = 28.;

/// View > Assets（change add-missive-subsystem 5.3）：打开右槽并选资产签；
/// dock 已关时先重开（dock-layout spec: in-session reopen）。
#[derive(Clone, PartialEq, gpui::gpui_kit::Action)]
#[action(namespace = app_menu, no_json)]
pub struct ShowAssetsPanel;

/// View > Missives（同 change）：打开右槽并选书信签。
#[derive(Clone, PartialEq, gpui::gpui_kit::Action)]
#[action(namespace = app_menu, no_json)]
pub struct ShowMissivesPanel;

/// View > MCP（change add-mcp-subsystem）：打开右槽并选 MCP 签。
#[derive(Clone, PartialEq, gpui::gpui_kit::Action)]
#[action(namespace = app_menu, no_json)]
pub struct ShowMcpPanel;

/// 关闭类执行体分派词（change `activity-badge-and-quit-intent` design D6）：
/// `Close` = 退进程 + 摘行（× 按钮），`Quit` = 只退进程、留行转红
/// （宿主退出意图）。三态判决（`needs_interrupt_confirm`）两家共用。
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(crate) enum IdleOp {
    Close,
    Quit,
}

pub struct TerminalApp {
    /// 树镜像 → 资产注册的装配单点记忆 `(workspace path, handoff 投影)`:
    /// 交树未变零动作 (change solution-service 5.4)。
    ///
    /// **只存交树投影而非整个快照** (change solution-overview D1): 描述符
    /// 变了但交树没变时不该触发全量资产重枚举；同时省掉整份快照的两次
    /// clone。
    last_handoff: Option<(PathBuf, ProjectTree)>,
    /// 历史文件路径 (测试缝: `new_inner` 注入; 正式 = 全局应用数据目录)
    pub history_path: PathBuf,
    /// 构造期域句柄 (task 5.3/5.4) —— 面板/宿主/表单经它读写域状态,
    /// 不再触 `domains` 门面 (spec R2 注入纪律)。
    pub handles: crate::vm::handles::DomainHandles,
    /// 主题偏好文件路径 (测试缝: `new_inner` 注入; 正式 = 全局应用数据目录)
    pub theme_preference_path: PathBuf,
    /// 全局设置文件路径 (测试缝: `new_inner` 注入; 正式 = 全局应用数据目录)
    /// —— change add-global-settings: pi 路径保存的落点 (`save_pi_agent_path`)。
    pub settings_path: PathBuf,
    /// 当前主题偏好的**宿主镜像位已退役** (task 2.10, D16 修正): 真源在
    /// `domains.theme_pref` (ThemePrefVM: mode + 已应用位 + 判决)。
    /// 保留字段名仅供菜单勾选/外观门控改读 VM 后的对照注释 —— 见下。
    /// DockArea 布局引擎 (design D1): 左|中|右三槽由它编排,
    /// 是 R3 外壳容器 (`render` 的根 div) 的子节点
    pub dock_area: Entity<DockArea>,
    /// 窗口内应用菜单栏 (win-in-window-app-menu-bar, specs/app-menu-bar):
    /// 非原生平台渲染在 dock 之上。`None` = 本平台走 OS 原生菜单
    /// (macOS, design D6 — 窗口内再挂一条会双份)。装配期由
    /// [`crate::view::menu::install`] 产出 (design D1: 先喂 GlobalState 再建)。
    menu_bar: Option<Entity<gpui::gpui_kit::component::menu::AppMenuBar>>,
    /// Copy 菜单项当前是否可用 = 有无选区 (design D2: 灰显只看选区, 焦点
    /// 不参与)。`render` 内比对翻转, **翻转才**重建菜单 (design D3)。
    /// workspace-overview 面板实体 (D2; notify 转发目标 — spike §10.5)
    pub workspace_overview: Entity<WorkspaceOverviewPanel>,
    /// 资产树面板实体 `asset-overview` (原右槽文件树, right-dock-file-tree;
    /// notify 转发名单成员) —— change asset-subsystem 5.1/5.3 改名
    #[allow(dead_code)] // 句柄常驻（notify 转发名单成员），暂无读方。
    pub asset_overview: Entity<AssetOverview>,
    /// 书信面板实体（change add-missive-subsystem 4.4/5.2；右槽第二签，
    /// notify 转发名单成员）。
    #[allow(dead_code)] // 句柄常驻（notify 转发名单成员），暂无读方。
    pub missives_panel: Entity<MissivesPanel>,
    /// MCP 面板实体（change add-mcp-subsystem；右槽第三签，notify 转发名单成员）。
    #[allow(dead_code)]
    pub mcp_panel: Entity<McpPanel>,
    /// 服务总线接入 (service-management-framework 6.1): GUI = 拉模式参与
    /// 者 (自己的 Route + mailbox), 50ms 泵 poll; 无回调 (D9)
    pub domains: crate::vm::Domains,
    /// 节流 drain 任务; drop 会取消循环 (design D3)
    _update_task: Option<Task<()>>,
    /// change asset-kameo-actor-pilot (design D6): asset 域 wake 前台任务
    /// (版本翻转才 notify 面板; drop 即停)。
    _asset_wake: Task<()>,
    /// change detail-content-file-subsystem D11: 开签口排水泵（队列 → open_tab）。
    _detail_wake: Task<()>,
    /// change workspace-kameo-migration (design D8): workspace 域 wake
    /// 前台任务 (版本号两道门驱动本域面板重绘)。
    _workspace_wake: Task<()>,
    /// change clean-batch-actor-migration: missive 域 wake 前台任务
    /// (asset 同款协议; drop 即停)。
    _missive_wake: Task<()>,
    /// change add-mcp-subsystem: MCP 域 wake 前台任务。
    _mcp_wake: Task<()>,
    /// change clean-batch-actor-migration: lua 域效果取件前台任务
    /// (注入失败红条; debug 视图重绘由其自身 1s tick 驱动; drop 即停)。
    _lua_wake: Task<()>,
    /// change clean-batch-actor-migration: cpp 域效果取件前台任务
    /// (注入/配置失败红条; 视图重绘由其自身 1s tick 驱动; drop 即停)。
    _cpp_wake: Task<()>,
    /// change add-dialog-module task 5.1: dialog overlay 实体 (单槽三型,
    /// 常驻渲染 —— 无框时零尺寸占位, 有框时盖在整窗之上)。
    pub dialog_view: Entity<crate::view::dialog::DialogView>,
    /// change add-dialog-module task 5.2: dialog 效果取件前台泵 (asset wake
    /// 同款; Open→开 overlay / Close→关 overlay; drop 即停)。
    _dialog_wake: Task<()>,
    /// change add-notice-module task 5.2: notice overlay 实体 (右下角堆叠,
    /// 常驻渲染 —— 无条时零尺寸占位, 有条时贴窗口右下、不遮挡居中弹框)。
    pub notice_view: Entity<crate::view::notice::NoticeView>,
    /// change add-notice-module task 5.2: notice 效果取件前台泵 (dialog wake
    /// 同款; Show→上屏 / Close→出槽; drop 即停)。
    _notice_wake: Task<()>,

    /// 输入触发的快速 drain burst (design D7): 8ms×4 拍取到帧即停,
    /// 新输入 drop 旧 task 重置; 消除 50ms 主循环的相位抖动卡顿
    _input_drain_task: Option<Task<()>>,
    /// 进行中的异步文件夹/确认对话任务 (design D8; 换新对话框时旧任务被取消)
    _dialog_task: Option<Task<()>>,
    /// 关闭类动词单槽（change `activity-badge-and-quit-intent` design D6）：
    /// 与 `idle_for_close` 回执同序同覆盖——ask **受理**才落槽，回执按 id
    /// 配对取用；`Close` = 退进程摘行，`Quit` = 退进程留行。
    pending_idle_op: Option<(SessionId, IdleOp)>,
    /// 弹框在途动词（design D6）：confirm 落槽、决策取用——单槽与
    /// `_dialog_task` 同寿命（同时至多一框）。
    dialog_op: Option<IdleOp>,
    // change workspace-kameo-migration: `_open_task`（后台 probe 存根）
    // 随打开合一退役 —— 打开任务住 VM actor 的 spawn, 不占 app 存根。
    /// task 2.8 (D23): 打开失败的延后弹框位 —— `advance_open` 在 lease 内
    /// 只记不弹, 50ms 主循环 / 8ms burst 在 update 返回后取走执行
    /// `surface_fatal` (D8: 阻塞对话框不得位于 update 内)。测试构建
    /// no-op, 观测面仍是 `workspace.open_failure`。
    open_fatal: Option<String>,
    /// 系统外观订阅 (add-light-dark-theme D1): 启动同步 + 热切换时重新
    /// sync 主题; 存实体上保活 (drop 即退订)
    _appearance_subscription: Subscription,
    /// 默认打开系统的 dedup 表 (center-slot-multi-tab, design D1):
    /// key = 对象绝对路径字符串 (与 AssetNode.id 同一身份体系),
    /// value = 已开面板的 PanelId; 签关闭时经 `open_tab_removed` 摘除。
    /// 签账本实体 (task 3.2/3.4): **唯一成员真源**, 三个 TabSurface 共
    /// 订阅; root 上的 TabsVM 退役 (B′ 批次里 tabs 是唯一提前迁完的域,
    /// 因为它没有既有 transport 消费方)。
    pub(crate) tabs: Entity<crate::vm::tabs::TabsVM>,
    /// 每槽对齐面 (D19): center/right/left; Bottom 无族不建。
    pub(crate) surface_center: Entity<crate::view::center::surface::TabSurface>,
    pub(crate) surface_right: Entity<crate::view::center::surface::TabSurface>,
    pub(crate) surface_left: Entity<crate::view::center::surface::TabSurface>,
    /// 表单签 Create ask 在途标记（回执成败的消费门 — spec delta 结果分支）。
    /// 表单签行内错误（submit/回执失败展示; 开签即清）。
    // task 2.7: components/sinks 两表迁 `ConsoleSurface`（D18: 被对齐
    // 读写的状态不得住窗口根）。
    /// Edit > Copy 灰显位（task 5.2 换底座）：源 = 框架窗口选区
    /// `TextSelection::selected_text`（spec: Copy disabled without a
    /// selection —— 灰显只看选区，焦点不参与）。
    copy_enabled: bool,
    /// console 容器面板实体（task 2.4；首次挂载换底前进中槽前不渲染）。
    pub(crate) console_surface: Entity<crate::view::console_surface::ConsoleSurface>,
    /// 中槽 console 当前面板：初始 = 旧 terminal，挂载换底后 = 容器。
    pub(crate) console_panel: PanelId,
    // task 3.8 (D22 注): pending_select 归 SessionsVM (判决侧 ——
    // 回执/投影双通道竞态的 dispatch 已知目标, 不是现场焦点位)。
}

/// 按**平台主修饰键**绑一个键位 (task 4.1/4.2, spec: Copy selection with
/// Cmd+C)。
///
/// 不能用 [`KeyBinding::new`] —— 它走无 OS 的 `Keystroke::parse`，而
/// `secondary` 分支必须有 OS 否则返回 `Err` → `new` 内的 `unwrap()` **panic**。
/// [`KeyBinding::load`] 用 `parse_with_os(cx.platform_info().os)` + 平台
/// keyboard mapper：`secondary` 解析成 macOS → `platform` (⌘)、
/// Windows/Linux → `control` (Ctrl)，正是 spec 要的平台语义。
///
/// `context` 传 `Some("Terminal")` 时内部走 `KeyBindingContextPredicate::parse`
/// 再 `into()` 成 `Rc<_>`（std blanket impl），与 `KeyBinding::new` 同款。
fn platform_binding(
    cx: &gpui::gpui_kit::App,
    keys: &'static str,
    action: impl gpui::gpui_kit::Action,
    context: Option<&str>,
) -> KeyBinding {
    KeyBinding::load(
        keys,
        Box::new(action),
        context.map(|c| {
            gpui::gpui_kit::KeyBindingContextPredicate::parse(c)
                .expect("静态 context 谓词应可解析")
                .into()
        }),
        false,
        None,
        cx,
    )
    .expect("键位串应含合法修饰键与主键")
}

/// asset 域 wake 查检间隔 (design D6 初值; 相位 ≤ 一个查检间隔, 验收后调参)。
pub(crate) const ASSET_WAKE_INTERVAL_MS: u64 = 16;
/// detail 开签口排水拍 (change detail-content-file-subsystem D11: VM 线程
/// 入队 → 本泵出队开签; 50ms 与主泵同拍)。
pub(crate) const DETAIL_WAKE_INTERVAL_MS: u64 = 50;

/// change workspace-kameo-migration (design D8): workspace 域 wake 查检
/// 间隔 (asset 同款协议; 版本号两道门, 相位 ≤ 一个查检间隔)。
pub(crate) const WORKSPACE_WAKE_INTERVAL_MS: u64 = 16;

/// missive 域 wake 查检间隔 (clean-batch, asset 同款协议)。
pub(crate) const MISSIVE_WAKE_INTERVAL_MS: u64 = 16;

/// lua 域效果取件间隔 (clean-batch; 注入失败红条相位 ≤ 一个查检间隔)。
pub(crate) const LUA_WAKE_INTERVAL_MS: u64 = 16;

/// cpp 域效果取件间隔 (clean-batch; 注入/配置失败红条)。
pub(crate) const CPP_WAKE_INTERVAL_MS: u64 = 16;

/// change add-dialog-module task 5.2 (design D5/Risks): dialog 效果取件
/// 间隔 —— overlay 开/关的相位上界。人交互秒级, 50ms 无感 (同 D5 注记);
/// 测试 `advance_clock` 按拍驱动 (asset wake 同款)。
pub(crate) const DIALOG_WAKE_INTERVAL_MS: u64 = 50;

/// change add-notice-module task 5.2 (design D5): notice 效果取件间隔 ——
/// 提示条上屏/出槽的相位上界（dialog 同款 50ms；测试 `advance_clock` 按拍
/// 驱动）。
pub(crate) const NOTICE_WAKE_INTERVAL_MS: u64 = 50;

/// 测试缝（change solution-multi-project D2）: 项目根 → solution 节点 id ——
/// 身份键是 `name`, fixture 的 name 由根末段推导（同 loader）。
#[cfg(test)]
pub(crate) fn sol_node_id(p: &std::path::Path) -> String {
    workspace_subsystem::solution_node_id(
        p.file_name()
            .map(|s| s.to_string_lossy().into_owned())
            .as_deref()
            .unwrap_or(""),
    )
}

impl TerminalApp {
    /// 启动入口: 默认读全局历史文件 (design D4)。
    ///
    /// 打开失败不从这里返回 — 经后台探测回主线程记录 `open_failure`
    /// 并 (正式构建) 对话框+退出; 返回 Err 的旧路径保留给 main 的防御分支。
    ///
    /// `startup` = Launcher 交棒的 path (design D2): `Some` → 开窗即异步
    /// 打开; `None` = 不启动打开流程 (测试缝 — 生产路径 Launcher 必给)。
    pub fn new(
        window: &mut Window,
        cx: &mut Context<Self>,
        startup: Option<PathBuf>,
    ) -> Result<Self, String> {
        Self::new_inner(
            window,
            cx,
            crate::launcher::history::default_path(),
            crate::host::theme_preference::default_path(),
            crate::host::settings_file::default_path(),
            startup,
        )
    }

    /// 启动接线 (design D2): **不再读历史、不再自动恢复** — 启动 path 由
    /// Launcher 选定后传入 (spec: Startup opens the Launcher before any
    /// workspace)。`history_path` 保留为写侧通道 (`commit_open` 的 push);
    /// 它同时是测试缝 (hermetic: 测试不碰真实应用数据目录)。
    pub fn new_inner(
        window: &mut Window,
        cx: &mut Context<Self>,
        history_path: PathBuf,
        theme_preference_path: PathBuf,
        settings_path: PathBuf,
        startup: Option<PathBuf>,
    ) -> Result<Self, String> {
        let key_bindings = {
            let app: &gpui::gpui_kit::App = cx;
            [
                // md 查看切换 (md-viewer-toggle task 3.1): context=None 任意
                // context 匹配 — MdView 无专属 key_context, 且无键位冲突
                platform_binding(app, "secondary-shift-m", ToggleMdView, None),
            ]
        };
        cx.bind_keys(key_bindings);

        // 服务层启动接线（阶段 B/C）：Skeleton 注册式装配 + 宿主端口适配器。
        let weak_for_ports = cx.weak_entity();
        let mut domains = crate::vm::assembly::bootstrap(Some(cx), Some(weak_for_ports))?;
        // change add-global-settings (spec: Saved value survives restart):
        // **启动回灌** —— 宿主读盘, 结果作参数写入共享句柄 (D25 只回灌不
        // 发起; ThemePrefVM note_loaded 同款)。装配期最早可得句柄处, 先于
        // shell 装配/菜单/面板/工厂的任何消费。
        let loaded = crate::host::settings_file::load_at(&settings_path);
        domains
            .settings
            .write()
            .expect("settings handle poisoned")
            .note_loaded(loaded);

        // 装配 DockArea 三槽（阶段 C：boot 3 族经已注册 PanelFactory 预建）。
        let weak_app = cx.weak_entity();
        let handles = domains.handles.clone();
        let shell::ShellParts {
            dock_area,
            workspace_overview,
            console_surface,
            asset_overview,
            missives_panel,
            mcp_panel,
            boot,
        } = shell::build(weak_app.clone(), window, cx, &handles, &domains.sealed);
        // 初始 console 面板 = 容器（embed group4：旧终端已删，容器即中槽）
        let console_panel = PanelId::from(console_surface.entity_id());
        // ---- task 3.4/3.5 (D8/D19/D20): 签账本 + 每槽对齐面 ----
        let tabs = cx.new(|_| crate::vm::tabs::TabsVM::default());
        let sealed = domains.sealed.clone();
        let mut mk_surface = |slot: crate::vm::tabs::Slot,
                              cx: &mut gpui::gpui_kit::Context<Self>| {
            cx.new(|cx| {
                crate::view::center::surface::TabSurface::new(
                    slot,
                    dock_area.clone(),
                    tabs.clone(),
                    weak_app.clone(),
                    sealed.clone(),
                    handles.clone(),
                    window,
                    cx,
                )
            })
        };
        let surface_center = mk_surface(crate::vm::tabs::Slot::Center, cx);
        let surface_right = mk_surface(crate::vm::tabs::Slot::Right, cx);
        let surface_left = mk_surface(crate::vm::tabs::Slot::Left, cx);
        {
            use crate::vm::tabs::TabKind;
            let console_key = crate::vm::tabs::TabKey::new(TabKind::Console, "main");
            let asset_key = crate::vm::tabs::TabKey::new(TabKind::AssetTree, "asset");
            let missives_key = crate::vm::tabs::TabKey::new(TabKind::Missives, "inbox");
            let mcp_key = crate::vm::tabs::TabKey::new(TabKind::Mcp, "mcp");
            surface_center.update(cx, |s, cx| s.seed(console_key, boot.console, cx));
            surface_right.update(cx, |s, cx| {
                s.seed(asset_key, boot.asset, cx);
                s.seed(missives_key, boot.missives, cx);
                s.seed(mcp_key, boot.mcp, cx);
            });
        }
        // 主题偏好 (add-theme-preference design D3/D4 门控 +
        // Theme::change 内部 refresh_windows 全窗热切换语义不变) + (add-theme-preference design D3/D4) + task 2.10 (D16 修正):
        // 读盘是宿主能力, 结果**作参数回灌** ThemePrefVM (VM 零 IO); 首次
        // apply 走 VM 脏门 (should_apply) 并记已应用位 —— 与 main.rs 启动期
        // 的预 apply 叠加时同值即跳过, 幂等口径不变。外观订阅门控与菜单
        // 勾选的读源一律改 `domains.theme_pref`。
        let theme_mode = crate::host::theme_preference::load_at(&theme_preference_path);
        domains.with_theme_pref_mut(Some(cx), |vm| vm.note_loaded(theme_mode));
        let appearance = crate::host::theme_preference::appearance_of(window.appearance());
        if let Some(target) = domains.theme_pref_of(Some(cx)).should_apply(appearance) {
            crate::host::theme_preference::apply_theme_preference(theme_mode, Some(window), cx);
            domains.with_theme_pref_mut(Some(cx), |vm| vm.note_applied(target));
        }
        let weak_for_theme = cx.weak_entity();
        let appearance_subscription = window.observe_window_appearance(move |window, cx| {
            // 门控在实体方法 (design D4); 实体不在 (窗口收尾) → 无事可做。
            // 转发而非内联: 外部测试无法触发 gpui 的 appearance observer
            // (`TestAppContext::test_window` 是 pub(crate)) — 直驱方法验证。
            if let Some(app) = weak_for_theme.upgrade() {
                app.update(cx, |app, cx| app.on_system_appearance_changed(window, cx));
            }
        });
        // ---- change asset-kameo-actor-pilot (task 4.1, design D6) ----
        // wake+snapshot 协议落地: 前台任务定时查 VM actor 快照版本,
        // 翻转才 notify 本域面板 —— 取代 `notify_panels` 的 asset 广播臂。
        // 定时器走 gpui 前台执行器: 测试可用 `advance_clock` 确定性驱动
        // (log_viewer `_poll` 同款模板)。**无回调跨线程**——服务/VM 侧
        // 永不触碰面板实体, 唤醒只表达"有新版"。
        let asset_wake = {
            let asset = domains.handles.asset.clone();
            let panel = asset_overview.clone();
            cx.spawn(async move |this, cx: &mut AsyncApp| {
                // 已绘版本 (wake 第一道门; 面板内 generation 比对是第二道门)
                let mut painted = 0u64;
                loop {
                    cx.background_executor()
                        .timer(std::time::Duration::from_millis(ASSET_WAKE_INTERVAL_MS))
                        .await;
                    // 效果消息: 失败点名回显 → notice 提示条 (change
                    // `migrate-notice-to-notice-subsystem` 3.3 改道)
                    for effect in asset.take_effects() {
                        match effect {
                            app_core::contract::asset::Effect::Notice(text) => {
                                // 转发口 (kameo tell 线程安全) + 根重绘。
                                let _ = this.update(cx, |app, cx| {
                                    app.domains.notify_notice(
                                        None,
                                        notice_subsystem::NoticeLevel::Error,
                                        text,
                                    );
                                    cx.notify();
                                });
                            }
                            // 注册自愈重试中 (D4.1): 非终局 → Warning
                            app_core::contract::asset::Effect::Retrying(text) => {
                                let _ = this.update(cx, |app, cx| {
                                    app.domains.notify_notice(
                                        None,
                                        notice_subsystem::NoticeLevel::Warning,
                                        text,
                                    );
                                    cx.notify();
                                });
                            }
                        }
                    }
                    let v = asset.version();
                    if v > painted {
                        let _ = this.update(cx, |app, cx| {
                            app.notify_kind(crate::vm::tabs::TabKind::AssetTree, cx);
                        });
                        let _ = panel.update(cx, |p, cx| p.on_data_changed(cx));
                        painted = asset.version();
                    }
                }
            })
        };
        // ---- change detail-content-file-subsystem D11: 开签口排水泵 ----
        // VM actor 线程无 window —— 只入域 Effect 队列; 本泵每拍取件走
        // `open_tab`（开签唯一实现: 新签 align 建面 / 既有签 select+回焦,
        // 账本语义不旁路）。定时器走 gpui 前台执行器 (asset wake 同款)。
        let detail_wake = {
            let detail = domains.handles.detail.clone();
            cx.spawn(async move |this, cx: &mut AsyncApp| {
                loop {
                    cx.background_executor()
                        .timer(Duration::from_millis(DETAIL_WAKE_INTERVAL_MS))
                        .await;
                    let effects = detail.take_effects();
                    if effects.is_empty() {
                        continue;
                    }
                    let _ = this.update(cx, |_app, cx| {
                        for effect in effects {
                            match effect {
                                app_core::contract::detail::Effect::OpenTab(key) => {
                                    let app_entity = cx.entity();
                                    let entity_id = cx.entity().entity_id();
                                    cx.defer(move |app| {
                                        app.with_window(entity_id, move |window, cx| {
                                            let _ = app_entity.update(cx, |app, cx| {
                                                app.open_tab(key.kind, key.key.clone(), window, cx);
                                            });
                                        });
                                    });
                                }
                            }
                        }
                    });
                }
            })
        };
        // ---- change workspace-kameo-migration (design D8) ----
        // workspace 域 wake: 前台任务定时查 VM actor 快照版本, 翻转才
        // 重绘本域面板 (旧 dispatch→notify_panels 广播臂的继任)。效果消息
        // (notice/打开落地/弹框) 由泵拍 `on_workspace_effects` 取件 (节奏
        // 与旧轮询等价, notice 时序不变)。定时器走 gpui 前台执行器:
        // 测试 `advance_clock` 确定性驱动 (asset 同款)。
        let workspace_wake = {
            let ws = domains.workspace.clone();
            cx.spawn(async move |this, cx: &mut AsyncApp| {
                // 已绘版本 (wake 第一道门)
                let mut painted = 0u64;
                loop {
                    cx.background_executor()
                        .timer(std::time::Duration::from_millis(WORKSPACE_WAKE_INTERVAL_MS))
                        .await;
                    let v = ws.version();
                    if v > painted {
                        // wake→paint 之间再落版不丢: 面板同步读当下最新
                        // 快照, 之后取回实际版本记为已绘 (第二读)。
                        let _ = this.update(cx, |app, cx| {
                            app.notify_panels(cx);
                        });
                        painted = ws.version();
                    }
                }
            })
        };
        // ---- change clean-batch-actor-migration (task 2.4, asset 同款) ----
        // missive 域 wake+snapshot 协议: 前台任务定时查 VM actor 快照版本,
        // 翻转才 notify 书信面板 —— 取代 `notify_panels` 的 missive 广播臂。
        // 本域无效果消息队列 (失败落 debug 回执/计数, 旧域同形)。
        let missive_wake = {
            let missive = domains.handles.missive.clone();
            let panel = missives_panel.clone();
            cx.spawn(async move |this, cx: &mut AsyncApp| {
                let mut painted = 0u64;
                loop {
                    cx.background_executor()
                        .timer(std::time::Duration::from_millis(MISSIVE_WAKE_INTERVAL_MS))
                        .await;
                    let v = missive.version();
                    if v > painted {
                        let _ = this.update(cx, |app, cx| {
                            app.notify_kind(crate::vm::tabs::TabKind::Missives, cx);
                        });
                        let _ = panel.update(cx, |p, cx| p.on_data_changed(cx));
                        painted = missive.version();
                    }
                }
            })
        };
        // ---- change add-mcp-subsystem: MCP 域 wake (版本翻转才 notify) ----
        let mcp_wake = {
            let mcp = domains.handles.mcp.clone();
            let panel = mcp_panel.clone();
            cx.spawn(async move |this, cx: &mut AsyncApp| {
                let mut painted = 0u64;
                loop {
                    cx.background_executor()
                        .timer(std::time::Duration::from_millis(MISSIVE_WAKE_INTERVAL_MS))
                        .await;
                    let v = mcp.version();
                    if v > painted {
                        let _ = this.update(cx, |app, cx| {
                            app.notify_kind(crate::vm::tabs::TabKind::Mcp, cx);
                        });
                        let _ = panel.update(cx, |p, cx| p.on_data_changed(cx));
                        painted = mcp.version();
                    }
                }
            })
        };
        // ---- change clean-batch-actor-migration (task 3.4) ----
        // lua 域效果取件: 注入失败点名落 notice 红条 (asset 同款)。
        // debug 视图的重绘由其自身 1s tick + 输入 observe 驱动 (既有设计),
        // 本任务只负责效果消息 —— 无回调跨线程。
        let lua_wake = {
            let lua = domains.handles.lua.clone();
            cx.spawn(async move |this, cx: &mut AsyncApp| {
                loop {
                    cx.background_executor()
                        .timer(std::time::Duration::from_millis(LUA_WAKE_INTERVAL_MS))
                        .await;
                    for effect in lua.take_effects() {
                        match effect {
                            app_core::contract::lua::Effect::Notice(text) => {
                                let _ = this.update(cx, |app, cx| {
                                    app.domains.notify_notice(
                                        None,
                                        notice_subsystem::NoticeLevel::Error,
                                        text,
                                    );
                                    cx.notify();
                                });
                            }
                        }
                    }
                }
            })
        };
        // ---- change clean-batch-actor-migration (task 4.4) ----
        // cpp 域效果取件: 注入/配置失败点名落 notice 红条。视图
        // 重绘由其自身 1s tick 驱动 (既有设计)。
        let cpp_wake = {
            let cpp = domains.handles.cpp.clone();
            cx.spawn(async move |this, cx: &mut AsyncApp| {
                loop {
                    cx.background_executor()
                        .timer(std::time::Duration::from_millis(CPP_WAKE_INTERVAL_MS))
                        .await;
                    for effect in cpp.take_effects() {
                        match effect {
                            app_core::contract::cpp::Effect::Notice(text) => {
                                let _ = this.update(cx, |app, cx| {
                                    app.domains.notify_notice(
                                        None,
                                        notice_subsystem::NoticeLevel::Error,
                                        text,
                                    );
                                    cx.notify();
                                });
                            }
                        }
                    }
                }
            })
        };
        // ---- change add-dialog-module task 5.2 (design D5): dialog 泵 ----
        // 共享效果队列取件: Open → 开 overlay / Close → 关 overlay。asset
        // wake 同款: 定时器走 gpui 前台执行器 (测试 advance_clock 确定性
        // 驱动), **无回调跨线程** —— 服务侧零面板触碰。
        let dialog_view =
            cx.new(|_cx| crate::view::dialog::DialogView::new(domains.dialog.clone()));
        let dialog_wake = {
            let dialog = domains.dialog.clone();
            let view = dialog_view.clone();
            cx.spawn(async move |_this, cx: &mut AsyncApp| {
                loop {
                    cx.background_executor()
                        .timer(Duration::from_millis(DIALOG_WAKE_INTERVAL_MS))
                        .await;
                    for effect in dialog.take_effects() {
                        match effect {
                            dialog_subsystem::Effect::Open { id, spec } => {
                                view.update(cx, |v, cx| v.open(id, spec, cx));
                            }
                            dialog_subsystem::Effect::Close { id } => {
                                view.update(cx, |v, cx| v.close(id, cx));
                            }
                        }
                    }
                }
            })
        };
        // ---- change add-notice-module task 5.2 (design D5): notice 泵 ----
        // 共享效果队列取件: Show → 上屏 / Close → 出槽。dialog_wake 同款:
        // 定时器走 gpui 前台执行器 (测试 advance_clock 确定性驱动), **无回调
        // 跨线程** —— 服务侧零面板触碰。
        let notice_view =
            cx.new(|_cx| crate::view::notice::NoticeView::new(domains.notice.clone()));
        let notice_wake = {
            let notice = domains.notice.clone();
            let view = notice_view.clone();
            cx.spawn(async move |_this, cx: &mut AsyncApp| {
                loop {
                    cx.background_executor()
                        .timer(Duration::from_millis(NOTICE_WAKE_INTERVAL_MS))
                        .await;
                    for effect in notice.take_effects() {
                        match effect {
                            notice_subsystem::Effect::Show { id, spec } => {
                                view.update(cx, |v, cx| v.show(id, spec, cx));
                            }
                            notice_subsystem::Effect::Close { id } => {
                                view.update(cx, |v, cx| v.close(id, cx));
                            }
                        }
                    }
                }
            })
        };
        let mut app = Self {
            last_handoff: None,
            // asset 域 wake 前台任务 (drop 即停; design D6)
            _asset_wake: asset_wake,
            _detail_wake: detail_wake,
            // workspace 域 wake 前台任务 (drop 即停; D8)
            _workspace_wake: workspace_wake,
            // missive 域 wake 前台任务 (drop 即停; clean-batch)
            _missive_wake: missive_wake,
            // lua 域效果取件任务 (drop 即停; clean-batch)
            _lua_wake: lua_wake,
            // cpp 域效果取件任务 (drop 即停; clean-batch)
            _cpp_wake: cpp_wake,
            // change add-dialog-module task 5.1/5.2: overlay 实体 + 前台泵
            dialog_view,
            _dialog_wake: dialog_wake,
            // change add-notice-module task 5.2: 提示条 overlay 实体 + 前台泵
            notice_view,
            _notice_wake: notice_wake,
            history_path,
            handles,
            theme_preference_path,
            settings_path,
            _update_task: None,
            _input_drain_task: None,
            _dialog_task: None,
            pending_idle_op: None,
            dialog_op: None,
            // task 2.8 (D23): 打开失败延后弹框位 —— advance_open 记,
            // 循环体 update 返回后 lease 外 surface_fatal (D8)。
            open_fatal: None,
            _appearance_subscription: appearance_subscription,
            tabs,
            surface_center,
            surface_right,
            surface_left,
            console_surface,
            console_panel,
            dock_area,
            menu_bar: None,      // 装配尾部由 menu::install 填入 (design D1)
            copy_enabled: false, // 装配期必无选区 (任务 3.2: 首帧即灰显)
            workspace_overview,
            asset_overview,
            missives_panel,
            mcp_panel,
            domains,
            _mcp_wake: mcp_wake,
        };
        // Launcher 交棒的 path → 异步打开 (design D2/A1); `None` = 不启动
        // 打开流程 (测试缝 — 生产路径 Launcher 必给, spec 不允许跳过)。
        if let Some(path) = startup {
            app.begin_open(path, cx);
        }
        // 内置 debug sections 装配期注册 (add-debug-console 8.1, design
        // D11: 注册表先填充, 菜单后构建一次)。release 下 debug 模块为空壳
        // → 调用点同 cfg (debug_tabs 字段同款)。
        #[cfg(debug_assertions)]
        crate::view::debug::register_builtin();
        // 内置配置面板装配期注册 (service-config 2.2, design D3): 注册表
        // 先填充, 菜单后构建一次 — 与 debug 同序; **release 也走** (机制
        // 非 debug 专属)。生产零内置面板 (design D6), 探针仅 cfg(test)。
        crate::view::settings::register_builtin();
        // change cpp-language-subsystem 5.2: 首个真实注册者 — clangd 配置
        // 面板进 service-config 注册表 (release 级, design D1/D8) →
        // View > Settings… 可开; 注册在菜单构建前 (design D11 同序)。
        crate::view::settings::register(crate::view::settings::ConfigPanel {
            id: "cpp.clangd",
            title: "C++ (clangd)",
            factory: |_, cx, app, handles| {
                let _ = app;
                cx.new(|cx| {
                    cpp_language_subsystem::ClangdConfigView::new(
                        cx,
                        handles.cpp.clone(),
                        handles.workspace.clone(),
                    )
                })
                .into()
            },
        });
        // change add-global-settings 3.3: General 设置面板进 service-config
        // 注册表 (release 级, 与 clangd 同位) → View > Settings… 可开;
        // 注册在菜单构建前 (design D11 同序)。数据经注入句柄 (R2), 保存经
        // `save_pi_agent_path` (单写者)。
        crate::view::settings::register(crate::view::settings::ConfigPanel {
            id: "app.general",
            title: "General",
            factory: |_, cx, app, handles| {
                cx.new(|_| {
                    crate::view::settings::general::GeneralSettingsView::new(
                        app,
                        handles.settings.clone(),
                    )
                })
                .into()
            },
        });
        // change add-agent-templates D6: Agent Templates 配置面板进注册表
        // (release 级, 与 clangd/general 同位) → View > Settings… 可开。
        crate::view::settings::register(crate::view::settings::ConfigPanel {
            id: "agent.templates",
            title: "Agent Templates",
            factory: |_, cx, app, handles| {
                let _ = app;
                cx.new(|cx| agent_subsystem::AgentTemplatesView::new(cx, handles.sessions.clone()))
                    .into()
            },
        });
        // change add-mcp-settings-panel 4.1: MCP 设置面板进注册表 (release 级,
        // 与上面三个同位) → View > Settings… 可开; 右槽 MCP 面板空白区右键
        // 开同 id 的签 (dedup 聚焦同一张)。
        crate::view::settings::register(crate::view::settings::ConfigPanel {
            id: "mcp",
            title: "MCP",
            factory: |_, cx, app, handles| {
                let _ = app;
                cx.new(|cx| {
                    mcp_subsystem::view::settings::McpSettingsView::new(cx, handles.mcp.clone())
                })
                .into()
            },
        });
        // 应用菜单栏 (add-debug-console 6.1/6.3, specs/app-menu-bar): 装配
        // 完成后构建一次 (design D11) + 接 Debug 菜单项 action 分发 (6.3)。
        // bind_keys 在前 — macOS 建菜单项时读 keymap 出快捷键提示 (⌘C)。
        // win-in-window-app-menu-bar design D1: install 内先 set_app_menus
        // 再建 AppMenuBar, 返回值存入字段 (macOS 恒 None)。
        let theme_mode = app.domains.theme_pref_of(Some(&*cx)).mode;
        app.menu_bar = crate::view::menu::install(cx, app.copy_enabled, theme_mode);
        Ok(app)
    }

    /// 点 project 行: 只切该行折叠状态 (spec: Project row collapse
    /// toggle — 不切 active/tab, 不抢焦点; 载荷 = root PathBuf 稳定身份)。
    #[allow(dead_code)]
    pub fn toggle_project_collapse(&mut self, root: &Path, cx: &mut Context<Self>) {
        let _ = cx;
        let Some(on) = self
            .handles
            .workspace
            .snapshot()
            .workspace
            .as_ref()
            .map(|ws| !ws.collapsed_projects.contains(root))
        else {
            return;
        };
        self.handles
            .workspace
            .collapse_project(root.to_path_buf(), on);
    }

    /// 用户点了 Solution 行: 只切该行折叠 (change solution-overview D2 —
    /// 分组头左键 = 纯折叠, 无打开语义; 易失不持久化)。
    #[allow(dead_code)]
    pub fn toggle_solution_collapse(&mut self, solution_id: &str, cx: &mut Context<Self>) {
        let _ = cx;
        let Some(on) = self
            .handles
            .workspace
            .snapshot()
            .workspace
            .as_ref()
            .map(|ws| !ws.collapsed_solutions.contains(solution_id))
        else {
            return;
        };
        self.handles
            .workspace
            .collapse_solution(solution_id.to_string(), on);
    }

    /// 会话创建单缝 (change `add-agent-templates` D4: 单入口 `agent.create`
    /// 打开模板选择器; 确认后服务直接建会话，失败 notice 点名)。
    #[allow(dead_code)]
    pub fn create_agent(
        &mut self,
        location: agent_subsystem::contract::SessionLocation,
        cx: &mut Context<Self>,
    ) {
        if self.handles.workspace.snapshot().workspace.is_none() {
            return; // 无工作区 (入口本不该渲染)
        }
        if self.handles.sessions.begin_create(location) {
            self.kick_input_drain(cx);
        } else {
            self.domains
                .notify_dialog("创建会话失败: route: target not available".to_string());
        }
    }

    /// 保存 agent 模板（面板经服务 ask；失败由 sessions 域 notice 点名）。
    #[allow(dead_code)]
    pub fn submit_agent_template_save(&mut self, draft: TemplateDraft) -> bool {
        self.handles.sessions.save_template(draft)
    }

    /// 删除 agent 模板（面板经服务 ask；失败 notice 点名）。
    #[allow(dead_code)]
    pub fn submit_agent_template_delete(&mut self, id: TemplateId) -> bool {
        self.handles.sessions.delete_template(id)
    }

    /// 关闭前是否需征求中断同意（change `graceful-session-close` design D5
    /// 三态的**纯判决** —— 无头可测；弹框外壳本身走 rfd 不测，见 design D2）。
    ///
    /// - 清单里没有该会话 / `Exited` → `false`：无可中断，直接关（失败走
    ///   红条，与旧路径同位 —— 否则未知 id 会被问"要中断吗"）；
    /// - `Some(true)` idle → `false`：零打扰；
    /// - `Some(false)` 忙 / `None` 不可答 → `true`：**保守**弹框。
    pub(crate) fn needs_interrupt_confirm(
        status: Option<agent_subsystem::contract::SessionStatus>,
        idle: Option<bool>,
    ) -> bool {
        use agent_subsystem::contract::SessionStatus;
        match status {
            None | Some(SessionStatus::Exited) => false,
            Some(_) => idle != Some(true),
        }
    }

    /// 用户点了某个 agent 的 "×" —— **先查 idle**（change
    /// `graceful-session-close` design D5）：回执经泵入 [`Self::on_close_idle`]
    /// 三态分派，非 idle / 不可答才弹框征求中断同意（spec: Interrupt
    /// confirmation before closing a busy session）。投递即败与旧路径同位
    /// 红条点名（spec: Session control failure feedback）。
    #[allow(dead_code)]
    pub fn close_agent(&mut self, id: SessionId, cx: &mut Context<Self>) {
        if self.handles.sessions.ask_idle(id) {
            // design D6 配对：受理才落槽——投递即败不污染单槽（与回执
            // 单槽同序同覆盖）。
            self.pending_idle_op = Some((id, IdleOp::Close));
        } else {
            self.domains
                .notify_dialog("关闭会话失败: route: target not available".to_string());
            cx.notify();
        }
    }

    /// 组件退出意图（`/quit`、500ms 内双击 ctrl+c、空输入 ctrl+d —— spec
    /// `Observed subprocess exit` 的 quit 触发面；task 4.2）：与 × 同走
    /// `ask_idle` 三态判决（design D6：idle/Exited 直退零打扰、忙弹确认），
    /// 执行体换 [`IdleOp::Quit`]（退进程、留行转红）。
    pub fn quit_intent(&mut self, id: SessionId, cx: &mut Context<Self>) {
        if self.handles.sessions.ask_idle(id) {
            self.pending_idle_op = Some((id, IdleOp::Quit));
        } else {
            self.domains
                .notify_dialog("退出会话失败: route: target not available".to_string());
            cx.notify();
        }
    }

    /// idle 回执三态分派（design D5 判决 + D6 动词配对）：按 id 取回
    /// 配对的执行体（无配对/陈槽 → Close 兑底，既有关闭语义逐字不变）；
    /// `Exited` / idle → 直接执行（零打扰）；忙 / **不可答** → 弹框
    /// （保守：宁可多问一次，绝不静默中断在跑的轮次）。
    fn on_close_idle(&mut self, id: SessionId, idle: Option<bool>, cx: &mut Context<Self>) {
        let status = self
            .domains
            .sessions_view()
            .and_then(|v| v.sessions.iter().find(|s| s.id == id).map(|s| s.status));
        let op = match self.pending_idle_op.take() {
            Some((pid, op)) if pid == id => op,
            // 非本回执的槽（连问竞态）：留给它自己的回执，本条按 Close 兑底。
            other => {
                if other.is_some() {
                    self.pending_idle_op = other;
                }
                IdleOp::Close
            }
        };
        if Self::needs_interrupt_confirm(status, idle) {
            self.confirm_close(op, id, cx);
        } else {
            self.finish_op(op, id, cx);
        }
    }

    /// 执行体分派（design D6）：`Close` → 既有摘行关闭，`Quit` → 留行退出。
    fn finish_op(&mut self, op: IdleOp, id: SessionId, cx: &mut Context<Self>) {
        match op {
            IdleOp::Close => self.finish_close(id, cx),
            IdleOp::Quit => self.finish_quit(id, cx),
        }
    }

    /// 关闭执行体（`close_agent` 拆分后的原主体：经服务 ask 关闭；
    /// 失败 notice 点名 —— spec delta 场景 1）。
    fn finish_close(&mut self, id: SessionId, cx: &mut Context<Self>) {
        if self.handles.sessions.close(id) {
            self.kick_input_drain(cx);
        } else {
            self.domains
                .notify_dialog("关闭会话失败: route: target not available".to_string());
        }
    }

    /// Quit 执行体（task 4.3；design D5 动词分野）：经服务 `Quit` 退进程、
    /// **留行**——退出经 liveness 链下一拍转 `exited`（红点 + 断开通知，
    /// 与 `/exit` 自退同下游）。投递即败红条点名（与关闭路径同款）。
    fn finish_quit(&mut self, id: SessionId, cx: &mut Context<Self>) {
        if self.handles.sessions.quit(id) {
            self.kick_input_drain(cx);
        } else {
            self.domains
                .notify_dialog("退出会话失败: route: target not available".to_string());
        }
    }

    /// 弹框**外壳**（design D2，沿用 `launcher::confirm_create` 惯例）：
    /// 只管 rfd（文案按动词参数化），判决副作用全在
    /// [`Self::on_close_decision`]（无头可测）；动词落 `dialog_op` 单槽
    /// （与 `_dialog_task` 同寿命）供决策取用。
    fn confirm_close(&mut self, op: IdleOp, id: SessionId, cx: &mut Context<Self>) {
        self.dialog_op = Some(op);
        let (title, desc) = match op {
            IdleOp::Close => (
                "Interrupt and close?",
                "This session is still running. Interrupt it and close?",
            ),
            IdleOp::Quit => (
                "Interrupt and quit?",
                "This session is still running. Interrupt it and quit?",
            ),
        };
        let task = cx.spawn(async move |this, cx: &mut AsyncApp| {
            // 门控外壳 (change no-native-dialogs-in-tests): 测试构建 no-op
            // 立即回"取消", 不弹原生框; 判决副作用仍在 on_close_decision。
            let yes = crate::host::dialogs::ask_confirm(
                title,
                desc,
                crate::host::dialogs::ConfirmLevel::Warning,
            )
            .await;
            let _ = this.update(cx, |this, cx| this.on_close_decision(yes, id, cx));
        });
        self._dialog_task = Some(task);
    }

    /// 弹框**决策执行体**（rfd 之外的全部副作用 —— 无头可测）：取回
    /// 在途动词（缺省 Close = 既有语义），确认 → 按动词执行；取消 → 取消
    /// 槽位并让会话与 active 投影**逐字不变**（spec: Cancelling keeps the
    /// session）。
    fn on_close_decision(&mut self, confirmed: bool, id: SessionId, cx: &mut Context<Self>) {
        let op = self.dialog_op.take().unwrap_or(IdleOp::Close);
        if confirmed {
            self.finish_op(op, id, cx);
        }
    }

    /// View > Theme 切换的五步链路 (add-theme-preference 3.2, design D5):
    /// ① 字段真源 → ② apply (System → 窗口外观; pinned → 钉住) → ③ 落盘
    /// (失败仅日志, 便利数据语义, history 同款) → ④ 推活会话 (theming
    /// req5: theme change updates live sessions) → ⑤ 重建菜单 (in-window
    /// 勾选走 reload; 原生额外 set_menus — checked 只在建 NSMenu 时落
    /// setState, validateMenuItem 只回 enabled。菜单项点击后原菜单必已关,
    /// 无 disturb 风险; 通用 rebuild 通路不加它 — 选区边沿重建会打断正
    /// 开着的原生菜单, 违反 Copy req 的 "does not close or reopen")。
    /// `pub(crate)`: 菜单 action 监听 (`crate::view::menu::install`) 转发到此。
    pub(crate) fn set_theme_mode(
        &mut self,
        mode: ThemePreference,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        // task 2.10 (D16 修正): 判决与状态入 ThemePrefVM —— set_mode 返回
        // false = 同值重选, 三板斧 (apply/save/rebuild) 整段跳过; 写盘仍是
        // 宿主能力, 失败以参数回灌成 VM 状态 (save_error, 今天只进日志)。
        if !self
            .domains
            .with_theme_pref_mut(Some(&mut *cx), |vm| vm.set_mode(mode))
        {
            return;
        }
        crate::host::theme_preference::apply_theme_preference(mode, Some(window), cx);
        let target = mode.target(crate::host::theme_preference::appearance_of(
            window.appearance(),
        ));
        self.domains
            .with_theme_pref_mut(Some(&mut *cx), |vm| vm.note_applied(target));
        match crate::host::theme_preference::save_at(mode, &self.theme_preference_path) {
            Ok(()) => self
                .domains
                .with_theme_pref_mut(Some(cx), |vm| vm.note_save_err(None)),
            Err(e) => {
                app_core::log::warn!("theme preference save failed: {e}"); // 便利数据: 不红条
                self.domains
                    .with_theme_pref_mut(Some(cx), |vm| vm.note_save_err(Some(e)));
            }
        }
        self.rebuild_menus(cx);
        cx.set_menus(crate::view::menu::build(self.copy_enabled, mode));
    }

    /// 保存 pi agent 路径 (change add-global-settings design D5): **校验 →
    /// 落盘 → 更新共享句柄**（工厂每 spawn 重读, 下一个会话即用 —— D4 晚
    /// 绑定）。校验 (须指名已存在文件, `validate_agent_path`) 失败 → `Err`
    /// 点名且**存储值不动** (spec: An invalid value SHALL NOT be persisted)；
    /// 落盘失败 → `Err` 描述, 同样不动句柄。成功 `Ok(())`。
    ///
    /// `settings.json` 的单写者 (宿主半边模块 doc 同款纪律)；面板经
    /// 弱 app 调用, Err 文案由面板行内呈现。
    pub fn save_pi_agent_path(&self, value: &str) -> Result<(), String> {
        let trimmed = value.trim();
        crate::host::settings_file::validate_agent_path(trimmed)?;
        let new = crate::vm::settings::AppSettings {
            pi_agent_path: trimmed.to_string(),
        };
        crate::host::settings_file::save_at(&new, &self.settings_path)?;
        *self
            .handles
            .settings
            .write()
            .expect("settings handle poisoned") = new;
        Ok(())
    }

    /// 系统外观变化的实体侧处理 (add-theme-preference design D4 门控):
    /// 偏好 System → sync 到当前窗口外观 + 推会话; 钉住 (light/dark) →
    /// 忽略系统翻转 (spec: Pinned preference holds against system changes)。
    /// 外观订阅闭包与测试都走这里 — 闭包只做实体转发。
    fn on_system_appearance_changed(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        // task 2.10 (D16 修正): 门控判据仍是"是否 System"—— 外观事件本身
        // 就是边沿, 不得再加脏门吞掉"人为拧偏后拉回"的自证场景
        // (spec: System follows appearance; 已应用位只记不拦)。
        // 钉住态忽略系统翻转 (spec: Pinned preference holds against
        // system changes)。窗口事实折算成 `Appearance` 作参数进 VM (D25)。
        if self.domains.theme_pref_of(Some(cx)).mode != ThemePreference::System {
            return; // 钉住态: 系统外观变化不生效
        }
        let appearance = crate::host::theme_preference::appearance_of(window.appearance());
        gpui::gpui_kit::component::theme::Theme::sync_system_appearance(Some(window), cx);
        self.domains
            .with_theme_pref_mut(Some(cx), |vm| vm.note_applied(appearance));
        // embed group4：TuiTheme 服务注入退役 —— 组件随框架全局 Theme 热切换
        // (spec: Theme change updates live sessions — 不重启、不丢 scrollback)
    }

    /// 把一个键送给 active session (tell, D6 静默; 输入注入归服务)。
    /// active 会话身份 — 一律读 sessions 投影 (change solution-overview:
    /// 真值在服务, GUI 不再存本地字段; 服务未起 → None, 与旧字段初值同义)。
    pub(crate) fn active_session(&self, _cx: &gpui::gpui_kit::App) -> Option<SessionId> {
        self.handles.sessions.sessions_view().and_then(|v| v.active)
    }

    /// 发起一次工作区打开 (Launcher 交棒 / picker 确认后): epoch++ 后台探测
    /// +加载, 回主线程按 epoch 提交 (design D5: 旧结果丢弃)。返回本次
    /// epoch (测试观测)。
    ///
    /// 原 `request_workspace_open` (picker + 三支门控) 已随切换口删除,
    /// rfd 胶水归入 `crate::launcher` (launcher-startup 4.2)。
    pub fn begin_open(&mut self, path: PathBuf, cx: &mut Context<Self>) -> u64 {
        // change workspace-kameo-migration (D2): probe+load 合一进服务
        // `open(path)` 单 ask —— 本函数只剩命令出口（代际/死线/回执全在
        // VM actor 内, `LoadState`/后台 probe task/`advance_open` 轮询退役）。
        // 旧返回值 = epoch（调用方均不消费）; 保留签名, 恒 0。
        self.open_fatal = None; // 上一次的延后对话框作废
        if !self.handles.workspace.open(path.clone()) {
            // 投递即败 (信箱满/actor 停): 点名 (fail-fast 口) —— 转发口落日志
            let msg = "打开工作区失败: workspace vm 不可达".to_string();
            self.domains.notify_dialog(msg);
        }
        let _ = cx;
        0
    }

    // change workspace-kameo-migration: `advance_open`（超时臂/submit
    // 重试/回执拉取三段轮询）随 `LoadState` 退役 —— 打开结局经 VM 效果
    // 队列（wake 取件）落地, 见 `on_workspace_effect`。

    /// 打开落地的 **shell 半边**（VM 效果 `OpenLanded` 驱动, D25: IO 在
    /// 壳、事实作参数）：清场/落树已由 VM 在 actor 内完成（B2 判决+发信），
    /// 这里只跑壳侧 IO 副作用 —— 历史置顶、注册/绑定同步、重绘。
    /// 对话框延后: `Fatal` 效果只记 `open_fatal`, 消费点在 lease **外**
    /// (D8: 阻塞弹框不得位于 update 内)。
    fn on_open_landed(&mut self, path: PathBuf, cx: &mut Context<Self>) {
        // 历史置顶 (便利数据: 失败仅日志, 不红条 — 非 workspace 配置)。
        // merge-workspace-domain 2.2/2.3: **B 类数据不进 VM** —— 判决在
        // 纯函数 `push_mru`, 读盘/写盘都是 shell 调用 (D25); `save_recent_at`
        // 保留文件里的 version/legacy_seeded。
        let mut entries = History::load_at(&self.history_path).recent;
        push_mru(&mut entries, path.clone());
        if let Err(e) = History::save_recent_at(&self.history_path, &entries) {
            app_core::log::warn!("workspace history save failed: {e}");
        }
        // 资产注册经装配单点 (handoff 交树); 书信随工作区绑定。
        self.sync_asset_registration(cx);
        self.sync_missive_workspace(cx);
        self.sync_agent_workspace(cx);
        self.sync_mcp_workspace(cx);
        cx.notify();
        self.notify_panels(cx);
    }

    /// workspace 域效果取件（wake 每拍调用; asset 效果同款通路）：
    /// `Notice` → notice 红条（Error）; `Completed` → notice 提示条（Info,
    /// D4.1）; `OpenLanded` → shell 半边; `Fatal` →
    /// 记 `open_fatal`（lease 外消费点弹框）; `FormSuccess` → 表单自关。
    fn on_workspace_effects(&mut self, cx: &mut Context<Self>) {
        for effect in self.handles.workspace.take_effects() {
            match effect {
                app_core::contract::workspace::Effect::Notice(action, text) => {
                    // 转发 notice 提示条 —— 路由判归属 + `[notice]` 日志镜像
                    // 都收口在转发口 (change migrate-notice… D2)。
                    self.domains.notify_notice(
                        action.as_deref(),
                        notice_subsystem::NoticeLevel::Error,
                        text,
                    );
                }
                app_core::contract::workspace::Effect::Completed(action, text) => {
                    // 成功完成 → Info (D4.1: 级别由变体携带, 不按文案前缀判)
                    self.domains.notify_notice(
                        action.as_deref(),
                        notice_subsystem::NoticeLevel::Info,
                        text,
                    );
                }
                app_core::contract::workspace::Effect::OpenLanded(path) => {
                    self.on_open_landed(path, cx);
                }
                app_core::contract::workspace::Effect::Fatal(msg) => {
                    // 测试构建 surface_fatal = no-op, 观测面走 open_failure
                    // (VM 快照) 与本延后位。
                    self.open_fatal = Some(msg);
                }
            }
        }
    }

    /// 右键菜单项 → solution 动作 ask (change solution-overview 4.3)。
    ///
    /// - **label 取自描述符** (design D3: label 归服务) — 由面板透传。
    /// - **args 现场构造** (design D4 修订 — 甲): 视图由 `checked` 取反,
    ///   不预构建 `Payload`(D3: 预构建会冻结快照期的值)。
    /// - 无参动作 `args = None`, 服务从自己持有的状态现算。
    #[allow(dead_code)]
    pub(crate) fn invoke_solution_action(
        &mut self,
        node: &str,
        action_id: &str,
        label: &str,
        checked: Option<bool>,
        cx: &mut Context<Self>,
    ) {
        // delete-worktree 的会话前置门（change solution-git-worktree 5.1,
        // design D3 路线 A; agent-worktree-sessions D2 删前清场）：invoke
        // **前**查会话投影 —— 属主 project 或 worktree 根下有会话（任何
        // 状态, 含 Exited）→ notice 拦下, 不发消息。
        // 服务端只跑 git 自己的干净门（D2）, 两门各司其职。
        //
        // change workspace-kameo-migration (D5 细化): 比较键不再落字段 ——
        // 门的唯一消费点就是本 invoke, 键在边界从快照现算 (canon 是 IO,
        // 住 shell; D26 事件边界先规范后入参语义不变)。判决本体 =
        // 纯函数 `worktree_gate` (零 IO, 三面覆盖测试随迁域 crate)。
        if action_id == workspace_subsystem::ACTION_DELETE_WORKTREE {
            let wt_canon = crate::host::canonicalize_or_self(std::path::Path::new(node));
            let reason = {
                let snap = self.handles.workspace.snapshot();
                let tree = snap.tree_view_override.as_ref().or(snap.tree_view.as_ref());
                let projects = tree
                    .map(crate::vm::Domains::gate_projects_of)
                    .unwrap_or_default();
                let sessions = snap
                    .sessions_view
                    .as_ref()
                    .map(crate::vm::Domains::gate_sessions_of)
                    .unwrap_or_default();
                workspace_subsystem::vm::worktree_gate(&wt_canon, &projects, &sessions)
                    .map(|(owner, busy)| format!("{owner} 下有 agent 会话 ({busy})"))
            };
            if let Some(reason) = reason {
                self.domains.notify_dialog(format!("{label}失败: {reason}"));
                cx.notify();
                self.notify_panels(cx);
                return;
            }
        }
        // typed args 分派留契约 (D6): create-worktree → 默认名 (OQ2 表单
        // 未就绪的过渡), configure → 开关反值, 其余动作无 args。
        let args = workspace_subsystem::action_args(action_id, node, checked);
        // change workspace-kameo-migration (D3): 动作经 VM 命令 (VM 内 ask
        // 服务, 嵌入式回执)。
        let ok = self.handles.workspace.op(
            workspace_subsystem::ActionInvoke {
                node: Some(node.to_string()),
                action_id: action_id.to_string(),
                args,
            },
            label.to_string(),
        );
        if !ok {
            // 投递即败 (信箱满/actor 停): 点名 (fail-fast 口) —— 转发口落日志
            let msg = format!("{label}失败: workspace vm 不可达");
            self.domains.notify_dialog(msg);
        }
        cx.notify();
        self.notify_panels(cx);
    }

    /// Create ask 发送点（表单签提交与测试共用缝; change solution-service
    /// 5.2 / solution-config-tab 3.1）。幂等前置检与 Server 同一
    /// ValidChecker（design D6）: 同 `name` 已存在 → 原样不变（change
    /// solution-multi-project D2: 身份键 = name）；成员被占（别的
    /// solution / project 根）同样早退 —— 发出去也会被服务的写入前
    /// 自检拒, 这里保住「重复 = 零变化」的旧行为。提交入信箱即置
    /// `sol_config_inflight`（回执成败由 `poll_sessions` 消费 → 行内
    /// 错误 / 成功自关, specs/project-model delta 结果分支）。
    ///
    /// 两个 flag = 创建时指定的配置（change solution-create-flags D1）:
    /// 表单勾选原样透传, `None` 语义在服务端（未指定 → enabled）。
    /// `paths` 按行序（change solution-multi-project D7）。
    #[allow(dead_code)]
    pub(crate) fn request_create_solution(
        &mut self,
        name: String,
        paths: Vec<PathBuf>,
        register_to_asset_manager: bool,
        git_enabled: bool,
        cx: &mut Context<Self>,
    ) {
        let _ = cx;
        let snap = self.handles.workspace.snapshot();
        if snap.workspace.is_none() {
            return;
        }
        let tree = snap.tree_view_override.as_ref().or(snap.tree_view.as_ref());
        let dup = tree.is_some_and(|t| {
            workspace_subsystem::create_is_noop(&t.solutions, &name)
                || paths.iter().any(|p| {
                    workspace_subsystem::path_taken(&t.solutions, p)
                        || t.tree().projects.iter().any(|proj| proj.root == *p)
                })
        });
        if dup {
            return; // spec: Re-adding an existing solution changes nothing
        }
        // 写入口单点 (design D6): create 也经 VM 命令 (D3 台账蒸发)。
        let ok = self.handles.workspace.op(
            workspace_subsystem::ActionInvoke {
                node: None,
                action_id: SOL_ACTION_CREATE.to_string(),
                args: Some(app_core::vocab::payload::Payload::new(SolCreateReq {
                    name,
                    paths,
                    register_to_asset_manager: Some(register_to_asset_manager),
                    git_enabled: Some(git_enabled),
                })),
            },
            "添加 solution".to_string(),
        );
        if ok {
            self.handles.workspace.form_start();
        } else {
            // 在途位本未置, 行内错误显式落 (转发口的路由只对在途表单生效)
            let msg = "添加 solution 失败: workspace vm 不可达".to_string();
            self.handles.workspace.form_fail(msg.clone());
            self.domains.notify_dialog(msg);
        }
    }

    /// configure ask 发送点（edit 签提交与测试共用缝; change
    /// solution-config-panel 4.1, design D4）：一次 invoke 携带
    /// `ConfigureReq` 两面值 + **整表成员列表**（change
    /// solution-multi-project D5），目标 = `node`（服务端从 node 解, 无
    /// 单独 target 字段）。**不置 `sol_config_inflight`** — edit 签不自关
    /// （specs/project-model: SHALL stay open after submitting）, 回执成败
    /// 由既有 notice 链路按 action_id 路由（design D8）。
    ///
    /// **摘除会话门**（change solution-multi-project D6, 与 delete-worktree
    /// 的 `worktree_gate` 同纪律）: invoke **前**判 —— 被摘的 project root
    /// 下（或其已注册 worktree 根下）有任意状态的会话（含 `Exited`）→
    /// notice 点名占住它的会话, **不发 invoke**（服务端不持会话镜像,
    /// 门只能在视图侧 invoke 边界跑）。
    #[allow(dead_code)]
    pub(crate) fn request_configure_solution(
        &mut self,
        node: String,
        register_to_asset_manager: bool,
        git_enabled: bool,
        paths: Vec<PathBuf>,
        cx: &mut Context<Self>,
    ) {
        let _ = cx;
        let snap_all = self.handles.workspace.snapshot();
        if snap_all.workspace.is_none() {
            return;
        }
        let reason = {
            let snap = snap_all.clone();
            let tree = snap.tree_view_override.as_ref().or(snap.tree_view.as_ref());
            let canon = crate::host::canonicalize_or_self;
            // 现存成员（本次将被整表替换掉的那份）→ 与新表的差集 = 被摘 root
            let stored: Vec<PathBuf> = tree
                .and_then(|t| {
                    t.solutions
                        .iter()
                        .find(|i| workspace_subsystem::solution_node_id(i.name()) == node)
                        .map(|i| i.paths().to_vec())
                })
                .unwrap_or_default();
            let fresh: Vec<PathBuf> = paths.iter().map(|p| canon(p)).collect();
            let removed: Vec<PathBuf> = stored
                .iter()
                .filter(|p| !fresh.contains(&canon(p)))
                .map(|p| canon(p))
                .collect();
            let projects = tree
                .map(crate::vm::Domains::gate_projects_of)
                .unwrap_or_default();
            let sessions = snap
                .sessions_view
                .as_ref()
                .map(crate::vm::Domains::gate_sessions_of)
                .unwrap_or_default();
            workspace_subsystem::vm::removal_gate(&removed, &projects, &sessions)
                .map(|(proj, busy)| format!("{proj} 下有 agent 会话 ({busy})"))
        };
        if let Some(reason) = reason {
            let msg = format!("配置 solution失败: {reason}");
            self.domains.notify_dialog(msg);
            cx.notify();
            self.notify_panels(cx);
            return; // 不发 invoke: 拒绝的提交什么也不改
        }
        let ok = self.handles.workspace.op(
            workspace_subsystem::ActionInvoke {
                node: Some(node),
                action_id: SOL_ACTION_CONFIGURE.to_string(),
                args: Some(app_core::vocab::payload::Payload::new(SolConfigureReq {
                    register_to_asset_manager: Some(register_to_asset_manager),
                    git_enabled: Some(git_enabled),
                    paths: Some(paths),
                })),
            },
            "配置 solution".to_string(),
        );
        if !ok {
            // 投递即败 (信箱满/actor 停): 点名 (fail-fast 口, 同 create)
            let msg = "配置 solution 失败: workspace vm 不可达".to_string();
            self.domains.notify_dialog(msg);
        }
        cx.notify();
        self.notify_panels(cx);
    }

    /// 测试缝（change solution-multi-project D2）: 旧形态 create —— 单
    /// path, `name` 由根末段推导（同 loader）, 调用点零改写。
    #[cfg(test)]
    pub(crate) fn request_create_solution_at(
        &mut self,
        path: PathBuf,
        register_to_asset_manager: bool,
        git_enabled: bool,
        cx: &mut Context<Self>,
    ) {
        let name = path
            .file_name()
            .map(|s| s.to_string_lossy().into_owned())
            .unwrap_or_default();
        self.request_create_solution(name, vec![path], register_to_asset_manager, git_enabled, cx);
    }

    /// 测试缝: 旧形态 configure —— 只翻 flag, 成员沿用镜像里的整表
    /// （= "paths 不动" 的语义）。
    #[cfg(test)]
    pub(crate) fn request_configure_solution_at(
        &mut self,
        node: String,
        register_to_asset_manager: bool,
        git_enabled: bool,
        cx: &mut Context<Self>,
    ) {
        let paths = self
            .domains
            .tree_view(Some(cx))
            .and_then(|t| {
                t.solutions
                    .iter()
                    .find(|i| workspace_subsystem::solution_node_id(i.name()) == node)
                    .map(|i| i.paths().to_vec())
            })
            .unwrap_or_default();
        self.request_configure_solution(node, register_to_asset_manager, git_enabled, paths, cx);
    }

    /// 树镜像变更 → 资产注册 (handoff 交树 = 注册唯一来源, 全量替换语义;
    /// change solution-service 5.1/5.2/5.4 装配单点)。**交树投影**未变 →
    /// 零动作 (O(1) 比对) — 层级里的描述符变化不进这个比对。
    fn sync_asset_registration(&mut self, cx: &mut Context<Self>) {
        // 投影现算后即脱离借用 — 后面要改 self.last_handoff
        let snap = self.handles.workspace.snapshot();
        let tree = snap.tree_view_override.as_ref().or(snap.tree_view.as_ref());
        let Some(handoff) = tree.map(|s| s.handoff()) else {
            return;
        };
        let Some(path) = snap.workspace.as_ref().map(|w| w.path.clone()) else {
            return;
        };
        if matches!(&self.last_handoff, Some((p, h)) if *p == path && *h == handoff) {
            return;
        }
        // ---- Project → 纯结构 DTO（design D3 修订：只做字段映射，
        // 不读文件、不带 filters —— 过滤集由服务每次枚举现场供给）----
        let projects: Vec<asset_subsystem::contract::ProjectRegistration> = handoff
            .projects
            .iter()
            .map(|d| project_model::Project::from_desc(d).to_registration())
            .collect();
        let reg = asset_subsystem::contract::AssetRegistration {
            workspace_dir: path.clone(),
            projects,
        };
        // 提交失败（服务尚未 Available）⇒ **不记 last_handoff**，本函数
        // 每个 pump 周期都会被调 ⇒ 下次自动重试（自愈，无需额外机制）。
        if !self.handles.asset.register(reg) {
            return; // 服务未 Available ⇒ 不记 last_handoff, 下次 pump 重试
        }
        self.last_handoff = Some((path.clone(), handoff));
        cx.notify();
        self.notify_panels(cx);
    }

    /// 右槽 ⟳ 入口 (asset-manager-right-dock 4.1): 请求 manager 重枚举
    /// (规则重读 + supersede 在途; 保展开是面板侧的事 — spec: Refresh
    /// triggers and behavior)。落地通知由 manager 经 notify_panels 转发。
    #[allow(dead_code)]
    pub fn refresh_assets(&mut self, cx: &mut Context<Self>) {
        self.handles.asset.refresh();
        cx.notify();
        self.notify_panels(cx);
    }

    /// 关闭右 dock（dock-layout spec: 关闭 + 焦点交回）：`toggle_dock`
    /// 只切 open（面板状态保留；重启恢复默认 — grill 定案，本轮无会话内
    /// 重开路径）。spike E2：点 `×` 会把焦点交给即将隐藏的面板，因此
    /// 关闭后显式把键盘/IME 焦点交回终端面板。
    pub fn close_right_dock(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.dock_area.update(cx, |area, cx| {
            area.toggle_dock(DockPlacement::Right, window, cx);
        });
        // 旧终端已删 (embed group4) — 焦点交回 console 容器
        let focus = self.console_surface.read(cx).focus_handle(cx);
        focus.focus(window, cx);
    }

    // 把当前工作区交给书信服务（存储 = `<ws>/.balabala.missive.db`）：
    // 同值零动作；服务尚未 Available 时 tell 失败且**不记状态** ⇒ 下个
    // pump 周期自动重试（asset 注册同款自愈纪律）。
    // ---- task 5.3 (spec R2): 宿主窄缝的 ask 收口 ----
    //
    // `App*Host` 是"面板只表达语义"的出站窄缝 (D9); 它要发 ask 就必须
    // 碰 transport, 而 transport 藏在 `Domains` 后面。把这几条转发
    // 收到本层, shell 侧只出现 `app.submit_xxx(...)` —— `grep domains
    // src/shell` 因此归零, 宿主也仍只认 app 的公开方法 (窄缝原则不变)。

    /// 书信操作命令出口 (debug section 分发口；clean-batch 后走 VM actor
    /// 命令信箱，回执经嵌入式通道落 debug_result)。
    /// 消费方 (`App*Host`) 是 debug-only section —— release 无调用点。
    #[cfg(debug_assertions)]
    #[allow(dead_code)]
    pub fn submit_missive_op(
        &mut self,
        _cx: &mut Context<Self>,
        op: missive_subsystem::ops::ParsedRequest,
    ) -> bool {
        self.handles.missive.debug_op(op)
    }

    /// Lua root 注入命令出口（clean-batch：失败点名经 VM 效果消息）。
    /// 消费方 (`App*Host`) 是 debug-only section —— release 无调用点。
    #[cfg(debug_assertions)]
    #[allow(dead_code)]
    pub fn submit_lua_set_roots(&mut self, _cx: &mut Context<Self>, roots: Vec<PathBuf>) -> bool {
        self.handles.lua.set_roots(roots)
    }

    /// Lua 符号搜索命令出口（失败静默）。
    /// 消费方 (`App*Host`) 是 debug-only section —— release 无调用点。
    #[cfg(debug_assertions)]
    #[allow(dead_code)]
    pub fn submit_lua_search(&mut self, _cx: &mut Context<Self>, query: String) -> bool {
        self.handles.lua.search(query)
    }

    /// C++ root 注入命令出口 (ws 随命令携带；失败点名经 VM 效果)。
    /// 消费方 (`App*Host`) 是 debug-only section —— release 无调用点。
    #[cfg(debug_assertions)]
    #[allow(dead_code)]
    pub fn submit_cpp_set_roots(
        &mut self,
        _cx: &mut Context<Self>,
        roots: Vec<PathBuf>,
        workspace_dir: Option<PathBuf>,
    ) -> bool {
        self.handles.cpp.set_roots(roots, workspace_dir)
    }

    /// C++ 符号搜索命令出口（失败静默）。
    /// 消费方 (`App*Host`) 是 debug-only section —— release 无调用点。
    #[cfg(debug_assertions)]
    #[allow(dead_code)]
    pub fn submit_cpp_search(&mut self, _cx: &mut Context<Self>, query: String) -> bool {
        self.handles.cpp.search(query)
    }

    /// clangd 面板开面板绑定 watch (ws=None = 不绑不推)。
    #[allow(dead_code)]
    pub fn submit_cpp_watch(&mut self, workspace_dir: Option<PathBuf>) -> bool {
        self.handles.cpp.watch(workspace_dir)
    }

    /// clangd 安装目录配置命令出口（失败点名经 VM 效果）。
    #[allow(dead_code)]
    pub fn submit_cpp_set_clangd_path(
        &mut self,
        _cx: &mut Context<Self>,
        workspace_dir: PathBuf,
        clangd_dir: PathBuf,
    ) -> bool {
        self.handles.cpp.set_clangd_path(workspace_dir, clangd_dir)
    }

    fn sync_missive_workspace(&mut self, cx: &mut gpui::gpui_kit::App) {
        let _ = cx;
        let snap = self.handles.workspace.snapshot();
        let Some(path) = snap.workspace.as_ref().map(|w| w.path.clone()) else {
            return;
        };
        let _ = self.handles.missive.bind_workspace(path);
    }

    /// MCP 配置随工作区绑定（change add-mcp-subsystem 6.3）。
    fn sync_mcp_workspace(&mut self, cx: &mut gpui::gpui_kit::App) {
        let _ = cx;
        let snap = self.handles.workspace.snapshot();
        let Some(path) = snap.workspace.as_ref().map(|w| w.path.clone()) else {
            return;
        };
        let _ = self.handles.mcp.bind_workspace(path);
    }

    /// 模板存储随工作区绑定（change `add-agent-templates` D2/task 2.3；
    /// 镜像 `sync_missive_workspace` —— 域内同路径去重）。
    fn sync_agent_workspace(&mut self, cx: &mut gpui::gpui_kit::App) {
        let _ = cx;
        let snap = self.handles.workspace.snapshot();
        let Some(path) = snap.workspace.as_ref().map(|w| w.path.clone()) else {
            return;
        };
        let _ = self.handles.sessions.bind_workspace(path);
    }

    /// View > Assets：重开右 dock（若关）并选资产签。
    pub fn show_assets_panel(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.show_right_slot_panel(crate::vm::tabs::TabKind::AssetTree, "asset", window, cx);
    }

    /// View > Missives：重开右 dock（若关）并选书信签。
    pub fn show_missives_panel(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.show_right_slot_panel(crate::vm::tabs::TabKind::Missives, "inbox", window, cx);
    }

    /// View > MCP：重开右 dock（若关）并选 MCP 签。
    pub fn show_mcp_panel(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.show_right_slot_panel(crate::vm::tabs::TabKind::Mcp, "mcp", window, cx);
    }

    /// 右槽面板选择单点（spec: open-or-focus，不重复建签）。
    fn show_right_slot_panel(
        &mut self,
        kind: crate::vm::tabs::TabKind,
        key: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let open = self.dock_area.read(cx).is_dock_open(DockPlacement::Right);
        if !open {
            self.dock_area.update(cx, |area, cx| {
                area.toggle_dock(DockPlacement::Right, window, cx);
            });
        }
        self.open_tab(kind, key.to_string(), window, cx);
        self.focus_active_center_panel(window, cx);
        cx.notify();
        self.notify_panels(cx);
    }

    /// 开签唯一实现 (task 3.5, D8): 账本记一笔成员, 其余全是对齐的推论。
    ///
    /// - 已在账本 (族内同键) → `select` 既有签 + 重放交焦 (today dedup
    ///   命中臂的逐字语义; 焦点走 D22 位, 不在 align 里抢);
    /// - 未记 → `TabsVM::open` + 本槽 surface 立即对齐 (建签走库默认:
    ///   当前组尾插 + activate; 观察器随后还会对齐一次, 幂等)。
    ///
    /// 返回 `true` = 成员在账本 (新开或已开)。
    pub(crate) fn open_tab(
        &mut self,
        kind: crate::vm::tabs::TabKind,
        key: impl Into<String>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        use crate::vm::tabs::TabKey;
        let Some(decl) = self.domains.sealed.panels().decl(kind) else {
            return false;
        };
        let slot = decl.slot;
        let spec = TabKey::new(kind, key.into());
        let surface = self.surface_for(slot);
        let fresh = self.tabs.update(cx, |vm, _| vm.open(slot, spec.clone()));
        if !fresh {
            // 命中臂同今: select + 显式回焦 (库 select 不内建交焦,
            // D22 边沿要等事件 flush —— 这里按今天口径立即交回)
            surface.update(cx, |s, cx| {
                s.select(&spec, window, cx);
                s.refocus_active(window, cx);
            });
            return true;
        }
        surface.update(cx, |s, cx| {
            s.align(window, cx);
            // 程序化开签必交焦 (one-step focus spec, 同今入口显式
            // focus_active_center_panel); surface 的 D22 边沿只管用户侧
            // (点签/关签回落后不重手)。align 已把新签定为 active。
            s.refocus_active(window, cx);
        });
        true
    }

    /// 关签统一入口 (业务自关 / 测试): 账本摘除, 面板拆除是差集的推论。
    /// 外层租约内不直接摸 dock —— 对齐经 defer 落 (与旧
    /// `close_solution_config_tab` 的 double-lease 纪律同款, D8)。
    pub(crate) fn close_tab(
        &mut self,
        kind: crate::vm::tabs::TabKind,
        key: &str,
        cx: &mut Context<Self>,
    ) -> bool {
        use crate::vm::tabs::TabKey;
        let spec = TabKey::new(kind, key.to_string());
        let slot = match self.domains.sealed.panels().decl(kind) {
            Some(d) => d.slot,
            None => return false,
        };
        if !self.tabs.update(cx, |vm, _| vm.close(&spec)) {
            return false;
        }
        let surface = self.surface_for(slot);
        let entity_id = cx.entity().entity_id();
        cx.defer(move |app| {
            app.with_window(entity_id, move |window, cx| {
                surface.update(cx, |s, cx| s.align(window, cx));
            });
        });
        true
    }

    /// 三槽对齐兜底 (D19 拍尾): 泵每拍把三格各推一格。目的不是补漏,
    /// 是让"偏差自消"成为系统性质 —— 忘 notify / 回边被门控挡住,
    /// 最多一拍自愈。窗口不在 (拆除期) → 整段跳过。
    fn align_surfaces(&mut self, cx: &mut Context<Self>) {
        let c = self.surface_center.clone();
        let r = self.surface_right.clone();
        let l = self.surface_left.clone();
        let entity_id = cx.entity().entity_id();
        cx.with_window(entity_id, move |window, cx| {
            c.update(cx, |s, cx| s.align(window, cx));
            r.update(cx, |s, cx| s.align(window, cx));
            l.update(cx, |s, cx| s.align(window, cx));
        });
    }

    /// 槽位 → surface 实体 (注册表 slot 的反查缝)。
    pub(crate) fn surface_for(
        &self,
        slot: crate::vm::tabs::Slot,
    ) -> Entity<crate::view::center::surface::TabSurface> {
        use crate::vm::tabs::Slot;
        match slot {
            Slot::Center => self.surface_center.clone(),
            Slot::Right => self.surface_right.clone(),
            Slot::Left => self.surface_left.clone(),
            // Bottom: 无族注册 (D19), 落 center 面也不该被走到
            Slot::Bottom => self.surface_center.clone(),
        }
    }

    /// 账本成员查询 (测试与消费方的统一读口, 取代五张表直读)。
    #[allow(dead_code)]
    pub(crate) fn tab_open(&self, kind: crate::vm::tabs::TabKind, key: &str, cx: &App) -> bool {
        use crate::vm::tabs::TabKey;
        self.tabs.read(cx).contains(&TabKey::new(kind, key))
    }

    #[cfg(test)]
    /// 成员键的**具体实体**恢复口 (测试与自关路径用): site 擦除类型后,
    /// 库的 `PanelView::as_any` 兜底文档明说"知道面板类型者可恢复
    /// `Entity<T>`" (gpui-base panel.rs:125-133) —— 两层 downcast
    /// (PanelHandle 套壳 → 内层 Entity) 走公开面, 零 unsafe。
    pub(crate) fn tab_entity<P>(
        &self,
        kind: crate::vm::tabs::TabKind,
        key: &str,
        cx: &App,
    ) -> Option<Entity<P>>
    where
        P: gpui::gpui_kit::component::dock::Panel + 'static,
    {
        let id = self.tab_panel_id(kind, key, cx)?;
        let view = self.dock_area.read(cx).panel(id)?;
        let handle = gpui::gpui_kit::component::dock::PanelHandle::of(view)?;
        let inner = handle.panel();
        inner.as_any().downcast_ref::<Entity<P>>().cloned()
    }

    #[cfg(test)]
    /// 族内成员数 (dedup 表 `len()` 的替身: "同族恰开 N 签"断言)。
    pub(crate) fn tab_count(&self, kind: crate::vm::tabs::TabKind, cx: &App) -> usize {
        let slot = match self.domains.sealed.panels().decl(kind) {
            Some(d) => d.slot,
            None => return 0,
        };
        self.tabs
            .read(cx)
            .members(slot)
            .into_iter()
            .filter(|k| k.kind == kind)
            .count()
    }

    #[cfg(any(test, debug_assertions))]
    /// 成员键的现场句柄 (旧 dedup 表 value 的替身)。消费方: debug 的
    /// `is_section_visible` + 各测试 — release 非测试构建无, 随门控消。
    pub(crate) fn tab_panel_id(
        &self,
        kind: crate::vm::tabs::TabKind,
        key: &str,
        cx: &App,
    ) -> Option<PanelId> {
        use crate::vm::tabs::TabKey;
        let spec = TabKey::new(kind, key);
        self.surface_for(self.domains.sealed.panels().decl(kind)?.slot)
            .read(cx)
            .panel_id(&spec)
    }

    /// 默认打开系统统一后端 (center-slot-multi-tab design D1 → task 3.5:
    /// 认领走注册表, 开签走账本)。无认领者 → no-op (spec: Unclaimed
    /// object opens nothing)。
    pub fn open_object(&mut self, obj: OpenObject, window: &mut Window, cx: &mut Context<Self>) {
        let Some(kind) = self.domains.sealed.panels().claim(&obj) else {
            return; // 无认领者: 不可见
        };
        if kind == crate::vm::tabs::TabKind::File {
            self.domains.detail.open(obj.path);
            return;
        }
        let key = obj.path.to_string_lossy().into_owned();
        self.open_tab(kind, key, window, cx);
    }

    /// 打开书信链签（add-missive-chain-detail D4：面板点击缝的 app 漏斗 ——
    /// 只转达轻量锚 id；链读/开签/一链一签去重全在 detail 域内）。
    #[allow(dead_code)]
    pub fn open_missive_detail(&self, id: i64) {
        self.handles.detail.open_missive(id);
    }

    /// 触发一次转发（change `iterate-handoff-forward-dialog` D4/D5：面板
    /// `转发` 入口只向书信域发起转发请求 —— 查有效会话、弹 dialog、二次
    /// 校验与投递记录全在 MissiveVM；行状态随快照回来）。
    #[allow(dead_code)]
    pub fn begin_forward(&self, id: i64) {
        self.handles.missive.begin_forward(id);
    }

    /// 直接完成一封 `new` 书信（change add-common-missive 2.3：面板 `完成`
    /// 入口只向书信域提交一次 complete 操作；状态随快照回来）。
    #[allow(dead_code)]
    pub fn complete_missive(&self, id: i64) {
        self.handles.missive.complete(id);
    }

    /// 把键盘/IME 焦点交回中心 active tab 的面板 (design D6-3):
    /// console active 时即终端面板 (与旧“树点击交回终端”逐字同效),
    /// viewer active 时归 viewer。无 center 面板时不动作。
    pub fn focus_active_center_panel(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let area = self.dock_area.read(cx);
        let Some(panel_id) = active_center_panel_id(area) else {
            return;
        };
        let Some(handle) = area.panel(panel_id).map(|panel| panel.focus_handle(cx)) else {
            return;
        };
        handle.focus(window, cx);
    }

    /// workspace-overview 事件漏斗单一入口 (design D3): 面板的所有交互
    /// 经此进入 model；SelectAgent 的一步切焦点也收拢在此 (3.2, spec:
    /// one-step focus — 选中即把键盘/IME 焦点交给 pane)。
    #[allow(dead_code)]
    pub fn on_workspace_overview_event(
        &mut self,
        ev: WorkspaceOverviewEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        // 焦点交回 active tab 面板 (design D6): dock 的左 TabGroup 会把
        // 面板内的点击焦点抢给 workspace-overview, 不交回则键盘/IME 全断。
        // (console 切换已移至控制成功回执 — spec delta: 失败不切)
        self.focus_active_center_panel(window, cx);
        match ev {
            WorkspaceOverviewEvent::AddSolution => {
                // 入口动作 = 开应用内表单签 (specs/center-tabs delta; 旧 rfd
                // 直连链已退役, task 2.2)
                self.open_solution_config_tab(None, window, cx);
                return;
            }
            WorkspaceOverviewEvent::ConfigureSolution(node) => {
                // change solution-config-panel 4.2: view-executed 「配置…」
                // → 该 solution 的 edit 签 (dedup key = 节点 id, D2)。
                self.open_solution_config_tab(Some(node), window, cx);
                return;
            }
            WorkspaceOverviewEvent::ToggleSolutionCollapse(id) => {
                self.toggle_solution_collapse(&id, cx)
            }
            WorkspaceOverviewEvent::ToggleProjectCollapse(root) => {
                self.toggle_project_collapse(&root, cx)
            }
            // change `add-agent-templates` D4: 单入口 → 模板选择器。
            WorkspaceOverviewEvent::NewAgent(location) => self.create_agent(location, cx),
            WorkspaceOverviewEvent::SelectAgent(id) => {
                // typed 命令 (D3): 成功回执切 console + active 镜像由投影
                // 驱动; 失败 notice 点名 (spec delta 场景 2)。D10 一步
                // 焦点的目标由 VM 在命令受理时点钉住 (pending_select)。
                if self.handles.sessions.select(id) {
                    self.kick_input_drain(cx);
                } else {
                    self.domains
                        .notify_dialog("切换会话失败: route: target not available".to_string());
                }
            }
            WorkspaceOverviewEvent::CloseAgent(id) => self.close_agent(id, cx),
            WorkspaceOverviewEvent::RenameAgent(id) => {
                // 重命名请求 → sessions 域转 agent-subsystem `BeginRename`
                // （弹框与回执全在服务侧，app 只发一次 tell）。
                if !self.handles.sessions.rename_prompt(id) {
                    app_core::log::warn!("重命名发起失败: sessions 域信箱不可达");
                }
            }
        }
        cx.notify();
        self.notify_panels(cx);
    }

    /// 数据变化 → notify 展示该数据的面板 (spike §10.5 实测: 面板自读不
    /// 重建, 必须显式转发)。转发列表: workspace-overview (badge/列表) + terminal
    /// (输出滚动) + asset-overview (资产树: 读镜像/代数比对/同步 TreeState —
    /// right-dock-file-tree 3.2)。
    ///
    /// **必须 `cx.defer`**: 事件 listener 挂在面板 entity 上, listener
    /// 执行期间面板持有 update lease — 同步 `panel.update` 会重入 panic
    /// (实测 crash: "cannot update WorkspaceOverviewPanel while it is already being
    /// updated", entity_map lease)。`App::defer` 的 effect 只在**最外层**
    /// update 的 finish 时 flush (pending_updates 守卫), 此时面板 lease
    /// 已 end_lease → 安全。
    /// 按族重绘在场签（阶段 C wake 统一走本口）。
    pub(crate) fn notify_kind(&mut self, kind: crate::vm::tabs::TabKind, cx: &mut Context<Self>) {
        let Some(decl) = self.domains.sealed.panels().decl(kind) else {
            return;
        };
        let surface = self.surface_for(decl.slot);
        surface.update(cx, |s, cx| s.notify_kind(kind, cx));
    }

    pub(crate) fn notify_panels(&self, cx: &mut Context<Self>) {
        let panel = self.workspace_overview.clone();
        let console = self.console_surface.clone();
        // change asset-kameo-actor-pilot (task 4.3): asset 臂退役 ——
        // 树面板的重绘由 wake 前台任务按快照版本驱动 (design D6),
        // 不再随全局广播。
        // change clean-batch-actor-migration (task 2.4): missive 臂退役 ——
        // 书信面板的重绘由 wake 前台任务按快照版本驱动 (asset 同款)。
        // 表单签 (task 3.5): 句柄字段退役 —— site 在场才 notify, 经表面
        // notify_key 单点 (预检读树镜像/行内错误读面板 — 变更须随拍重绘)。
        let center = self.surface_center.clone();
        let sol_key = crate::vm::tabs::TabKey::new(
            crate::vm::tabs::TabKind::SolutionForm,
            crate::view::solution_config::SOLUTION_CONFIG_TAB_KEY,
        );
        cx.defer(move |cx| {
            panel.update(cx, |_, cx| cx.notify());
            console.update(cx, |_, cx| cx.notify());

            center.update(cx, |s, cx| s.notify_key(&sol_key, cx));
        });
    }

    /// 统一菜单重建 (win-in-window-app-menu-bar design D3) — 两步：
    /// ① [`crate::view::menu::feed_global`] 把 `build()` 喂进 `GlobalState`；
    /// ② `menu_bar.reload()` 让窗口内实体重读该 GlobalState。
    ///
    /// macOS `menu_bar` 恒 `None` (design D6: 走原生, 挂载会双份), 第 ② 步
    /// no-op, 但第 ① 步照做 — 喂数据不做平台门控, 保持 macOS 侧单源。
    ///
    /// **调用方必须只在内容真正变化时调** (design D3): `reload()` 会重建
    /// 全部 `AppMenu` 实体并把 `selected_index` 清成 `None` — 每帧无脑推
    /// 等于“菜单一开就自关” (D2 自杀时序)。
    ///
    /// 先 clone 句柄再喂数据: 让 `&self` 的借用区在 `&mut App` (`feed_global`
    /// / `Entity::update` 要的) 之前就结束, 不与 `cx` 活叠。
    pub(crate) fn rebuild_menus(&self, cx: &mut Context<Self>) {
        let bar = self.menu_bar.clone(); // `self` 借用到此为止
        let copy_enabled = self.copy_enabled;
        let theme_preference = self.domains.theme_pref_of(Some(cx)).mode;
        crate::view::menu::feed_global(cx, copy_enabled, theme_preference);
        if let Some(bar) = bar {
            bar.update(cx, |bar, cx| bar.reload(cx));
        }
    }

    /// 启动 50ms 节流的 poll 循环 (design D3): 每 tick drain 所有
    /// session, 只在消费了事件时 notify (替代旧的每帧全量重绘)。
    /// 输入后的快速 drain (design D7, 2026-11-10 headed 验收追加):
    /// 滚动卡顿主因 = 50ms 主循环相位抖动 — 输入后 8ms×4 拍快速采样,
    /// 取到新帧即停 (pi 每事件通常 1 帧, 4 拍覆盖其线程调度+重绘时延);
    /// 连续输入 drop 旧 task 重置 (风暴不叠加); 空闲仍靠主循环。
    /// 控制回执 kick (create/close/select/resize) 与输入 kick 共用。
    fn kick_input_drain(&mut self, cx: &mut Context<Self>) {
        let weak = cx.entity().downgrade();
        self._input_drain_task = Some(cx.spawn(async move |_this, cx: &mut AsyncApp| {
            // 8ms×10 = 80ms 快泵窗 (二次回改, 手动验收长尾实测驱动):
            // 旧 4 拍 (32ms) 关窗后, 服务 50ms 主 tick 推来的积压帧只能
            // 等 GUI 主循环再叠一个 50ms 相位 (实测长尾 60-81ms);
            // 泵轮询空转成本 µs 级, 扩窗换长尾消除。
            for _ in 0..10 {
                cx.background_executor()
                    .timer(Duration::from_millis(8))
                    .await;
                let (got, fatal) = weak
                    .update(cx, |app, cx| {
                        let got = app.poll_sessions(cx);
                        (got, app.open_fatal.take())
                    })
                    .unwrap_or((false, None));
                if let Some(msg) = fatal {
                    surface_fatal(&msg); // lease 外 (D8)
                }
                if got {
                    break;
                }
            }
        }));
    }

    pub fn start_update_loop(&mut self, cx: &mut Context<Self>) {
        let weak = cx.entity().downgrade();
        self._update_task = Some(cx.spawn(async move |_this, cx: &mut AsyncApp| {
            loop {
                cx.background_executor()
                    .timer(Duration::from_millis(50))
                    .await;
                let (alive, fatal) = weak
                    .update(cx, |app, cx| {
                        app.poll_sessions(cx);
                        (true, app.open_fatal.take())
                    })
                    .unwrap_or((false, None));
                if let Some(msg) = fatal {
                    surface_fatal(&msg); // lease 外 (D8): 错误框 + 退出
                }
                if !alive {
                    break;
                }
            }
        }));
    }

    /// 服务总线泵 + 投影/帧/回执消费 (change agent-subsystem 3.1/3.2:
    /// Listener poll 并入本 50ms 泵, 无回调无跨线程合同 — D9)。
    /// 返回是否有新件 (design D5: burst 据此"取到帧即停"; 主循环忽略)。
    /// `pub(crate)`: 测试模块驱动泵 (property 侧 select 成功回执 → 切 console)。
    ///
    /// task 1.4: 接线改走 `root.pump_once()`（按域归组入站件）——有件 =
    /// true, 判据与原 `pump() -> bool` 等价; 50ms 主循环与 8ms×10 burst
    /// 都经本函数, 节奏与"取到帧即停"判据不变。
    pub(crate) fn poll_sessions(&mut self, cx: &mut Context<Self>) -> bool {
        let mut changed = false;
        // 效果直取 (change retire-router-vml 3.2): sessions 域效果每拍必取
        // (空拍也取件)。
        self.domains.dispatch(Some(&mut *cx));
        // change agent-sessions-kameo-migration D1: sessions 投影/回执不再
        // 经泵入站 (PushPort 直订 VM) —— 版本翻转即本拍有数据变化, 沿用
        // notify_panels 唤醒面 (旧 sessions 桶 → changed 的同位等价物)。
        let sv = self.domains.sessions.version();
        if sv != self.domains.last_sessions_version {
            self.domains.last_sessions_version = sv;
            changed = true;
        }
        // change retire-router-vml 4.2 (design D6 + spec debug-console
        // MODIFIED): 状态拍与 actor 计数拍迁 threads section **可见时**
        // 路径 (与 sample_env 同门同脏门 —— "Values sampled only while
        // visible")。
        // change workspace-kameo-migration: `advance_open` 三段轮询退役 ——
        // 打开/操作结局经 VM 效果队列在此取件 (泵拍节奏与旧轮询等价,
        // notice/弹框时序不变; 面板重绘由 wake 版本门另管)。
        self.on_workspace_effects(cx);
        // 树镜像变更 → 资产注册同步 (5.2/5.4 装配单点: handoff 交树)
        self.sync_asset_registration(cx);
        // 书信存储随工作区绑定（服务未就绪时下次 pump 自愈重试）。
        self.sync_missive_workspace(cx);
        // 模板存储随工作区绑定（change add-agent-templates D2）。
        self.sync_agent_workspace(cx);
        // 控制成功回执 → 中央切回 console (成功才切 — spec delta: 失败不切)
        let successes = self.domains.take_successes();
        if !successes.is_empty() {
            // D10 一步焦点: Select 成功的目标用 dispatch 时已知的 id
            // (回执与投影两通道无序, 按镜像取目标会把焦点落给上一个
            // 会话 —— embed_switch/background 测试钉住的竞态)。
            let target = if successes.contains(&CtrlOp::Select) {
                self.domains.take_pending_select()
            } else {
                None
            };
            self.switch_console_tab(cx, target);
            changed = true;
        }
        // 关闭前 idle 回执 → 三态分派 (change `graceful-session-close`
        // design D5; 回执与投影两通道无序, 取件即本拍有事 —— 与
        // take_successes 同拍次序, 不另开拍)
        if let Some((id, idle)) = self.domains.take_idle_for_close() {
            self.on_close_idle(id, idle, cx);
            changed = true;
        }
        // ---- embed change task 2.4: attach 流程 (design D4) ----
        // create 成功 → 起身份 actor (强引用入表, S2) → attach ask。
        // 老 ansi 后端会话 attach 必失败（无 rpc 三件）→ 服务侧静默 warn
        // （不发 notice —— 过渡期旧工厂测试零污染），且**不换底**。
        let wants = self.domains.wants_submit();
        for id in wants {
            // task 4.5 (D2): 起 sink + attach typed 命令, SinkRef 不透明柄
            // —— kameo 类型仍不进主 crate (只经推断透传)。
            if let Some(sink) = self.domains.spawn_and_attach(id) {
                self.console_surface.update(cx, |cs, _| {
                    cs.sinks.insert(id, sink);
                });
            }
        }
        // attach 回执 → 挂载 + 恢复链 (task 3.3, design D5)。每回执独立:
        // get_state(挂载前取新探活 —— 上游 add-host-restore-entry D1 口径)
        // → from_parts 建订阅挂载 + 换底 + 一步焦点 (D10) → get_messages →
        // restore_messages 全量重建 (幂等)。R1 顺序钉: 订阅先于快照 fetch
        // —— 漏 delta 由 message_end 全量内容自愈, 注入整体替换抹平重建
        // 窗口暂态 (双通道竞态, 不做屏障同步 —— 上游切换链同款窗口)。
        // task 3.6 (D7): 队列消费改状态差集 - attached 集非破坏读,
        // mounting 位防异步窗口重 kick; 组件落位后 finish_mount 销账。
        let wants = self.domains.wants_mount();
        let mut attaches: Vec<(agent_subsystem::contract::SessionId, _)> = Vec::new();
        self.console_surface.update(cx, |cs, _| {
            for (id, ok) in wants {
                if cs.mounting.insert(id) {
                    attaches.push((id, ok));
                }
            }
        });
        if !attaches.is_empty() {
            for (id, ok) in attaches {
                let weak = cx.entity().downgrade();
                let dock = self.dock_area.clone();
                let container = self.console_surface.clone();
                let entity_id = cx.entity().entity_id();
                let already_swapped = self.console_panel == PanelId::from(container.entity_id());
                cx.spawn(async move |_this, cx: &mut AsyncApp| {
                    // 恢复链前半: get_state（阻塞 ask 跑背景执行器）
                    let probe = {
                        let commander = ok.commander.clone();
                        cx.background_executor()
                            .spawn(async move {
                                commander.send_command(
                                    app_core::serde_json::json!({"type": "get_state"}),
                                    Duration::from_secs(15),
                                    pi_shell_rs::rpc::ResponsePolicy::RequireSuccess,
                                )
                            })
                            .await
                    };
                    // 探活失败退回 spawn 时快照 —— 不阻塞挂载
                    let probe = probe.unwrap_or_else(|_| ok.probe.clone());
                    let _ = weak.update(cx, |app, cx| {
                        app.mount_attached(
                            id,
                            ok,
                            probe,
                            dock,
                            container,
                            entity_id,
                            already_swapped,
                            cx,
                        );
                    });
                })
                .detach();
            }
            changed = true;
        }
        // 投影掉行 → 摘组件与身份强引用 (S2: 强引用脱落 = sink actor 自停;
        // 服务侧配对表 upgrade→None = 陈旧, 下次 attach 替换)。
        // D7 摘臂: 投影在场才对差 (镜像未建 = 未知, 不动现场)。
        let live_opt = self
            .domains
            .sessions_view()
            .map(|v| v.sessions.iter().map(|s| s.id).collect::<Vec<_>>());
        if let Some(live_ids) = live_opt {
            // change agent-sessions-kameo-migration D3: VM 半边收缩已折进
            // `VmProjection` 落地臂 —— 此处只剩壳侧 components/sinks retain。
            self.console_surface.update(cx, |cs, _| {
                cs.components.retain(|id, _| live_ids.contains(id));
                // 退出意图订阅随实体同落（task 4.1：同表同寿命）。
                cs.quit_subs.retain(|id, _| live_ids.contains(id));
                cs.sinks.retain(|id, _| live_ids.contains(id));
                cs.mounting.retain(|id| live_ids.contains(id));
            });
        }
        // solution Create 成功回执 → 表单签自关 (specs/project-model:
        // Successful creation closes the tab)。defer 落关 — 直接 remove 会
        // 撞租约纪律 (重入面已随 D20 摘表通道退役, defer 纪律保留), 见
        // solution_config::close_solution_config_tab 文档。无签在场 = 空操作
        // (测试缝直调路径, inflight 照清)。
        let sol_oks = self.domains.take_sol_successes(Some(cx));
        let form_inflight = self.domains.workspace_of(Some(cx)).sol_config_inflight;
        if form_inflight && sol_oks.iter().any(|id| id == SOL_ACTION_CREATE) {
            self.domains.workspace.form_ok();
            self.close_solution_config_tab(cx);
            changed = true;
        }
        // 失败反馈已收口在 `Domains::notify_dialog` (change
        // `retire-notice-merge-dialog` 2.1/3.3): 路由判归属 + `[notice]`
        // 日志镜像 + dialog 通知框都在转发口, 本拍不再消费 notice 队列。
        // 镜像同步进面板 (design D7 入站: set_view) — active/id 清单不再
        // 本地拷贝 (workspace-overview: 一律读投影; 变化由 pump 消费服务
        // 事件置 changed, 通知链不丢 — design D4)
        if changed {
            self.notify_panels(cx);
        }
        // task 3.4 (D19): 泵拍尾兜一次全量对齐 —— 偏差自消成为系统性质
        self.align_surfaces(cx);
        changed
    }

    /// change fix-resume-list-cwd-scope (design D2): 按会话 id 取会话
    /// 工作目录 (project root / worktree 路径)。投影值与 spawn 的
    /// `LaunchOpts.root` 同源 (`insert_session(name, root, …)` 原样发布,
    /// 不 canon)。查不到 → `None` (调用方不注入锚点 = 回退进程 cwd,
    /// 即今日行为), 不阻断挂载。
    fn project_root_of(
        view: &agent_subsystem::contract::SessionView,
        id: SessionId,
    ) -> Option<PathBuf> {
        view.sessions
            .iter()
            .find(|s| s.id == id)
            .map(|s| s.location.working_dir.clone())
    }

    /// attach 回执的挂载 + 恢复链后半 (task 3.3, design D5)。从 async
    /// update 回主线程执行, 全程走 defer: 本方法持 TerminalApp 外层租约,
    /// with_window 内改自身 = double-lease (close_solution_config_tab
    /// 同款教训)。
    #[allow(clippy::too_many_arguments)]
    fn mount_attached(
        &mut self,
        id: SessionId,
        ok: agent_subsystem::contract::AttachOk,
        probe: app_core::serde_json::Value,
        dock: Entity<DockArea>,
        container: Entity<crate::view::console_surface::ConsoleSurface>,
        entity_id: gpui::gpui_kit::EntityId,
        already_swapped: bool,
        cx: &mut Context<Self>,
    ) {
        // change fix-resume-list-cwd-scope (design D2): 挂载时取会话
        // 工作目录 (投影与 LaunchOpts.root 同源); 查不到 → 不注入
        // (锚点 None = 回退进程 cwd, 今日行为), 挂载不受影响。
        let session_root = self
            .domains
            .sessions_view()
            .and_then(|v| Self::project_root_of(&v, id));
        let this = cx.entity();
        cx.defer(move |cx| {
            // with_window: 建组件 + 一步焦点 + (首次) dock 换底 —— dock
            // 是独立实体, 此处仅 &mut App, 无 TerminalApp 重入。
            let comp = cx.with_window(entity_id, |window, cx| {
                if !already_swapped {
                    let dock = dock.clone();
                    let container = container.clone();
                    dock.update(cx, |area, cx| {
                        area.set_center(
                            gpui::gpui_kit::component::dock::DockLayout::tabs().panel_view(
                                gpui::gpui_kit::component::dock::panel_handle(container),
                                cx,
                            ),
                            window,
                            cx,
                        );
                    });
                }
                let comp = cx.new(|cx| {
                    GPUIAgentTerminal::from_parts(
                        ok.rpc_actor.clone(),
                        ok.commander.clone(),
                        probe,
                        window,
                        cx,
                    )
                });
                // change fix-resume-list-cwd-scope (design D1): 锚点注入
                // —— /resume 列表锚到会话工作目录, 不再吃进程 cwd (打包
                // 启动 cwd=/ 时恒空的根因)。首帧前调用 (上游"不刷帧"口径);
                // 首挂与 stale-binding 重挂共用本注入点 (D4)。
                if let Some(root) = session_root.clone() {
                    comp.update(cx, |term, _| term.set_session_cwd(Some(root)));
                }
                // 一步焦点 (D10: selection grants keyboard and IME focus
                // in one step — IME 归属随焦点)
                comp.read(cx).input_focus().focus(window, cx);
                comp
            });
            let Some(comp) = comp else {
                return; // 窗口缺席 (收尾期) — 回执已消费, 不悬挂
            };
            this.update(cx, |app, cx| {
                // 退出意图订阅（task 4.1）：随组件实体同生共死——重挂
                // 覆盖即换订（旧 Subscription drop 即退订）。
                let sub = cx.subscribe(&comp, move |app, _entity, event: &TerminalEvent, cx| {
                    if matches!(event, TerminalEvent::QuitIntent) {
                        app.quit_intent(id, cx);
                    }
                });
                app.console_surface.update(cx, |cs, _| {
                    cs.components.insert(id, comp.clone());
                    cs.quit_subs.insert(id, sub);
                    // D7: 组件落位 = 挂载确认 (attached 销账 + 在途位清空)
                    cs.mounting.remove(&id);
                });
                app.domains.finish_mount(id);
                if !already_swapped {
                    app.console_panel = PanelId::from(container.entity_id());
                    // task 3.5 (D20): 换底即"同成员键换面板" —— site 双表
                    // 重绑到容器实体, 账本不动。否则对齐视 Console 键缺席,
                    // 会把旧底 (console_surface) 插回去 (与换底打架)。
                    // (set_center 连树端掉旧面板, 旧摘除闭包不再执行。)
                    let console_key =
                        crate::vm::tabs::TabKey::new(crate::vm::tabs::TabKind::Console, "main");
                    app.surface_center.update(cx, |s, cx| {
                        s.rebind(
                            console_key,
                            crate::view::center::surface::BuiltPanel::of(container.clone()),
                            cx,
                        );
                    });
                }
                app.notify_panels(cx);
                // 恢复链后半: 订阅已建 (from_parts) → get_messages →
                // restore_messages 全量重建 (幂等; 组件已亡自然丢弃)。
                let weak = comp.downgrade();
                cx.spawn(async move |_this, cx: &mut AsyncApp| {
                    let data = cx
                        .background_executor()
                        .spawn(async move {
                            ok.commander.send_command(
                                app_core::serde_json::json!({"type": "get_messages"}),
                                Duration::from_secs(15),
                                pi_shell_rs::rpc::ResponsePolicy::RequireSuccess,
                            )
                        })
                        .await;
                    if let Ok(data) = data {
                        let _ = weak.update(cx, |term, cx| {
                            term.restore_messages(&data, cx);
                            cx.notify(); // 状态整体重建 → 重绘（否则实体不脏, render 复用旧树）
                        });
                    }
                })
                .detach();
            });
        });
    }

    /// 控制成功回执 → 中央切回 console 签并交焦 (spec: sidebar select
    /// returns to the console tab; 成功才切 — spec delta)。经 `with_window`
    /// 拿窗口 (TerminalApp 即窗口根视图)。
    fn switch_console_tab(&mut self, cx: &mut Context<Self>, select_target: Option<SessionId>) {
        let console = self.console_panel; // 换底后 = 容器 (task 2.4)
        // D10 一步焦点: active 会话已有组件 → 焦点直接进组件输入区
        // (IME 归属随焦点, spec: Sidebar selection grants focus in one step);
        // 无组件 (未挂载/旧后端) → 面板焦点 (旧行为)。焦点目标优先用
        // Select 的 dispatch id (免镜像竞态), 其余回执按镜像 active。
        let focus_target = select_target.or_else(|| self.active_session(cx));
        let active_comp =
            focus_target.and_then(|id| self.console_surface.read(cx).components.get(&id).cloned());
        let dock = self.dock_area.clone();
        let entity_id = cx.entity().entity_id();
        cx.with_window(entity_id, move |window, cx| {
            dock.update(cx, |area, cx| {
                area.select_panel(console, window, cx);
                if let Some(comp) = active_comp.clone() {
                    comp.read(cx).input_focus().focus(window, cx);
                } else if let Some(handle) = area.panel(console).map(|p| p.focus_handle(cx)) {
                    handle.focus(window, cx);
                }
            });
        });
    }
}

// change workspace-kameo-migration (D2): `probe_open`/`OpenProbe`/
// `OpenOutcome` 随 probe+load 合一迁服务侧 (`workspace_subsystem::service::
// open_core`) —— shell 不再探测。

/// 致命打开失败: 错误框 + 退出 (spec: … error dialog … and exit)。
/// **只能在无 update lease 时调用** (design D8: 阻塞对话框不得位于
/// gpui 事件监听器/update 内 — 50ms drain 的 `weak.update` 会重入 panic)。
/// 弹框外壳经门控 `host::dialogs` (测试构建 no-op, 观测面走 `open_failure`)。
fn surface_fatal(msg: &str) {
    crate::host::dialogs::fatal_and_exit("Failed to open workspace", msg);
}

impl Render for TerminalApp {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        // 灰显翻转检测 (task 5.2 换底座, specs/app-menu-bar: Copy item
        // enabled state follows selection changes; design D2 只看选区 + D3
        // 翻转才重建)。源 = 框架窗口选区 `TextSelection::selected_text`
        // (spec: Copy disabled without a selection)。**必须在构建元素树
        // 之前** —— 重建会 `AppMenuBar::reload()` 重建全部 AppMenu 实体。
        let copy_enabled = !gpui::gpui_kit::base::TextSelection::selected_text(window, cx)
            .trim()
            .is_empty();
        if copy_enabled != self.copy_enabled {
            self.copy_enabled = copy_enabled;
            // 直调（&self 重借 + &mut cx 不相交）—— render 已在实体租约内,
            // entity.update 重入 = double-lease panic（notify_panels 文档同款）
            self.rebuild_menus(cx);
        }

        // 外壳 (design R3): DockArea 承担左|中|右三槽 (D1), 是本容器的
        // 子节点; 未来 titlebar / 状态栏 / 覆盖层挂同一容器。
        // (行数据/终端块的渲染在各面板 entity 内 — 3.1/4.1)
        //
        // 两个 wrapper 是 win-in-window-app-menu-bar design D5 的硬性要求:
        // 菜单栏 (AppMenuBar) 与 DockArea 的根节点都是 `size_full`
        // (w:100% h:100%), 直接并列作 flex_col 兄弟会各要 100% 高 →
        // 总高 200%, 菜单栏被压成半窗。故菜单栏位给定高 + 不收缩,
        // dock 位改 flex_1 + min_h(0) 让出剩余全部空间 (assets/panel.rs
        // 「flex 子项收缩 (pane 尺寸教训)」同款)。
        div()
            .size_full()
            .flex()
            .flex_col()
            // 菜单栏位: 定高 + 不收缩, 内部子节点 size_full 落到该定高上
            .child(
                div()
                    .h(px(MENU_BAR_HEIGHT))
                    .w_full()
                    .flex_shrink_0()
                    .id("app-menu-bar-slot")
                    // 观测锚点 (task 1.2): 无 test-support 特性时为 no-op
                    .test_support()
                    // 窗口内菜单栏实体 (task 2.2, spec: Application menu bar
                    // is always present)。**平台门控落在 menu.rs 的实例创建
                    // 处** (D6: macOS 走原生, `install` 恒返回 None) —
                    // Option 迭代即空, 天然不挂第二条菜单栏, 单一事实源。
                    // 相比把 cfg 分散到字段/字面量/赋值/挂载四处, 这里只判值。
                    .children(self.menu_bar.clone()),
            )
            // dock 位: 吃掉菜单栏之外的全部剩余高度
            .child(
                div()
                    .flex_1()
                    .min_h(px(0.))
                    // 观测锚点 (task 1.2): 无 test-support 特性时为 no-op
                    .id("dock-slot")
                    .test_support()
                    .child(self.dock_area.clone()),
            )
            // change add-dialog-module task 5.1: 同窗口 overlay —— 常驻子
            // 节点 (无框 = 零尺寸占位), 有框时盖在菜单栏/dock 之上。
            .child(self.dialog_view.clone())
            // change add-notice-module task 5.2 (design D5): 提示条 overlay
            // 紧随 dialog overlay 挂载 —— 两者分层: dialog 居中、notice 右下,
            // 同屏并存互不遮挡 (spec「与弹框同屏并存」)。
            .child(self.notice_view.clone())
    }
}

#[cfg(test)]
// add-core-logging 3.3: 测试豁免 — [dbg]/[F4-diag] 诊断输出是断言辅助
#[allow(clippy::print_stdout, clippy::print_stderr)]
pub(crate) mod tests {
    //! 自适应网格分发的无头验证 (spec: Adaptive terminal grid sizing /
    //! Grid resize propagation): canvas paint 量出的 bounds 经 defer 分发,
    //! 换算与去重在真实渲染路径上成立。显式导入、不用 glob (避免
    //! `gpui::gpui_kit::*` 把 `#[test]` 宏遮蔽掉)。

    use super::TerminalApp;
    use crate::vm::theme_pref::ThemePreference;
    // 3.2 路由键测试: 直接发 action (绕过 request_create_solution 的固定文案)
    use super::{SOL_ACTION_CREATE, SolCreateReq};
    // (会话测试直构已随 task 3.2 迁服务工厂; 见 test_sessions)
    use crate::vm::test_sessions;
    use crate::vm::workspace::Workspace;
    use gpui::gpui_kit::test::TestWindowExt;
    use gpui::gpui_kit::{
        AppContext, Bounds, Point, TestAppContext, WindowBounds, WindowOptions, px, size,
    };
    use std::fs;
    use std::path::{Path, PathBuf};
    use std::time::{Instant, SystemTime, UNIX_EPOCH};

    /// change fix-resume-list-cwd-scope (task 1.1): 挂载链取根 —— 命中
    /// 返回该会话的 project_root (逐字, 非规范形态不改写), 按 id 分域
    /// 不串项目; 未命中返回 `None` (调用方不注入锚点 = 回退进程 cwd,
    /// 即今日行为)。
    #[test]
    fn project_root_of_scopes_by_session_id() {
        use agent_subsystem::contract::SessionId;
        use agent_subsystem::contract::{SessionInfo, SessionStatus, SessionView};
        let view = SessionView {
            sessions: vec![
                SessionInfo {
                    id: SessionId(1),
                    name: "foo/pi-1".into(),
                    display_name: None,
                    location: agent_subsystem::contract::SessionLocation::from_working_dir(
                        PathBuf::from("/a/b/../b/"),
                    ),
                    status: SessionStatus::Running,
                    busy: false,
                },
                SessionInfo {
                    id: SessionId(2),
                    name: "bar/pi-1".into(),
                    display_name: None,
                    location: agent_subsystem::contract::SessionLocation::from_working_dir(
                        PathBuf::from("/other"),
                    ),
                    status: SessionStatus::Exited,
                    busy: false,
                },
            ]
            .into(),
            active: Some(SessionId(1)),
        };
        assert_eq!(
            TerminalApp::project_root_of(&view, SessionId(1)),
            Some(PathBuf::from("/a/b/../b/")),
            "命中: 逐字返回该会话根 (不 canon)"
        );
        assert_eq!(
            TerminalApp::project_root_of(&view, SessionId(2)),
            Some(PathBuf::from("/other")),
            "按 id 分域: 各会话只取自己的根"
        );
        assert_eq!(
            TerminalApp::project_root_of(&view, SessionId(99)),
            None,
            "未命中: None → 不注入锚点"
        );
    }

    /// hermetic: 注入测试专用 workspace (仅内存, 不写盘) — 让测试不依赖
    /// 全局历史/仓库根遗留配置 (2026-11-09 冒烟清空该文件后 4 个
    /// 测试齐挂的教训)。返回 full_path 字符串供行 id 拼装/定位;
    /// 同时注入一个同路径 root project — 项目行/agent 行/分组都锚
    /// 在它上 (project root == workspace dir 是测试约定)。
    pub(crate) fn inject_test_workspace(app: &mut TerminalApp, tag: &str) -> String {
        let path = std::env::temp_dir().join(format!("bw-test-{tag}-{}", std::process::id()));
        let full = path.to_string_lossy().to_string();
        // 项目树经服务镜像注入 (5.4: 视图读镜像, 无本地副本 — 测试缝直写)
        use workspace_subsystem::{ProjectDesc, TreeSnapshot};
        let desc = ProjectDesc {
            name: path
                .file_name()
                .map(|s| s.to_string_lossy().into_owned())
                .unwrap_or_else(|| "/".to_string()),
            root: path.clone(),
            is_git: false,
        };
        app.domains.set_tree_view_for_test(TreeSnapshot {
            solutions: std::sync::Arc::from(vec![]),
            hierarchy: std::sync::Arc::from(vec![workspace_subsystem::SolutionNode {
                item: workspace_subsystem::SolutionItem::Simple {
                    name: (path.clone())
                        .file_name()
                        .map(|s| s.to_string_lossy().into_owned())
                        .unwrap_or_default(),
                    paths: vec![path.clone()],
                    register_to_asset_manager: true,
                    git_enabled: false,
                },
                projects: std::sync::Arc::from(vec![workspace_subsystem::ProjectNode {
                    desc,
                    worktrees: std::sync::Arc::from([]),
                    actions: std::sync::Arc::from([]),
                }]),
                actions: std::sync::Arc::from([]),
            }]),
        });
        app.domains
            .workspace
            .set_workspace_for_test(Some(Workspace::new(path)));
        full
    }

    /// 1.5: 交树投影收窄 (change solution-overview D1) —
    /// **仅描述符变化不触发**资产注册, 交树变化才触发。
    ///
    /// 起点故意把注册开关关掉: 此时 handoff 为空 → `register()` 因 owners
    /// 空而不 spawn 枚举 ⇒ 没有在途异步落树, `view_generation` 的断言是
    /// 确定性的, 不受后台枚举落地竞态影响。
    #[gpui::gpui_kit::test]
    fn asset_registration_ignores_action_descriptor_changes(cx: &mut TestAppContext) {
        let history = fresh_history_path();
        let (_handle, app_entity) = open_app(cx, history, None);

        // 代数 = 镜像代数（服务落地才推进）。
        let generation = |cx: &mut TestAppContext| -> u64 {
            cx.update(|cx| {
                app_entity
                    .read(cx)
                    .domains
                    .asset_view(None)
                    .map(|s| s.generation)
                    .unwrap_or(0)
            })
        };
        // 「不得启动枚举」的直接观测：VM 命令口 register 受理次数（GUI 侧
        // O(1) 守卫 —— 交树投影未变 ⇒ 连消息都不发）。
        let starts = |cx: &mut TestAppContext| -> u64 {
            cx.update(|cx| app_entity.read(cx).domains.asset_register_sends() as u64)
        };
        /// 改镜像里首个 solution 节点的某个字段后重跑装配单点。
        fn mutate_and_sync(
            cx: &mut TestAppContext,
            app_entity: &gpui::gpui_kit::Entity<crate::app::TerminalApp>,
            f: impl FnOnce(&mut workspace_subsystem::SolutionNode),
        ) {
            app_entity.update(cx, |app, cx| {
                let mut snap = app.domains.tree_view(None).unwrap().clone();
                let mut hierarchy = snap.hierarchy.to_vec();
                f(&mut hierarchy[0]);
                snap.hierarchy = hierarchy.into();
                app.domains.set_tree_view_for_test(snap);
                app.sync_asset_registration(cx);
            });
            // 总线异步: 把注册的回执/事件消费进镜像再返回 —— 否则
            // base 快照可能在发布落地前取到 (A 会被晚到的发布踩脏)。
            for _ in 0..8 {
                cx.run_until_parked();
                app_entity.update(cx, |app, cx| {
                    app.poll_sessions(cx);
                });
                std::thread::sleep(std::time::Duration::from_millis(2));
            }
        }

        // 起点: 注入 workspace + 树镜像, 再把注册开关关掉
        // → handoff 空 → register 被调但不 spawn 枚举
        app_entity.update(cx, |app, _cx| inject_test_workspace(app, "handoff-narrow"));
        mutate_and_sync(cx, &app_entity, |n| {
            n.item.set_register_to_asset_manager(false)
        });
        let base_generation = generation(cx);
        let base_starts = starts(cx);

        // A. 只改描述符 — 交树投影不变 ⇒ 不得重枚举
        mutate_and_sync(cx, &app_entity, |n| {
            n.actions = std::sync::Arc::from(vec![workspace_subsystem::ActionDesc {
                // change solution-config-panel 5.1: 退役 id → 新的 view-
                // executed 配置入口 (只钉"描述符变化"这一面, id 随声明面走)
                id: workspace_subsystem::ACTION_CONFIGURE_OPEN.into(),
                label: "配置…".into(),
                checked: None,
                execution: workspace_subsystem::ExecutedBy::View,
                children: std::sync::Arc::from([]),
            }]);
        });
        assert_eq!(
            generation(cx),
            base_generation,
            "仅描述符变化不得触发资产注册"
        );
        assert_eq!(starts(cx), base_starts, "…且不得启动枚举");

        // B. 交树变化 (注册开关打开) ⇒ 必须重枚举
        mutate_and_sync(cx, &app_entity, |n| {
            n.item.set_register_to_asset_manager(true)
        });
        assert!(generation(cx) > base_generation, "交树变化必须触发注册");
        assert!(starts(cx) > base_starts, "交树变化必须启动枚举");
    }

    /// 按需编译共享假 pi 夹具（change fix-windows-test-baseline D1）：
    /// rustc 出到 temp 缓存（源 mtime 键 → 源更新自动失效），唯一名临时
    /// 文件 + rename 防并行首跑互踩；`variant` = 文件名后缀（`"-sleepy"` /
    /// `""`）—— 夹具靠自身文件名识别 sleepy（spawn 参数产品写死）。
    fn ensure_fake_pi(variant: &str) -> std::path::PathBuf {
        let src = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("tests")
            .join("fixtures")
            .join("fake_pi.rs");
        let mtime = std::fs::metadata(&src)
            .and_then(|m| m.modified())
            .ok()
            .and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok())
            .map(|d| d.as_millis())
            .unwrap_or(0);
        let exe = if cfg!(windows) { ".exe" } else { "" };
        let out = std::env::temp_dir().join(format!("balabala-fake-pi{variant}-{mtime}{exe}"));
        if out.exists() {
            return out;
        }
        // 串行化编译：并行首跑各起一个 rustc 会把冷路径拖过测试等待预算
        // （实测4并发 → 会话创建超时）；等锁期间赢家建好则直接用。
        static COMPILE_LOCK: std::sync::Mutex<()> = std::sync::Mutex::new(());
        let _guard = COMPILE_LOCK.lock().unwrap_or_else(|e| e.into_inner());
        if out.exists() {
            return out;
        }
        let seq = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|d| d.as_nanos())
            .unwrap_or(0);
        let tmp = std::env::temp_dir().join(format!(
            "balabala-fake-pi{variant}-{mtime}-{}-{seq}.tmp{exe}",
            std::process::id()
        ));
        let st = std::process::Command::new("rustc")
            .arg("--edition")
            .arg("2021")
            .arg(&src)
            .arg("-o")
            .arg(&tmp)
            .status()
            .expect("rustc 应在 PATH（与 cargo 同工具链）");
        assert!(st.success(), "rustc 编译假 pi 应成功: {src:?}");
        let _ = std::fs::remove_file(tmp.with_extension("pdb")); // 孤儿调试符号不进 temp
        match std::fs::rename(&tmp, &out) {
            Ok(_) => out,
            Err(_) if out.exists() => {
                let _ = std::fs::remove_file(&tmp); // 输家用赢家的完整文件
                out
            }
            Err(_) => tmp, // 极端: 目标不可替换 → 用自己的
        }
    }
    /// 假 pi (与 tests/embed_layout.rs 同款), 供 stub 会话嵌入。
    fn write_stub(_dir: &std::path::Path) -> std::path::PathBuf {
        ensure_fake_pi("")
    }

    /// add-light-dark-theme task 1.2: 主题跟随系统外观, 不被强制固定。
    /// 先把 Theme 钉到 Dark (模拟“错误的固定状态”), 再构造 TerminalApp —
    /// 其启动 sync 必须把模式拉回 `cx.window_appearance()` 推导值 (测试平台
    /// 恒 Light); 若启动 sync 被删或有人恢复固定模式, 断言失败。
    #[gpui::gpui_kit::test]
    fn theme_follows_window_appearance_on_startup(cx: &mut TestAppContext) {
        use gpui::gpui_kit::component::theme::{Theme, ThemeMode};

        cx.update(gpui::gpui_kit::init);
        // 钉到与外观推导值相反的模式, 证明启动 sync 真的执行了 (而非
        // “恰好默认 Light 而已”)
        cx.update(|cx| Theme::change(ThemeMode::Dark, None, cx));
        let (_handle, _entity) = cx.update(|cx| {
            gpui::gpui_kit::open_window(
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
        cx.update(|cx| {
            let expected = ThemeMode::from(cx.window_appearance());
            assert_eq!(
                Theme::global(cx).mode,
                expected,
                "主题必须跟随系统外观 (启动 sync), 而非被强制固定"
            );
        });
    }

    /// 2.2 门控: 钉住态走外观变化回调 → mode 不变。
    /// 直驱 `on_system_appearance_changed` (订阅闭包的实体侧本体) ——
    /// 外部 crate 触发不了 gpui 的 appearance observer (`test_window()`
    /// 是 pub(crate)), 闭包只做实体转发。
    /// 自证: 门控缺失 → sync 拉到窗口外观 (测试平台 Light) →
    /// "仍为 Dark" 断言必败。
    #[gpui::gpui_kit::test]
    fn pinned_preference_ignores_system_appearance_change(cx: &mut TestAppContext) {
        use gpui::gpui_kit::component::theme::{Theme, ThemeMode};

        let pref_path = fresh_theme_preference_path("pinned");
        crate::host::theme_preference::save_at(ThemePreference::Dark, &pref_path).expect("存钉深");
        let (handle, app_entity) =
            open_app_with_prefs(cx, fresh_history_path(), pref_path.clone(), None);
        cx.update(|cx| {
            assert_eq!(
                Theme::global(cx).mode,
                ThemeMode::Dark,
                "构造即钉深 (真窗口 apply 存储偏好)"
            );
        });
        // 驱动外观变化回调本体 (等价于订阅闭包转发到的调用)
        handle
            .update(cx, |_, window, cx| {
                app_entity.update(cx, |app, cx| app.on_system_appearance_changed(window, cx))
            })
            .expect("drive appearance handler");
        cx.update(|cx| {
            assert_eq!(
                Theme::global(cx).mode,
                ThemeMode::Dark,
                "钉住态: 外观变化回调不改主题 (spec: pinned holds)"
            );
        });
        let _ = std::fs::remove_file(&pref_path);
    }

    /// 2.2 门控: System 态走回调 → 主动 sync 回窗口外观。
    /// 自证: 人为拧偏主题再驱动 → 必须被拉回 (若门控误拦 System,
    /// 拧偏留存 → 断言败)。
    #[gpui::gpui_kit::test]
    fn system_preference_syncs_on_appearance_change(cx: &mut TestAppContext) {
        use gpui::gpui_kit::component::theme::{Theme, ThemeMode};

        let pref_path = fresh_theme_preference_path("system"); // 不存在 → 默认 System
        let _ = std::fs::remove_file(&pref_path);
        let (handle, app_entity) = open_app_with_prefs(cx, fresh_history_path(), pref_path, None);
        cx.update(|cx| {
            assert_eq!(
                Theme::global(cx).mode,
                ThemeMode::from(cx.window_appearance()),
                "构造时无文件 → System → 跟随外观"
            );
            // 人为拧偏 (模拟外观已翻、主题未跟的中间态)
            let drifted = match Theme::global(cx).mode {
                ThemeMode::Light => ThemeMode::Dark,
                ThemeMode::Dark => ThemeMode::Light,
            };
            Theme::change(drifted, None, cx);
        });
        handle
            .update(cx, |_, window, cx| {
                app_entity.update(cx, |app, cx| app.on_system_appearance_changed(window, cx))
            })
            .expect("drive appearance handler");
        cx.update(|cx| {
            assert_eq!(
                Theme::global(cx).mode,
                ThemeMode::from(cx.window_appearance()),
                "System 态: 回调把主题拉回窗口外观"
            );
        });
    }

    /// 回归 (crash fix): workspace-overview 行点击的 listener 在**面板 lease 内**执行,
    /// funnel 的 notify_panels 必须 `cx.defer` — 同步 panel.update 会重入
    /// panic/abort ("cannot update WorkspaceOverviewPanel while it is already being
    /// updated")。同时覆盖: 2.2 稳定身份载荷 +漏斗后面板确实重渲
    /// (defer 生效: 折叠后 agent 行从观测中消失)。
    #[gpui::gpui_kit::test]
    fn workspace_overview_row_click_toggles_collapse(cx: &mut TestAppContext) {
        cx.update(gpui::gpui_kit::init);
        let (handle, app_entity) = cx.update(|cx| {
            gpui::gpui_kit::open_window(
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

        // hermetic: 注入测试专用 workspace, 不依赖全局历史与外部配置
        let _ws_path = cx
            .update(|cx| app_entity.update(cx, |app, _cx| inject_test_workspace(app, "row-click")));
        let (path, before) = cx.update(|cx| {
            let app = app_entity.read(cx);
            let __snap = app.domains.workspace_of(None);
            let ws = __snap.workspace.as_ref().expect("注入的测试 workspace");
            // project root == workspace path (inject 约定); 初始未折叠
            (
                ws.path.to_string_lossy().into_owned(),
                ws.collapsed_projects.contains(&ws.path),
            )
        });

        // change `agent-launch-trust-menu` 5.1: 行内创建按钮已删 —— 折叠
        // 可见性的探针换成 **agent 行**自身的锚点 (spec: Project row collapse
        // toggle hides agent rows)。
        app_entity.update(cx, |app, cx| {
            use agent_subsystem::contract::{SessionId, SessionInfo, SessionStatus, SessionView};
            app.domains.set_sessions_view_for_test(SessionView {
                sessions: std::sync::Arc::from(vec![SessionInfo {
                    id: SessionId(7),
                    name: "row-click/pi-1".to_string(),
                    display_name: None,
                    location: agent_subsystem::contract::SessionLocation::from_working_dir(
                        PathBuf::from(&path),
                    ),
                    status: SessionStatus::Running,
                    busy: false,
                }]),
                active: Some(SessionId(7)),
            });
            app.workspace_overview.update(cx, |_p, cx| cx.notify());
        });
        cx.run_until_parked();

        let agent_anchor = "agent-close-btn-7".to_string();
        let row_id = format!("project-name-{path}");

        // 首帧: 行/agent 行进入观测注册表 (初始未折叠 -> 该行可见)
        let id = agent_anchor.clone();
        let _ = cx.update_window(handle, move |_, window, cx| {
            window.render_frame(cx);
            assert!(window.try_find(id).is_some(), "初始应展开, agent 行可见");
        });

        // 点击行 → listener (面板 lease 内) → funnel → defer notify
        // (修复前: 此处重入 panic → abort)
        let _ = cx.update_window(handle, |_, window, cx| {
            window.click(row_id.clone(), cx);
        });
        cx.run_until_parked();
        let after = cx.update(|cx| {
            let app = app_entity.read(cx);
            let __snap = app.domains.workspace_of(None);
            let ws = __snap.workspace.as_ref().expect("测试 workspace");
            ws.collapsed_projects.contains(&ws.path)
        });
        assert_ne!(
            before, after,
            "点击 project 行应切换折叠 (且不得重入 panic)"
        );
        // defer 生效: 面板已重渲, 折叠后 agent 行消失 (旧观测不能残留)
        let id = agent_anchor.clone();
        let _ = cx.update_window(handle, move |_, window, _cx| {
            assert!(
                window.try_find(id).is_none(),
                "折叠后面板必须重渲, agent 行应消失"
            );
        });

        // 再点恢复
        let _ = cx.update_window(handle, |_, window, cx| {
            window.click(row_id, cx);
        });
        cx.run_until_parked();
        let back = cx.update(|cx| {
            let app = app_entity.read(cx);
            let __snap = app.domains.workspace_of(None);
            let ws = __snap.workspace.as_ref().expect("测试 workspace");
            ws.collapsed_projects.contains(&ws.path)
        });
        assert_eq!(before, back, "再次点击应恢复原状态");
        let id = agent_anchor.clone();
        let _ = cx.update_window(handle, move |_, window, _cx| {
            assert!(
                window.try_find(id).is_some(),
                "展开后面板必须重渲, agent 行应回来"
            );
        });
    }

    // ===== single-workspace-project-model 新增测试 =====
    // (组 3: 启动恢复/空态/创建; 组 4: 门控/epoch; 组 5: 树/分组/状态栏;
    //  组 7: 全链路)。对话框 (rfd) 接线是正式构建胶水, 无头不触碰 —
    //  其决策点已拆成纯函数/同步方法被下面测试覆盖。

    use crate::launcher::history::History;
    use crate::project_model::{self};
    use asset_subsystem::contract::{AssetKind, AssetState, project_id};

    /// hermetic 临时目录 (进程 + 纳秒隔离)。
    /// 等资产镜像满足条件（总线异步落地 ⇒ 取代旧 `AssetManager` 的同步
    /// 读；生产侧由 50ms 泵自愈，测试要显式泵到条件）。形态仿
    /// `wait_sol_settled`。
    fn wait_asset_settled(
        cx: &mut TestAppContext,
        app: &gpui::gpui_kit::Entity<TerminalApp>,
        pred: impl Fn(&AssetState) -> bool,
        what: &str,
    ) {
        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(5);
        loop {
            cx.run_until_parked();
            app.update(cx, |app, cx| {
                app.poll_sessions(cx);
            });
            if cx.update(|cx| pred(&asset_state(app.read(cx)))) {
                return;
            }
            assert!(
                std::time::Instant::now() < deadline,
                "资产镜像未落定: {what}"
            );
            std::thread::sleep(std::time::Duration::from_millis(5));
        }
    }

    /// 资产视图：读**服务推来的镜像**（change asset-subsystem 4.5 ——
    /// `AssetManager` 已退役，无镜像按空态）。
    fn asset_state(app: &crate::app::TerminalApp) -> AssetState {
        app.domains
            .asset_view(None)
            .map(|s| s.state.clone())
            .unwrap_or(AssetState::Empty)
    }

    /// 测试内同步驱动 workspace-subsystem 的异步 git 出口 —— `spawn_blocking`
    /// 需要 tokio 上下文（change solution-git-offload：同步 git 已模块
    /// 私有, 测试 setup 一律走异步出口 + 本 executor）。
    fn block_on_git<F: std::future::Future>(fut: F) -> F::Output {
        static RT: std::sync::OnceLock<app_core::tokio::runtime::Runtime> =
            std::sync::OnceLock::new();
        RT.get_or_init(|| {
            app_core::tokio::runtime::Builder::new_multi_thread()
                .worker_threads(1)
                .enable_all()
                .thread_name("gui-git-test")
                .build()
                .expect("test runtime")
        })
        .block_on(fut)
    }

    fn temp_dir(tag: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!(
            "sw-{tag}-{}-{}",
            std::process::id(),
            SystemTime::now()
                .duration_since(UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        fs::create_dir_all(&dir).unwrap();
        dir
    }

    /// hermetic 空历史文件路径 (不存在 → load_at 得默认空历史)。
    pub(crate) fn fresh_history_path() -> PathBuf {
        let p = std::env::temp_dir().join(format!(
            "sw-hist-{}-{}.json",
            std::process::id(),
            SystemTime::now()
                .duration_since(UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        let _ = fs::remove_file(&p);
        p
    }

    /// 主题偏好注入缝的临时路径 (2.2 写纪律: 钉住态测试不碰进程共享的
    /// `default_path`)。同 pid+纳秒去撞, 先删旧文件保证"不存在"前提。
    fn fresh_theme_preference_path(tag: &str) -> PathBuf {
        let p = std::env::temp_dir().join(format!(
            "sw-theme-pref-{tag}-{}-{}.json",
            std::process::id(),
            SystemTime::now()
                .duration_since(UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        let _ = fs::remove_file(&p);
        p
    }

    /// rpc stub（embed change task 2.4）：应答 get_state 且带 model 探针
    /// —— 组件 `apply_get_state(probe)` 后状态行渲染 = 首帧内容来自
    /// stub 的证明（协议同上游 fake-pi，行 JSON 应答）。
    /// 跨平台（fix-nonmacos 返工）：不再写 POSIX `.sh`（Windows spawn
    /// os error 193）—— 返回共享 rustc 假 pi 的 rpc 模式 exe；plain/tagged
    /// 由 cwd 的 `rpc-tag` 标记区分（协议见 tests/fixtures/fake_pi.rs）。
    fn write_rpc_stub(_dir: &std::path::Path) -> std::path::PathBuf {
        ensure_fake_pi("rpc")
    }

    /// 带流标签的 rpc stub（group 3 测试）：`tag` 进 model 探针与流式
    /// delta（区分会话内容）；`slow_tail` = prompt 后先回一段、sleep 1s
    /// 再回尾段 + `message_end`（task 3.2 后台归约的慢流触发器——尾段
    /// 必须落在切后台之后）。`message_end` 带全量内容（上游自愈语义）。
    /// 跨平台：写 cwd 标记 + 返回共享 rpc 假 pi exe（原 `.sh` 已移植）。
    fn write_rpc_stub_tagged(
        dir: &std::path::Path,
        tag: &str,
        slow_tail: bool,
    ) -> std::path::PathBuf {
        let _ = fs::write(dir.join("rpc-tag"), tag);
        if slow_tail {
            let _ = fs::write(dir.join("rpc-slow"), "1");
        }
        ensure_fake_pi("rpc")
    }

    /// task 2.4 验证：新建（rpc 后端）→ attach → 组件挂载 + 中槽换底 +
    /// stub 探针首帧渲染 + 一步焦点（spec: Sidebar selection grants
    /// keyboard and IME focus in one step；design D10）。
    #[gpui::gpui_kit::test]
    fn embed_attach_mounts_component(cx: &mut TestAppContext) {
        use gpui::gpui_kit::base::dock::PanelId;
        use std::time::Duration;

        cx.update(gpui::gpui_kit::init);
        // 组件的归约泵是**后台线程 → tokio → gpui 前台任务**: 上游用
        // `#[cfg(not(test))]` 想让它只在生产态生效, 但 `cfg(test)` 只对被
        // 测 crate 自己成立——依赖方测试拿到的是生产态泵, 跨线程唤醒会被
        // 测试调度器判为非确定性并在 end_test panic (断言已全过之后)。
        // `allow_parking` 是官方 I/O 测试语义 (置 `parking_allowed_once`
        // 后放行跨线程唤醒, 且 block_until 改真实等待), 必须在首个后台
        // 唤醒之前调用。
        cx.executor().allow_parking();
        let (handle, app_entity) = open_app(cx, fresh_history_path(), None);

        // 工作区 + `.rpc_bin` → 测试工厂出 RpcSession 后端（可 attach）
        app_entity.update(cx, |app, _cx| {
            inject_test_workspace(app, "embed-attach");
        });
        let ws_path = cx.update(|cx| {
            app_entity
                .read(cx)
                .domains
                .workspace_of(None)
                .workspace
                .as_ref()
                .unwrap()
                .path
                .clone()
        });
        fs::create_dir_all(&ws_path).unwrap();
        let stub = write_rpc_stub(&ws_path);
        fs::write(Path::new(&ws_path).join(".rpc_bin"), stub.to_str().unwrap()).unwrap();

        // GUI 入口创建（create_agent → poll: created → sink → attach ask
        // → 回执 → from_parts 挂载 + 换底 + 焦点）
        let (_id, _) = test_sessions::create_session(cx, &app_entity, &ws_path);

        // 等组件挂载（attach 回执 + defer flush）
        let deadline = Instant::now() + Duration::from_secs(5);
        loop {
            cx.run_until_parked();
            cx.update(|cx| {
                app_entity.update(cx, |app, cx| {
                    app.poll_sessions(cx);
                })
            });
            cx.run_until_parked();
            let mounted = cx.update(|cx| {
                app_entity
                    .read(cx)
                    .console_surface
                    .read(cx)
                    .components
                    .len()
            });
            if mounted >= 1 {
                break;
            }
            assert!(Instant::now() < deadline, "组件未挂载 (attach 流程未完成)");
            std::thread::sleep(Duration::from_millis(20));
        }

        // 换底：console 面板 = 容器（design D1 首次挂载才换 —— 老后端
        // 会话 attach 必失败永不换底，旧网格测试过渡期保持绿）
        let swapped = cx.update(|cx| {
            let app = app_entity.read(cx);
            app.console_panel == PanelId::from(app.console_surface.entity_id())
        });
        assert!(swapped, "首次挂载后中槽换底为容器");

        // 首帧渲染：stub get_state 探针（model）注入组件状态 → 渲染在场
        let texts = render_texts(handle, cx);
        let joined = texts.join("\n");
        assert!(
            joined.contains("StubModel-9") || joined.contains("You:"),
            "组件首帧渲染 (stub 探针 model / 组件 chrome): {joined}"
        );

        // 一步焦点：挂载即 input_focus 聚焦（IME 归属随焦点，D10）
        cx.update_window(handle, |_, window, cx| {
            let app = app_entity.read(cx);
            let comp = app
                .console_surface
                .read(cx)
                .components
                .values()
                .next()
                .expect("组件在场")
                .clone();
            assert!(
                comp.read(cx).input_focus().is_focused(window),
                "挂载即一步焦点 (input_focus.is_focused)"
            );
        })
        .expect("update window");
    }

    /// task 2.5 验证：数据面直连——键入本地成帧、Enter 提交 prompt 经
    /// commander 往返、stub 流式回包渲染；事件与按键全走 commander 数据面。
    #[gpui::gpui_kit::test]
    fn embed_data_plane_is_direct(cx: &mut TestAppContext) {
        use std::time::Duration;

        cx.update(gpui::gpui_kit::init);
        // gpui 测试调度器非确定性检测开关 (I/O 测试官方语义): 上游组件的
        // 生产归约泵/命令回执以 **后台线程** 唤醒 gpui 任务 —— 上游自家
        // 测试靠 cfg(test) 手动泵规避, 依赖方拿不到 pump_ui_events, 只能
        // 走 allow_parking (parking_allowed_once 置位后放行跨线程唤醒;
        // block_until 同步切真实等待语义, 正合本测试的真实子进程 I/O)。
        // 必须在首个后台唤醒之前调用 (错误在 end_test 才 panic, 晚了已记录)。
        cx.executor().allow_parking();
        let (handle, app_entity) = open_app(cx, fresh_history_path(), None);

        app_entity.update(cx, |app, _cx| {
            inject_test_workspace(app, "embed-dp");
        });
        let ws_path = cx.update(|cx| {
            app_entity
                .read(cx)
                .domains
                .workspace_of(None)
                .workspace
                .as_ref()
                .unwrap()
                .path
                .clone()
        });
        fs::create_dir_all(&ws_path).unwrap();
        let stub = write_rpc_stub(&ws_path);
        fs::write(Path::new(&ws_path).join(".rpc_bin"), stub.to_str().unwrap()).unwrap();
        let (_id, _) = test_sessions::create_session(cx, &app_entity, &ws_path);

        // 等组件挂载（attach 回执 + defer flush）
        let deadline = Instant::now() + Duration::from_secs(5);
        loop {
            cx.run_until_parked();
            cx.update(|cx| {
                app_entity.update(cx, |app, cx| {
                    app.poll_sessions(cx);
                })
            });
            cx.run_until_parked();
            if cx.update(|cx| {
                app_entity
                    .read(cx)
                    .console_surface
                    .read(cx)
                    .components
                    .len()
            }) >= 1
            {
                break;
            }
            assert!(Instant::now() < deadline, "组件未挂载");
            std::thread::sleep(Duration::from_millis(20));
        }

        // 1) 键入（窗口文本注入 — 数据面不经总线）
        // 诊断钉: 输入前焦点必须在组件输入区 (D10)
        cx.update_window(handle, |_, window, cx| {
            let app = app_entity.read(cx);
            let comp = app
                .console_surface
                .read(cx)
                .components
                .values()
                .next()
                .expect("组件在场")
                .clone();
            assert!(
                comp.read(cx).input_focus().is_focused(window),
                "键入前焦点应在组件输入区"
            );
        })
        .expect("focus check");
        cx.update_window(handle, |_, window, cx| window.input("hi", cx))
            .expect("input");
        cx.run_until_parked();

        // 2) Enter 提交 prompt → commander 直达 stub → 流式回包渲染
        //    （transcript 事件流驱动、无本地回显 —— "含新字符"以录制
        //    日志证明: prompt 行携带键入字符经数据面上线）
        cx.simulate_keystrokes(handle, "enter");
        let deadline2 = Instant::now() + Duration::from_secs(5);
        loop {
            cx.run_until_parked();
            let texts = render_texts(handle, cx);
            if texts.join("\n").contains("hello-back-42") {
                break;
            }
            assert!(
                Instant::now() < deadline2,
                "prompt 流式回包未渲染: {texts:?}"
            );
            std::thread::sleep(Duration::from_millis(20));
        }
        let wire = fs::read_to_string(ws_path.join("pi-cmds.log")).unwrap_or_default();
        assert!(
            wire.contains(r#""type":"prompt""#) && wire.contains("hi"),
            "prompt 行携带键入字符 (commander 直达): {wire}"
        );
    }

    /// task 3.1 验证（spec: 组件-会话绑定与常驻切换 / Switching preserves
    /// per-session state）：A/B 两会话互切 —— 切换 = 挪可见性 + set
    /// active：双组件**实体身份不变**（切换不新建/销毁终端实体）、切换
    /// 零 pi 往返（无重载闪烁）、每会话状态（transcript）连续保留。
    /// 滚动位/展开态存于同一未触实体内 —— 身份不变即状态保留（spec
    /// 不变量：切换 MUST NOT re-enter spawn/load_state/mount/subscribe/
    /// attach；本测以实体身份 + 零 pi 往返两面钉死）。
    #[gpui::gpui_kit::test]
    fn embed_switch_keeps_resident_components(cx: &mut TestAppContext) {
        use agent_subsystem::contract::SessionId;
        use gpui::gpui_kit::base::dock::PanelId;
        use std::time::Duration;

        cx.update(gpui::gpui_kit::init);
        cx.executor().allow_parking();
        let (handle, app_entity) = open_app(cx, fresh_history_path(), None);
        // workspace 需在场（create_agent 前置）；会话根另设双目录（各自 stub）
        app_entity.update(cx, |app, _cx| {
            inject_test_workspace(app, "sw31");
        });
        let ws_path = cx.update(|cx| {
            app_entity
                .read(cx)
                .domains
                .workspace_of(None)
                .workspace
                .as_ref()
                .unwrap()
                .path
                .clone()
        });
        fs::create_dir_all(&ws_path).unwrap();

        // 两个工作区（各自 stub —— 流标签区分会话内容）
        let mut roots = Vec::new();
        for tag in ["swA", "swB"] {
            let root = std::env::temp_dir().join(format!(
                "sw31-{tag}-{}-{}",
                std::process::id(),
                SystemTime::now()
                    .duration_since(UNIX_EPOCH)
                    .unwrap()
                    .as_nanos()
            ));
            fs::create_dir_all(&root).unwrap();
            let stub = write_rpc_stub_tagged(&root, tag, false);
            fs::write(root.join(".rpc_bin"), stub.to_str().unwrap()).unwrap();
            roots.push(root);
        }
        let mut ids: Vec<SessionId> = Vec::new();
        for root in &roots {
            let (id, _) = test_sessions::create_session(cx, &app_entity, root);
            ids.push(id);
        }
        let (a, b) = (ids[0], ids[1]);

        // 等两组件挂载
        let deadline = Instant::now() + Duration::from_secs(5);
        loop {
            cx.run_until_parked();
            cx.update(|cx| {
                app_entity.update(cx, |app, cx| {
                    app.poll_sessions(cx);
                })
            });
            cx.run_until_parked();
            if cx.update(|cx| {
                app_entity
                    .read(cx)
                    .console_surface
                    .read(cx)
                    .components
                    .len()
            }) >= 2
            {
                break;
            }
            assert!(Instant::now() < deadline, "两组件未挂载");
            std::thread::sleep(Duration::from_millis(20));
        }

        // 选 A → 键入 + Enter → A 流入内容（per-session 状态底料）
        cx.update_window(handle, |_, window, cx| {
            app_entity.update(cx, |app, cx| {
                app.on_workspace_overview_event(
                    super::WorkspaceOverviewEvent::SelectAgent(a),
                    window,
                    cx,
                );
            });
        })
        .expect("select A");
        let deadline = Instant::now() + Duration::from_secs(3);
        while cx.update(|cx| app_entity.read(cx).active_session(cx)) != Some(a) {
            cx.run_until_parked();
            cx.update(|cx| {
                app_entity.update(cx, |app, cx| {
                    app.poll_sessions(cx);
                })
            });
            assert!(Instant::now() < deadline, "active 未到 A");
            std::thread::sleep(Duration::from_millis(10));
        }
        // D10 一步焦点落 A（免再点）：等 switch_console_tab 消费成功回执
        let deadline = Instant::now() + Duration::from_secs(3);
        loop {
            cx.run_until_parked();
            cx.update(|cx| {
                app_entity.update(cx, |app, cx| {
                    app.poll_sessions(cx);
                })
            });
            let focused = cx
                .update_window(handle, |_, window, cx| {
                    let app = app_entity.read(cx);
                    app.console_surface
                        .read(cx)
                        .components
                        .get(&a)
                        .expect("A 组件在场")
                        .read(cx)
                        .input_focus()
                        .is_focused(window)
                })
                .expect("focus check");
            if focused {
                break;
            }
            assert!(Instant::now() < deadline, "选 A 后焦点未落 A 组件输入区");
            std::thread::sleep(Duration::from_millis(10));
        }
        cx.update_window(handle, |_, window, cx| window.input("hi", cx))
            .expect("input");
        cx.run_until_parked();
        cx.simulate_keystrokes(handle, "enter");
        let deadline = Instant::now() + Duration::from_secs(5);
        loop {
            cx.run_until_parked();
            let texts = render_texts(handle, cx);
            if texts.join("\n").contains("swA-2") {
                break;
            }
            assert!(Instant::now() < deadline, "A 流式未落地");
            std::thread::sleep(Duration::from_millis(20));
        }

        // 基线：实体身份表 + A 状态 + 双 stub 的 pi 往返行数（settle 后取）
        let identities = |cx: &mut TestAppContext| {
            cx.update(|cx| {
                let app = app_entity.read(cx);
                let mut v: Vec<(SessionId, PanelId)> = app
                    .console_surface
                    .read(cx)
                    .components
                    .iter()
                    .map(|(k, c)| (*k, PanelId::from(c.entity_id())))
                    .collect();
                v.sort_by_key(|(k, _)| k.0);
                v
            })
        };
        let state_of = |cx: &mut TestAppContext, id: SessionId| {
            cx.update(|cx| {
                let app = app_entity.read(cx);
                app.console_surface
                    .read(cx)
                    .components
                    .get(&id)
                    .expect("组件在场")
                    .read(cx)
                    .state()
                    .session()
                    .entries()
                    .iter()
                    .map(|e| format!("{e:?}"))
                    .collect::<Vec<_>>()
                    .join("\n")
            })
        };
        std::thread::sleep(Duration::from_millis(300)); // 补全类异步往返落定
        let base_ids = identities(cx);
        assert_eq!(base_ids.len(), 2, "双组件在场");
        // 尾部 reduce (end → flush → transcript 条目) 由后台线程投递, 而 sleep
        // 不泵执行器 → 盲断言会读到 0 条 (时序竞态, 排查 2026-12-01: 单跑
        // 连红, sleep 后补一次泵即绿)。轮询到条目落定, 与本文件其它 wait 同款。
        let deadline = Instant::now() + Duration::from_secs(3);
        let base_state = loop {
            cx.run_until_parked();
            let st = state_of(cx, a);
            if st.contains("swA-2") {
                break st;
            }
            assert!(Instant::now() < deadline, "A 状态底料: {st}");
            std::thread::sleep(Duration::from_millis(20));
        };
        let log_lines = |cx: &mut TestAppContext| -> usize {
            let _ = cx;
            roots
                .iter()
                .map(|r| {
                    fs::read_to_string(r.join("pi-cmds.log"))
                        .unwrap_or_default()
                        .lines()
                        .count()
                })
                .sum()
        };
        let base_logs = log_lines(cx);

        // A → B → A 互切
        for target in [b, a] {
            cx.update_window(handle, |_, window, cx| {
                app_entity.update(cx, |app, cx| {
                    app.on_workspace_overview_event(
                        super::WorkspaceOverviewEvent::SelectAgent(target),
                        window,
                        cx,
                    );
                });
            })
            .expect("select");
            let deadline = Instant::now() + Duration::from_secs(3);
            while cx.update(|cx| app_entity.read(cx).active_session(cx)) != Some(target) {
                cx.run_until_parked();
                cx.update(|cx| {
                    app_entity.update(cx, |app, cx| {
                        app.poll_sessions(cx);
                    })
                });
                assert!(Instant::now() < deadline, "active 未到 {target:?}");
                std::thread::sleep(Duration::from_millis(10));
            }
            // 切换即断言：实体身份不变（无新建/销毁）、A 状态保留
            assert_eq!(identities(cx), base_ids, "切换不动组件实体身份");
            assert_eq!(state_of(cx, a), base_state, "A 状态跨切换保留");
        }

        // 零 pi 往返（无重载闪烁：spawn/load_state 重入会落 get_state 行）
        assert_eq!(log_lines(cx), base_logs, "切换零 pi 往返");
        // 回 A 后可见面 = A 的保留状态（spec: 切换保留每会话状态）
        let texts = render_texts(handle, cx);
        assert!(
            texts.join("\n").contains("swA-2"),
            "回 A 显示 A 的保留状态: {texts:?}"
        );
    }

    /// task 3.2 验证（spec: Background sessions keep streaming）：B 后台
    /// （非可见）收流式 —— 非可见组件的 reduce 泵照常消费事件；切到 B
    /// 时内容已最新。
    #[gpui::gpui_kit::test]
    fn embed_background_component_keeps_reducing(cx: &mut TestAppContext) {
        use agent_subsystem::contract::SessionId;
        use std::time::Duration;

        cx.update(gpui::gpui_kit::init);
        cx.executor().allow_parking();
        let (handle, app_entity) = open_app(cx, fresh_history_path(), None);
        // workspace 需在场（create_agent 前置）；会话根另设双目录（各自 stub）
        app_entity.update(cx, |app, _cx| {
            inject_test_workspace(app, "sw32");
        });
        let ws_path = cx.update(|cx| {
            app_entity
                .read(cx)
                .domains
                .workspace_of(None)
                .workspace
                .as_ref()
                .unwrap()
                .path
                .clone()
        });
        fs::create_dir_all(&ws_path).unwrap();

        // 两工作区（慢尾 stub —— 尾段落在切后台之后）
        let mut roots = Vec::new();
        for tag in ["bgA", "bgB"] {
            let root = std::env::temp_dir().join(format!(
                "sw32-{tag}-{}-{}",
                std::process::id(),
                SystemTime::now()
                    .duration_since(UNIX_EPOCH)
                    .unwrap()
                    .as_nanos()
            ));
            fs::create_dir_all(&root).unwrap();
            let stub = write_rpc_stub_tagged(&root, tag, true);
            fs::write(root.join(".rpc_bin"), stub.to_str().unwrap()).unwrap();
            roots.push(root);
        }
        let mut ids: Vec<SessionId> = Vec::new();
        for root in &roots {
            let (id, _) = test_sessions::create_session(cx, &app_entity, root);
            ids.push(id);
        }
        let (a, b) = (ids[0], ids[1]);
        let deadline = Instant::now() + Duration::from_secs(5);
        loop {
            cx.run_until_parked();
            cx.update(|cx| {
                app_entity.update(cx, |app, cx| {
                    app.poll_sessions(cx);
                })
            });
            cx.run_until_parked();
            if cx.update(|cx| {
                app_entity
                    .read(cx)
                    .console_surface
                    .read(cx)
                    .components
                    .len()
            }) >= 2
            {
                break;
            }
            assert!(Instant::now() < deadline, "两组件未挂载");
            std::thread::sleep(Duration::from_millis(20));
        }

        let select = |cx: &mut TestAppContext, target: SessionId| {
            cx.update_window(handle, |_, window, cx| {
                app_entity.update(cx, |app, cx| {
                    app.on_workspace_overview_event(
                        super::WorkspaceOverviewEvent::SelectAgent(target),
                        window,
                        cx,
                    );
                });
            })
            .expect("select");
        };
        let wait_active = |cx: &mut TestAppContext, target: SessionId| {
            let deadline = Instant::now() + Duration::from_secs(3);
            while cx.update(|cx| app_entity.read(cx).active_session(cx)) != Some(target) {
                cx.run_until_parked();
                cx.update(|cx| {
                    app_entity.update(cx, |app, cx| {
                        app.poll_sessions(cx);
                    })
                });
                assert!(Instant::now() < deadline, "active 未到 {target:?}");
                std::thread::sleep(Duration::from_millis(10));
            }
        };
        let b_text = |cx: &mut TestAppContext| {
            cx.update(|cx| {
                let app = app_entity.read(cx);
                app.console_surface
                    .read(cx)
                    .components
                    .get(&b)
                    .expect("B 组件在场")
                    .read(cx)
                    .state()
                    .session()
                    .entries()
                    .iter()
                    .map(|e| format!("{e:?}"))
                    .collect::<Vec<_>>()
                    .join("\n")
            })
        };

        // B（active）键入 + Enter 触发慢流；立即切 A —— 尾段（1s 后）落
        // 在 B 后台期间
        select(cx, b);
        wait_active(cx, b);
        // D10 一步焦点落 B（免再点）：等 switch_console_tab 消费成功回执
        let deadline = Instant::now() + Duration::from_secs(3);
        loop {
            cx.run_until_parked();
            cx.update(|cx| {
                app_entity.update(cx, |app, cx| {
                    app.poll_sessions(cx);
                })
            });
            let focused = cx
                .update_window(handle, |_, window, cx| {
                    let app = app_entity.read(cx);
                    app.console_surface
                        .read(cx)
                        .components
                        .get(&b)
                        .expect("B 组件在场")
                        .read(cx)
                        .input_focus()
                        .is_focused(window)
                })
                .expect("focus check");
            if focused {
                break;
            }
            assert!(
                Instant::now() < deadline,
                "选 B 后焦点未落 B 组件输入区 (一步焦点)"
            );
            std::thread::sleep(Duration::from_millis(10));
        }
        cx.update_window(handle, |_, window, cx| window.input("hi", cx))
            .expect("input");
        cx.run_until_parked();
        cx.simulate_keystrokes(handle, "enter");
        cx.run_until_parked();
        select(cx, a);
        wait_active(cx, a);

        // B 后台期间其组件继续归约：慢尾（bgB-2）到达并落 transcript
        let deadline = Instant::now() + Duration::from_secs(8);
        loop {
            cx.run_until_parked();
            if b_text(cx).contains("bgB-2") {
                break;
            }
            assert!(
                Instant::now() < deadline,
                "后台组件未继续归约 (B 状态: {})",
                b_text(cx)
            );
            std::thread::sleep(Duration::from_millis(20));
        }
        assert_eq!(
            cx.update(|cx| app_entity.read(cx).active_session(cx)),
            Some(a),
            "B 归约期间可见会话仍是 A"
        );
        // 切到 B 时内容已最新（spec: its content is current when displayed）
        select(cx, b);
        wait_active(cx, b);
        let texts = render_texts(handle, cx);
        assert!(
            texts.join("\n").contains("bgB-2"),
            "切到 B 内容已最新: {texts:?}"
        );
    }

    /// 恢复链 stub（task 3.3/3.4）：get_state（逐次计数 model —— 挂载前
    /// 新探活的判据）、get_messages（固定 `pairs` 对历史）、prompt 流式
    /// （`slow` = 第二段与 message_end 押 2s —— 3.4 在途窗口）；启动即写
    /// `pi.pid`（进程未重启判据）。
    /// 跨平台：写 cwd 标记 + 返回共享 rpc 假 pi exe（原 `.sh` 已移植）。
    pub(crate) fn write_restore_stub(
        dir: &std::path::Path,
        tag: &str,
        pairs: usize,
        slow: bool,
    ) -> std::path::PathBuf {
        let _ = fs::write(dir.join("rpc-mode"), "restore");
        let _ = fs::write(dir.join("rpc-tag"), tag);
        let _ = fs::write(dir.join("rpc-pairs"), pairs.to_string());
        if slow {
            let _ = fs::write(dir.join("rpc-slow"), "1");
        }
        ensure_fake_pi("rpc")
    }

    /// task 3.3 验证（spec: 断开重连恢复三场景）：组件销毁重建后 40 条
    /// 历史全量渲染、进程未重启、客户端态为默认。恢复链 = get_state
    /// （挂载前取新探活）+ get_messages（订阅后整体重建，幂等）。
    #[gpui::gpui_kit::test]
    fn embed_restore_rebuilds_history_on_reattach(cx: &mut TestAppContext) {
        use std::time::Duration;

        cx.update(gpui::gpui_kit::init);
        cx.executor().allow_parking();
        let (handle, app_entity) = open_app(cx, fresh_history_path(), None);
        app_entity.update(cx, |app, _cx| {
            inject_test_workspace(app, "sw33");
        });
        let ws_path = cx.update(|cx| {
            app_entity
                .read(cx)
                .domains
                .workspace_of(None)
                .workspace
                .as_ref()
                .unwrap()
                .path
                .clone()
        });
        fs::create_dir_all(&ws_path).unwrap();

        let root = std::env::temp_dir().join(format!(
            "sw33-rs-{}-{}",
            std::process::id(),
            SystemTime::now()
                .duration_since(UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        fs::create_dir_all(&root).unwrap();
        let stub = write_restore_stub(&root, "rs", 20, false); // 20 对 = 40 条
        fs::write(root.join(".rpc_bin"), stub.to_str().unwrap()).unwrap();

        let (id, _) = test_sessions::create_session(cx, &app_entity, &root);
        let entries_of = |cx: &mut TestAppContext| -> usize {
            cx.update(|cx| {
                app_entity
                    .read(cx)
                    .console_surface
                    .read(cx)
                    .components
                    .get(&id)
                    .map(|c| c.read(cx).state().session().entries().len())
                    .unwrap_or(0)
            })
        };
        let wait_entries = |cx: &mut TestAppContext, want: usize| {
            let deadline = Instant::now() + Duration::from_secs(5);
            while entries_of(cx) < want {
                cx.run_until_parked();
                cx.update(|cx| {
                    app_entity.update(cx, |app, cx| {
                        app.poll_sessions(cx);
                    })
                });
                assert!(
                    Instant::now() < deadline,
                    "恢复链未落地 (entries={}, want={want})",
                    entries_of(cx)
                );
                std::thread::sleep(Duration::from_millis(20));
            }
        };
        // 首挂也跑恢复链 —— 40 条已进组件
        wait_entries(cx, 40);
        let pid_before = fs::read_to_string(root.join("pi.pid")).unwrap_or_default();

        // 销毁组件实体 + sink 强引用 → 配对变陈旧 (S2) → 重挂：新 attach
        // 替换陈旧配对（spec: Stale binding replaced on re-attach）
        app_entity.update(cx, |app, cx| {
            app.console_surface.update(cx, |cs, _| {
                cs.components.remove(&id);
                cs.sinks.remove(&id);
            });
        });
        assert_eq!(
            cx.update(|cx| app_entity
                .read(cx)
                .console_surface
                .read(cx)
                .components
                .len()),
            0,
            "组件已销毁"
        );
        app_entity.update(cx, |app, cx| {
            // task 4.5 (D2): root 转口 (重发 attach 测试缝, SinkRef 柄)
            let _ = app.domains.spawn_and_attach(id);
            app.kick_input_drain(cx);
        });
        wait_entries(cx, 40);

        // 40 条历史全量渲染（spec: History restored after reconnect）
        let (entries, inflight) = cx.update(|cx| {
            let app = app_entity.read(cx);
            let c = app
                .console_surface
                .read(cx)
                .components
                .get(&id)
                .expect("重挂组件在场");
            let st = c.read(cx).state().session();
            (st.entries().len(), st.is_in_flight())
        });
        assert_eq!(entries, 40, "组件销毁重建后 40 条历史全量渲染");
        assert!(!inflight, "客户端态为默认（无在途残迹）");
        // 进程未重启（spec: without restarting the process）
        assert_eq!(
            fs::read_to_string(root.join("pi.pid")).unwrap_or_default(),
            pid_before,
            "进程未重启"
        );
        // 恢复链双腿的往返证据：get_messages × 2（每挂载一次）、
        // get_state × 3（1 次探活=spawn + 2 次恢复链）——重建未重开进程
        let wire = fs::read_to_string(root.join("pi-cmds.log")).unwrap_or_default();
        assert_eq!(
            wire.matches("\"type\":\"get_messages\"").count(),
            2,
            "每挂载一条 get_messages 恢复链: {wire}"
        );
        assert_eq!(
            wire.matches("\"type\":\"get_state\"").count(),
            3,
            "1 次探活 + 2 次挂载前新探活: {wire}"
        );
        // 渲染面：历史尾部可见（视口只现尾几条 —— 全量在 transcript，上断言）
        let texts = render_texts(handle, cx);
        let joined = texts.join("\n");
        assert!(
            joined.contains("a19") && joined.contains("model:rs-state-3"),
            "尾部渲染 + 恢复链新探活生效 (rs-state-3 = 重挂后的 get_state): {joined:?}"
        );
    }

    /// task 3.4 验证（R1 竞态回归，spec: 流式中注入后自愈）：turn 进行中
    /// 销毁重建组件 —— 快照 2 条历史 + 在途 turn 的漏前缀 delta 落暂态，
    /// `message_end` 全量内容收束后无重复/缺块（允许重建瞬间已知瞬态）。
    #[gpui::gpui_kit::test]
    fn embed_restore_midturn_self_heals(cx: &mut TestAppContext) {
        use std::time::Duration;

        cx.update(gpui::gpui_kit::init);
        cx.executor().allow_parking();
        let (handle, app_entity) = open_app(cx, fresh_history_path(), None);
        app_entity.update(cx, |app, _cx| {
            inject_test_workspace(app, "sw34");
        });
        let ws_path = cx.update(|cx| {
            app_entity
                .read(cx)
                .domains
                .workspace_of(None)
                .workspace
                .as_ref()
                .unwrap()
                .path
                .clone()
        });
        fs::create_dir_all(&ws_path).unwrap();

        let root = std::env::temp_dir().join(format!(
            "sw34-rd-{}-{}",
            std::process::id(),
            SystemTime::now()
                .duration_since(UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        fs::create_dir_all(&root).unwrap();
        let stub = write_restore_stub(&root, "rd", 1, true); // 1 对历史 + 慢尾
        fs::write(root.join(".rpc_bin"), stub.to_str().unwrap()).unwrap();

        let (id, _) = test_sessions::create_session(cx, &app_entity, &root);
        let deadline = Instant::now() + Duration::from_secs(5);
        while cx.update(|cx| {
            app_entity
                .read(cx)
                .console_surface
                .read(cx)
                .components
                .len()
        }) < 1
        {
            cx.run_until_parked();
            cx.update(|cx| {
                app_entity.update(cx, |app, cx| {
                    app.poll_sessions(cx);
                })
            });
            assert!(Instant::now() < deadline, "首挂未完成");
            std::thread::sleep(Duration::from_millis(20));
        }

        // 键入 + Enter → turn 起流（rd-p1 即到；-p2 与 message_end 押 2s）
        cx.update_window(handle, |_, window, cx| window.input("hi", cx))
            .expect("input");
        cx.run_until_parked();
        cx.simulate_keystrokes(handle, "enter");
        let deadline = Instant::now() + Duration::from_secs(5);
        loop {
            cx.run_until_parked();
            let texts = render_texts(handle, cx);
            if texts.join("\n").contains("rd-p1") {
                break;
            }
            assert!(Instant::now() < deadline, "turn 未起流");
            std::thread::sleep(Duration::from_millis(20));
        }

        // turn 进行中销毁重建（落在 stub 的 sleep 窗内）
        app_entity.update(cx, |app, cx| {
            app.console_surface.update(cx, |cs, _| {
                cs.components.remove(&id);
                cs.sinks.remove(&id);
            });
        });
        app_entity.update(cx, |app, cx| {
            // task 4.5 (D2): root 转口 (重发 attach 测试缝, SinkRef 柄)
            let _ = app.domains.spawn_and_attach(id);
            app.kick_input_drain(cx);
        });

        // message_end 全量内容收束 → 无重复/缺块
        let dump = |cx: &mut TestAppContext| -> String {
            cx.update(|cx| {
                app_entity
                    .read(cx)
                    .console_surface
                    .read(cx)
                    .components
                    .get(&id)
                    .map(|c| {
                        c.read(cx)
                            .state()
                            .session()
                            .entries()
                            .iter()
                            .map(|e| format!("{e:?}"))
                            .collect::<Vec<_>>()
                            .join("\n")
                    })
                    .unwrap_or_default()
            })
        };
        let deadline = Instant::now() + Duration::from_secs(8);
        loop {
            cx.run_until_parked();
            cx.update(|cx| {
                app_entity.update(cx, |app, cx| {
                    app.poll_sessions(cx);
                })
            });
            if dump(cx).contains("rd-p1-p2") {
                break;
            }
            assert!(
                Instant::now() < deadline,
                "message_end 未收束: {}",
                dump(cx)
            );
            std::thread::sleep(Duration::from_millis(20));
        }
        let d = dump(cx);
        // 历史 2 条 + 在途 turn 1 条；全量内容恰一条（无重复）
        assert_eq!(
            d.lines().count(),
            3,
            "快照 2 条 + 收束 1 条（无重复/缺块）: {d}"
        );
        assert_eq!(
            d.matches("rd-p1-p2").count(),
            1,
            "message_end 全量内容恰一条: {d}"
        );
        assert!(d.contains("q0") && d.contains("a0"), "快照历史在场: {d}");
    }

    /// task 4.4 验证（spec theming MODIFIED：Theme change updates live
    /// sessions / No injection on spawn）：主题切换（偏好 + 系统外观）→
    /// 控制台随全局 Theme 热切换（重绘读到新 mode，test kit 无颜色快照
    /// —— `ConsoleSurface::rendered_mode` 代笔）、会话不重启、内容不丢、
    /// 无注入调用（trace 零 theme 消息）。
    #[gpui::gpui_kit::test]
    fn theme_switch_hot_redraws_console_without_restart(cx: &mut TestAppContext) {
        use gpui::gpui_kit::component::theme::{Theme, ThemeMode};
        use std::time::Duration;

        cx.update(gpui::gpui_kit::init);
        cx.executor().allow_parking();
        // 主题偏好写临时路径（2.2 写纪律：不碰进程共享 default_path）
        let pref_path = fresh_theme_preference_path("theme-hot");
        let (handle, app_entity) =
            open_app_with_prefs(cx, fresh_history_path(), pref_path.clone(), None);
        app_entity.update(cx, |app, _cx| {
            inject_test_workspace(app, "theme-hot");
        });
        let ws_path = cx.update(|cx| {
            app_entity
                .read(cx)
                .domains
                .workspace_of(None)
                .workspace
                .as_ref()
                .unwrap()
                .path
                .clone()
        });
        fs::create_dir_all(&ws_path).unwrap();
        let root = std::env::temp_dir().join(format!(
            "theme-hot-{}-{}",
            std::process::id(),
            SystemTime::now()
                .duration_since(UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        fs::create_dir_all(&root).unwrap();
        let stub = write_restore_stub(&root, "th", 1, false);
        fs::write(root.join(".rpc_bin"), stub.to_str().unwrap()).unwrap();
        let (id, _) = test_sessions::create_session(cx, &app_entity, &root);
        let deadline = Instant::now() + Duration::from_secs(5);
        while cx.update(|cx| {
            app_entity
                .read(cx)
                .console_surface
                .read(cx)
                .components
                .len()
        }) < 1
        {
            cx.run_until_parked();
            cx.update(|cx| {
                app_entity.update(cx, |app, cx| {
                    app.poll_sessions(cx);
                })
            });
            assert!(Instant::now() < deadline, "组件未挂载");
            std::thread::sleep(Duration::from_millis(20));
        }

        // 基线：组件身份 + 会话状态 + transcript（切换后须逐项不变）
        let snap = |cx: &mut TestAppContext| {
            cx.update(|cx| {
                let app = app_entity.read(cx);
                let comp = app
                    .console_surface
                    .read(cx)
                    .components
                    .get(&id)
                    .expect("组件在场");
                (
                    gpui::gpui_kit::base::dock::PanelId::from(comp.entity_id()),
                    app.domains
                        .sessions_view()
                        .and_then(|v| v.sessions.iter().find(|s| s.id == id).cloned())
                        .map(|s| s.status),
                    comp.read(cx).state().session().entries().len(),
                )
            })
        };
        let base = snap(cx);
        let rendered = |cx: &mut TestAppContext| {
            cx.update(|cx| app_entity.read(cx).console_surface.read(cx).rendered_mode)
        };
        // 渲一帧让 console surface 记录当前 mode
        let _ = render_texts(handle, cx);

        // ---- 偏好切换：Dark → 控制台热重绘读到 Dark ----
        cx.update_window(handle, |_, window, cx| {
            app_entity.update(cx, |app, cx| {
                app.set_theme_mode(ThemePreference::Dark, window, cx);
            });
        })
        .expect("set_theme_mode");
        let _ = render_texts(handle, cx);
        assert_eq!(
            cx.update(|cx| Theme::global(cx).mode),
            ThemeMode::Dark,
            "偏好切换落地全局 Theme"
        );
        assert_eq!(
            rendered(cx),
            ThemeMode::Dark,
            "控制台重绘读到新主题 (spec: consoles re-render in the new theme)"
        );
        assert_eq!(snap(cx), base, "切换不重启会话、不丢内容");

        // ---- 偏好切回 Light → 热重绘跟随 ----
        cx.update_window(handle, |_, window, cx| {
            app_entity.update(cx, |app, cx| {
                app.set_theme_mode(ThemePreference::Light, window, cx);
            });
        })
        .expect("set_theme_mode");
        let _ = render_texts(handle, cx);
        assert_eq!(rendered(cx), ThemeMode::Light, "偏好回切热重绘跟随");
        assert_eq!(snap(cx), base, "回切同样不重启不丢内容");

        // ---- 系统外观路径：钉住态忽略，System 跟随 ----
        cx.update_window(handle, |_, window, cx| {
            app_entity.update(cx, |app, cx| {
                // 钉住 Light 时系统外观翻转不生效 (spec: Pinned preference
                // holds against system changes)
                app.on_system_appearance_changed(window, cx);
            });
        })
        .expect("appearance");
        let _ = render_texts(handle, cx);
        assert_eq!(rendered(cx), ThemeMode::Light, "钉住态忽略系统外观翻转");
        // 切 System → 跟随外观
        cx.update_window(handle, |_, window, cx| {
            app_entity.update(cx, |app, cx| {
                app.set_theme_mode(ThemePreference::System, window, cx);
                app.on_system_appearance_changed(window, cx);
            });
        })
        .expect("system follow");
        let _ = render_texts(handle, cx);
        let appearance = cx.update(|cx| ThemeMode::from(cx.window_appearance()));
        assert_eq!(rendered(cx), appearance, "System 跟随外观热重绘");
        assert_eq!(snap(cx), base, "全程会话不重启");

        let _ = fs::remove_dir_all(&root);
        let _ = fs::remove_file(&pref_path);
    }

    /// 选区复制 stub（task 5.1）：`get_messages` 载荷含**四类可选中内容**
    /// —— 消息文本（CJK+ASCII）、工具卡（toolCall 头行）、`!bash` 条目、
    /// 通知（errorMessage 空消息）——恢复链注入后供跨条目拖选复制断言。
    /// 跨平台：写 cwd 标记 + 返回共享 rpc 假 pi exe（原 `.sh` 已移植）。
    fn write_selection_stub(dir: &std::path::Path) -> std::path::PathBuf {
        let _ = fs::write(dir.join("rpc-mode"), "selection");
        ensure_fake_pi("rpc")
    }

    /// 退出意图 e2e 夹具（task 4.4）：`rpc-mode=idle` —— get_state 双 false
    /// → 宿主 `ask_idle` 回 `Some(true)` → 退出路径零弹框（不碰 rfd）。
    fn write_idle_stub(dir: &std::path::Path) -> std::path::PathBuf {
        let _ = fs::write(dir.join("rpc-mode"), "idle");
        ensure_fake_pi("rpc")
    }

    /// pi 自退场景夹具（task 5.2: Subprocess exits on its own）：
    /// `rpc-mode=natural-exit` —— 收到 prompt 即进程结束。
    fn write_natural_exit_stub(dir: &std::path::Path) -> std::path::PathBuf {
        let _ = fs::write(dir.join("rpc-mode"), "natural-exit");
        ensure_fake_pi("rpc")
    }

    /// task 5.1 验证（spec: Terminal area text selection / Copy selection
    /// with Cmd+C）：跨条目拖选（消息文本 CJK+ASCII、工具卡、`!bash`、
    /// 通知四类）→ `secondary-c` → 剪贴板 == 实时选区（CJK 恰一次、行以
    /// 换行拼接）；复制不改选区。选区建立与参与面依赖上游
    /// `TextSelection`/SelectableText 全覆盖（add-output-area-selection）。
    #[gpui::gpui_kit::test]
    fn copy_selected_console_text_to_clipboard(cx: &mut TestAppContext) {
        use gpui::gpui_kit::base::TextSelection;
        use gpui::gpui_kit::{
            MouseButton, MouseDownEvent, MouseMoveEvent, MouseUpEvent, PlatformInput, point, px,
        };
        use std::time::Duration;

        cx.update(gpui::gpui_kit::init);
        cx.executor().allow_parking();
        let (handle, app_entity) = open_app(cx, fresh_history_path(), None);
        app_entity.update(cx, |app, _cx| {
            inject_test_workspace(app, "copy-sel");
        });
        let ws_path = cx.update(|cx| {
            app_entity
                .read(cx)
                .domains
                .workspace_of(None)
                .workspace
                .as_ref()
                .unwrap()
                .path
                .clone()
        });
        fs::create_dir_all(&ws_path).unwrap();
        let root = std::env::temp_dir().join(format!(
            "copy-sel-root-{}-{}",
            std::process::id(),
            SystemTime::now()
                .duration_since(UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        fs::create_dir_all(&root).unwrap();
        let stub = write_selection_stub(&root);
        fs::write(root.join(".rpc_bin"), stub.to_str().unwrap()).unwrap();
        let (id, _) = test_sessions::create_session(cx, &app_entity, &root);

        // 等挂载 + 恢复链落地（四类内容进 transcript）
        let deadline = Instant::now() + Duration::from_secs(5);
        loop {
            cx.run_until_parked();
            cx.update(|cx| {
                app_entity.update(cx, |app, cx| {
                    app.poll_sessions(cx);
                })
            });
            cx.run_until_parked();
            let n = cx.update(|cx| {
                app_entity
                    .read(cx)
                    .console_surface
                    .read(cx)
                    .components
                    .get(&id)
                    .map(|c| c.read(cx).state().session().entries().len())
                    .unwrap_or(0)
            });
            // 5 条消息 → 4 条目（toolResult 并入工具卡条目）
            if n >= 4 {
                break;
            }
            assert!(Instant::now() < deadline, "四类内容未恢复 (entries={n})");
            std::thread::sleep(Duration::from_millis(20));
        }

        // 预置剪贴板标记（隔离 + 可断言被覆盖）
        cx.update(|cx| {
            cx.write_to_clipboard(gpui::gpui_kit::ClipboardItem::new_string(
                "MARKER".to_string(),
            ))
        });

        // 拖选：首条消息文本起点 → 末条通知文本终点（跨条目）
        let locate = |cx: &mut TestAppContext, needle: &str| {
            cx.update_window(handle, |_, window, _| {
                gpui::gpui_kit::base::test_support::texts(window)
                    .iter()
                    .find(|t| t.text().contains(needle))
                    .map(|t| t.bounds())
            })
            .expect("locate")
        };
        // 诊断: 拖前焦点 (create 成功 → switch_console_tab 一步焦点)
        cx.update_window(handle, |_, window, cx| {
            let app = app_entity.read(cx);
            let comp = app
                .console_surface
                .read(cx)
                .components
                .get(&id)
                .expect("组件在场");
            assert!(
                comp.read(cx).input_focus().is_focused(window),
                "拖选前焦点应在组件输入区"
            );
        })
        .expect("pre-drag focus");
        let first = locate(cx, "消息文本").expect("首条消息文本应已渲染");
        let last = locate(cx, "通知 notice").expect("通知文本应已渲染");
        let from = point(
            first.origin.x + px(2.),
            first.origin.y + first.size.height * 0.5,
        );
        let to = point(
            last.origin.x + last.size.width - px(2.),
            last.origin.y + last.size.height * 0.5,
        );
        let mods = gpui::gpui_kit::Modifiers::default();
        let focus_probe = |cx: &mut TestAppContext| {
            cx.update_window(handle, |_, window, cx| {
                let app = app_entity.read(cx);
                let comp = app
                    .console_surface
                    .read(cx)
                    .components
                    .get(&id)
                    .expect("组件在场");
                comp.read(cx).input_focus().is_focused(window)
            })
            .expect("focus probe")
        };
        // 拖选不抢焦点（spec: Selection does not steal keyboard focus ——
        // 判据即场景原文: focus remains ... as it was after any other press
        // in the pane area）：先记普通按下（无拖动）的焦点态, 拖选后对比。
        cx.update_window(handle, |_, window, cx| {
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
            let _ = window.dispatch_event(
                PlatformInput::MouseUp(MouseUpEvent {
                    button: MouseButton::Left,
                    position: from,
                    modifiers: mods,
                    click_count: 1,
                }),
                cx,
            );
        })
        .expect("plain press");
        cx.run_until_parked();
        let press_focus = focus_probe(cx);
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
            for k in [0.25f32, 0.5, 0.75, 1.0] {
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
        let drag_focus = focus_probe(cx);
        assert_eq!(
            drag_focus, press_focus,
            "拖选不得比普通按下多动焦点 (spec: does not steal keyboard focus)"
        );
        let _ = render_texts(handle, cx);

        let selected = cx
            .update_window(handle, |_, window, cx| {
                TextSelection::selected_text(window, cx)
            })
            .expect("read selection");
        assert!(
            !selected.trim().is_empty(),
            "跨条目拖选应建立选区, 得 {selected:?}"
        );
        // 越界拖钳位（spec: Dragging outside the grid clamps to the edge）：
        // 焦点端越出可选内容 → 选区止于最后可选位置（不产生越界垃圾文本）
        let beyond = point(
            last.origin.x + last.size.width + px(400.),
            last.origin.y + px(500.),
        );
        cx.update_window(handle, |_, window, cx| {
            let _ = window.dispatch_event(
                PlatformInput::MouseMove(MouseMoveEvent {
                    position: beyond,
                    pressed_button: Some(MouseButton::Left),
                    modifiers: mods,
                }),
                cx,
            );
            let _ = window.dispatch_event(
                PlatformInput::MouseUp(MouseUpEvent {
                    button: MouseButton::Left,
                    position: beyond,
                    modifiers: mods,
                    click_count: 1,
                }),
                cx,
            );
        })
        .expect("drag beyond");
        cx.run_until_parked();
        let clamped = cx
            .update_window(handle, |_, window, cx| {
                TextSelection::selected_text(window, cx)
            })
            .expect("read clamped");
        assert!(
            clamped.contains("通知 notice"),
            "越界拖应钳位到末条可选内容 (选区含最后一条), 得 {clamped:?}"
        );
        assert!(
            !clamped.contains('\u{0}') && clamped.len() <= selected.len() + 32,
            "钳位后不得产生越界垃圾, 得 {clamped:?}"
        );

        // secondary-c → 平台主修饰词 C（组件拦截层: TextSelection → 剪贴板）
        cx.simulate_keystrokes(handle, "secondary-c");
        cx.run_until_parked();
        let clip = cx
            .update(|cx| cx.read_from_clipboard())
            .and_then(|i| i.text())
            .unwrap_or_default();

        // 四类内容均入剪贴板（spec: selection spans output areas）
        // 四类可选中内容的选中面: 消息文本(用户/助手)、工具卡头行
        // (结果体默认折叠 —— 展开面选区由上游 add-output-area-selection
        // 自测覆盖)、`!bash` 条目、通知
        for needle in [
            "消息文本 hello",
            "回答 answer",
            "read_file",
            "bash output",
            "通知 notice",
        ] {
            assert!(
                clip.contains(needle),
                "剪贴板应含 {needle:?} (四类可选中内容), 实际: {clip:?}"
            );
        }
        // CJK 恰一次（spec: CJK characters appear once）
        assert_eq!(
            clip.matches('息').count(),
            1,
            "CJK 恰复制一次, 实际: {clip:?}"
        );
        // 行以换行拼接（spec: rows joined by a newline）
        assert!(clip.contains('\n'), "跨行选区应以换行拼接, 实际: {clip:?}");
        assert_ne!(clip, "MARKER", "标记被覆盖");
        // 复制不改选区（spec: SHALL NOT modify the selection）
        let after = cx
            .update_window(handle, |_, window, cx| {
                TextSelection::selected_text(window, cx)
            })
            .expect("read selection after copy");
        assert_eq!(after, selected, "复制不得改选区");
        let _ = fs::remove_dir_all(&root);
    }

    /// task 5.1 验证（spec: Cmd+C without selection leaves clipboard
    /// untouched）：无选区时平台主修饰词 C 不写剪贴板。
    #[gpui::gpui_kit::test]
    fn copy_without_selection_leaves_clipboard_untouched(cx: &mut TestAppContext) {
        use std::time::Duration;

        cx.update(gpui::gpui_kit::init);
        cx.executor().allow_parking();
        let (handle, app_entity) = open_app(cx, fresh_history_path(), None);
        app_entity.update(cx, |app, _cx| {
            inject_test_workspace(app, "copy-none");
        });
        let ws_path = cx.update(|cx| {
            app_entity
                .read(cx)
                .domains
                .workspace_of(None)
                .workspace
                .as_ref()
                .unwrap()
                .path
                .clone()
        });
        fs::create_dir_all(&ws_path).unwrap();
        let root = std::env::temp_dir().join(format!(
            "copy-none-root-{}-{}",
            std::process::id(),
            SystemTime::now()
                .duration_since(UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        fs::create_dir_all(&root).unwrap();
        let stub = write_selection_stub(&root);
        fs::write(root.join(".rpc_bin"), stub.to_str().unwrap()).unwrap();
        let (id, _) = test_sessions::create_session(cx, &app_entity, &root);
        let deadline = Instant::now() + Duration::from_secs(5);
        while cx.update(|cx| {
            app_entity
                .read(cx)
                .console_surface
                .read(cx)
                .components
                .len()
        }) < 1
        {
            cx.run_until_parked();
            cx.update(|cx| {
                app_entity.update(cx, |app, cx| {
                    app.poll_sessions(cx);
                })
            });
            assert!(Instant::now() < deadline, "组件未挂载 ({id:?})");
            std::thread::sleep(Duration::from_millis(20));
        }
        let _ = render_texts(handle, cx);

        cx.update(|cx| {
            cx.write_to_clipboard(gpui::gpui_kit::ClipboardItem::new_string(
                "PRE-EXISTING".to_string(),
            ))
        });
        cx.simulate_keystrokes(handle, "secondary-c");
        cx.run_until_parked();
        let clip = cx
            .update(|cx| cx.read_from_clipboard())
            .and_then(|i| i.text())
            .unwrap_or_default();
        assert_eq!(
            clip, "PRE-EXISTING",
            "无选区复制不得写剪贴板 (spec: leaves clipboard untouched)"
        );
        let _ = fs::remove_dir_all(&root);
    }

    /// 选区复制测试的公共装配（task 5.1 三测共用）：workspace + 四类内容
    /// stub + 创建挂载 + 恢复链落地。返回 (窗口, 实体, root)。
    fn setup_selection_session(
        cx: &mut TestAppContext,
        tag: &str,
    ) -> (
        gpui::gpui_kit::AnyWindowHandle,
        gpui::gpui_kit::Entity<TerminalApp>,
        PathBuf,
    ) {
        use std::time::Duration;
        cx.update(gpui::gpui_kit::init);
        cx.executor().allow_parking();
        let (handle, app_entity) = open_app(cx, fresh_history_path(), None);
        app_entity.update(cx, |app, _cx| {
            inject_test_workspace(app, tag);
        });
        let ws_path = cx.update(|cx| {
            app_entity
                .read(cx)
                .domains
                .workspace_of(None)
                .workspace
                .as_ref()
                .unwrap()
                .path
                .clone()
        });
        fs::create_dir_all(&ws_path).unwrap();
        let root = std::env::temp_dir().join(format!(
            "{tag}-root-{}-{}",
            std::process::id(),
            SystemTime::now()
                .duration_since(UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        fs::create_dir_all(&root).unwrap();
        let stub = write_selection_stub(&root);
        fs::write(root.join(".rpc_bin"), stub.to_str().unwrap()).unwrap();
        let (id, _) = test_sessions::create_session(cx, &app_entity, &root);
        let deadline = Instant::now() + Duration::from_secs(5);
        loop {
            cx.run_until_parked();
            cx.update(|cx| {
                app_entity.update(cx, |app, cx| {
                    app.poll_sessions(cx);
                })
            });
            cx.run_until_parked();
            let n = cx.update(|cx| {
                app_entity
                    .read(cx)
                    .console_surface
                    .read(cx)
                    .components
                    .get(&id)
                    .map(|c| c.read(cx).state().session().entries().len())
                    .unwrap_or(0)
            });
            if n >= 4 {
                break;
            }
            assert!(Instant::now() < deadline, "四类内容未恢复 (entries={n})");
            std::thread::sleep(Duration::from_millis(20));
        }
        let _ = render_texts(handle, cx);
        (handle, app_entity, root)
    }

    /// 拖选辅助（task 5.1）：从 a 到 b 的行内拖选（上游选区 spike 口径：
    /// hover → down → move×n → up）。坐标由调用方按文本 bounds 计算。
    /// `pub(crate)`: menu_tests 的焦点外移/notify 链两测试复用（D4）。
    pub(crate) fn drag_select(
        handle: gpui::gpui_kit::AnyWindowHandle,
        cx: &mut TestAppContext,
        from: gpui::gpui_kit::Point<gpui::gpui_kit::Pixels>,
        to: gpui::gpui_kit::Point<gpui::gpui_kit::Pixels>,
    ) {
        use gpui::gpui_kit::{
            MouseButton, MouseDownEvent, MouseMoveEvent, MouseUpEvent, PlatformInput, point,
        };
        let mods = gpui::gpui_kit::Modifiers::default();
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
            for k in [0.25f32, 0.5, 0.75, 1.0] {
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
    }

    /// task 5.1 验证（spec: Selection survives unrelated frame updates ——
    /// Unrelated output keeps the selection）：选区上方内容不变的新增输出
    /// （新 turn 追加在下方）不扰动选区。
    #[gpui::gpui_kit::test]
    fn unrelated_output_keeps_selection(cx: &mut TestAppContext) {
        use gpui::gpui_kit::base::TextSelection;
        use gpui::gpui_kit::{point, px};
        use std::time::Duration;

        let (handle, app_entity, root) = setup_selection_session(cx, "sel-keep");
        let _ = &app_entity;

        // turn1: 先起流式 turn 并等**整轮完成**（头段+尾段+message_end
        // 落地、控制台静止）。Windows rustc 假 pi 响应快，流式在途时拖选
        // 建立不了选区（sh 版启动慢从未踩中；实测头段在场即基线选区为空）
        // —— 选区只在静止态建立（copy_selected 同款）。焦点仍在输入区
        // （拖选会把焦点交回面板，故两轮输入都在拖选前/回焦后）。
        cx.update_window(handle, |_, window, cx| window.input("hi", cx))
            .expect("input");
        cx.run_until_parked();
        cx.simulate_keystrokes(handle, "enter");
        let turn1_deadline = Instant::now() + Duration::from_secs(5);
        loop {
            cx.run_until_parked();
            let texts = render_texts(handle, cx);
            if texts.join("\n").contains("流式 in-flight-tail") {
                break;
            }
            assert!(Instant::now() < turn1_deadline, "turn1 尾段未落地");
            std::thread::sleep(Duration::from_millis(20));
        }
        cx.run_until_parked(); // message_end 收尾帧

        // 选中末条基线消息（其下方只剩后续追加）。不选首条: turn1 完成
        // 后视图跟随下滚, 首条消息滚出可选区（实测其拖选建立不了选区、
        // 底部行可选）—— sh 版时序下首条一直可见, 从未踩中。
        let first = cx
            .update_window(handle, |_, window, _| {
                gpui::gpui_kit::base::test_support::texts(window)
                    .iter()
                    .find(|t| t.text().contains("通知 notice"))
                    .map(|t| t.bounds())
            })
            .expect("locate")
            .expect("末条基线消息应已渲染");
        let from = point(
            first.origin.x + px(2.),
            first.origin.y + first.size.height * 0.5,
        );
        let to = point(
            (first.origin.x + first.size.width - px(2.)).max(first.origin.x + px(30.)),
            first.origin.y + first.size.height * 0.5,
        );

        drag_select(handle, cx, from, to);

        let sel_before = cx
            .update_window(handle, |_, window, cx| {
                TextSelection::selected_text(window, cx)
            })
            .expect("read selection");
        assert!(
            sel_before.contains("通知 notice"),
            "基线选区应含末条消息, 得 {sel_before:?}"
        );

        // turn2 = 选区下方的未来无关输出。拖选把焦点交给了面板 —— 先回
        // 焦输入区（D10 挂载同款 input_focus），再输第二轮
        cx.update_window(handle, |_, window, cx| {
            let app = app_entity.read(cx);
            let comp = app
                .console_surface
                .read(cx)
                .components
                .values()
                .next()
                .expect("组件在场")
                .clone();
            comp.read(cx).input_focus().focus(window, cx);
        })
        .expect("回焦输入区");
        cx.update_window(handle, |_, window, cx| window.input("yo", cx))
            .expect("input2");
        cx.run_until_parked();
        cx.simulate_keystrokes(handle, "enter");

        // 等 turn2 输出落地：用 stub 的**轮次标记**（`-t2`）在渲染面判定，
        // 不用 session entries 计数。两个原因（实测）：
        // 1) stub 若每轮同文，"有没有新输出"根本无法区分；
        // 2) 上游对迟到收束会**复用末条 assistant 条目**写入流式内容
        //    （`ensure_assistant_entry`），所以条目数不随轮次增长 —— 旧
        //    口径 `entries.len() > e1` 永远不成立（曾在此超时）。
        let deadline = Instant::now() + Duration::from_secs(8);
        loop {
            cx.run_until_parked();
            if render_texts(handle, cx)
                .join("\n")
                .contains("流式 in-flight-tail-t2")
            {
                break;
            }
            assert!(Instant::now() < deadline, "turn2 追加输出未落地");
            std::thread::sleep(Duration::from_millis(50));
        }
        cx.run_until_parked(); // 收尾帧（改写真落定）

        let sel_after = cx
            .update_window(handle, |_, window, cx| {
                TextSelection::selected_text(window, cx)
            })
            .expect("read selection");
        assert_eq!(
            sel_after, sel_before,
            "选区下方的新增输出不得扰动选区 (spec: Unrelated output keeps the selection)"
        );
        let _ = fs::remove_dir_all(&root);
    }

    /// task 5.1 验证（spec: Selection cleared when its content changes ——
    /// Streaming output clears a displaced selection）：选区盖住的在途文本
    /// 被流式改写 → 选区清（不留错误内容上的陈旧高亮）。
    #[gpui::gpui_kit::test]
    fn streaming_output_clears_displaced_selection(cx: &mut TestAppContext) {
        use gpui::gpui_kit::base::TextSelection;
        use gpui::gpui_kit::{point, px};
        use std::time::Duration;

        let (handle, app_entity, root) = setup_selection_session(cx, "sel-clear");
        let _ = &app_entity;

        // 起在途 turn（消息先到, 尾段 1s 后到 —— 给选区窗口）
        cx.update_window(handle, |_, window, cx| window.input("hi", cx))
            .expect("input");
        cx.run_until_parked();
        cx.simulate_keystrokes(handle, "enter");
        let deadline = Instant::now() + Duration::from_secs(5);
        loop {
            cx.run_until_parked();
            let texts = render_texts(handle, cx);
            if texts.join("\n").contains("流式 in-flight") {
                break;
            }
            assert!(Instant::now() < deadline, "在途文本未渲染");
            std::thread::sleep(Duration::from_millis(20));
        }

        // 选中在途文本（改写目标）
        let inflight = cx
            .update_window(handle, |_, window, _| {
                gpui::gpui_kit::base::test_support::texts(window)
                    .iter()
                    .find(|t| t.text().contains("流式 in-flight"))
                    .map(|t| t.bounds())
            })
            .expect("locate")
            .expect("在途文本应已渲染");
        let from = point(
            inflight.origin.x + px(2.),
            inflight.origin.y + inflight.size.height * 0.5,
        );
        let to = point(
            (inflight.origin.x + inflight.size.width - px(2.)).max(inflight.origin.x + px(30.)),
            inflight.origin.y + inflight.size.height * 0.5,
        );
        drag_select(handle, cx, from, to);
        let sel = cx
            .update_window(handle, |_, window, cx| {
                TextSelection::selected_text(window, cx)
            })
            .expect("read selection");
        assert!(
            sel.contains("流式 in-flight"),
            "基线选区应盖住在途文本, 得 {sel:?}"
        );

        // 尾段到达 → 在途文本被改写（追加 -tail）→ 选区应清
        let deadline = Instant::now() + Duration::from_secs(5);
        loop {
            cx.run_until_parked();
            let texts = render_texts(handle, cx);
            if texts.join("\n").contains("流式 in-flight-tail") {
                break;
            }
            assert!(Instant::now() < deadline, "尾段未落地");
            std::thread::sleep(Duration::from_millis(50));
        }
        let after = cx
            .update_window(handle, |_, window, cx| {
                TextSelection::selected_text(window, cx)
            })
            .expect("read selection");
        assert!(
            !after.contains("流式 in-flight-tail") || after.trim().is_empty(),
            "改写后不得留错误内容上的陈旧选区 (spec: cleared or adjusted), 得 {after:?}"
        );
        let _ = fs::remove_dir_all(&root);
    }

    /// 起 app 并**显式指定启动 path** (3.1: 自动恢复退场后的入口)。
    /// `Some(path)` → `new_inner` 开窗即异步打开; `None` → 只装配不打开。
    fn open_app(
        cx: &mut TestAppContext,
        history: PathBuf,
        startup: Option<PathBuf>,
    ) -> (
        gpui::gpui_kit::AnyWindowHandle,
        gpui::gpui_kit::Entity<TerminalApp>,
    ) {
        open_app_with_prefs(
            cx,
            history,
            crate::host::theme_preference::default_path(),
            startup,
        )
    }

    /// 主题偏好注入缝 (add-theme-preference 2.2): 钉住态测试用 —
    /// 默认路径进程共享, 写纪律同 history (不碰默认路径做写入断言)。
    fn open_app_with_prefs(
        cx: &mut TestAppContext,
        history: PathBuf,
        theme_preference_path: PathBuf,
        startup: Option<PathBuf>,
    ) -> (
        gpui::gpui_kit::AnyWindowHandle,
        gpui::gpui_kit::Entity<TerminalApp>,
    ) {
        // settings 路径: 本 helper 的调用者都不写设置 → 进程私有 default 可读
        // (写入者必须注入自己的 temp — 见宿主半边写纪律)。
        let settings_path = crate::host::settings_file::default_path();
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
                    let startup = startup.clone();
                    let theme_preference_path = theme_preference_path.clone();
                    let settings_path = settings_path.clone();
                    cx.new(move |cx| {
                        TerminalApp::new_inner(
                            window,
                            cx,
                            history.clone(),
                            theme_preference_path.clone(),
                            settings_path.clone(),
                            startup,
                        )
                        .expect("new_inner 启动 (打开失败走 open_failure, 非 Err)")
                    })
                },
            )
            .expect("open test window")
        });
        (handle, app)
    }

    /// 等异步恢复落定（功能；输入；输出）。
    /// 功能: `begin_open` 的 probe 跑在真实后台线程 — `run_until_parked` 只
    ///   冲测试执行器不等它 — 限时轮询直到 pred 成立 (每轮冲执行器 + 真实时
    ///   让时给后台线程)。
    /// 输入: app — 被观的 app 实体; pred — 落定判据 (读 TerminalApp);
    ///   what — 超时诊断文案。
    /// 输出: pred 成立即返回; 5s 未落定 panic (带 what)。
    fn wait_startup_settled(
        cx: &mut TestAppContext,
        app: &gpui::gpui_kit::Entity<TerminalApp>,
        mut pred: impl FnMut(&TerminalApp) -> bool,
        what: &str,
    ) {
        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(5);
        loop {
            cx.run_until_parked();
            // task 2.8 (D23): 泵是唯一驱动者 —— 打开编排随拍推进,
            // 等待助手必须代泵 (与 wait_sol_settled 同款)。
            app.update(cx, |app, cx| {
                app.poll_sessions(cx);
            });
            if cx.update(|cx| pred(app.read(cx))) {
                // 补一拍: 状态可见 ⇒ 效果必已入队 (效果先于 publish),
                // 补拍排干后再返回 —— 壳半边 (历史/注册/弹框) 与断言同拍落定。
                app.update(cx, |app, cx| {
                    app.poll_sessions(cx);
                });
                return;
            }
            assert!(
                std::time::Instant::now() < deadline,
                "启动恢复未落定: {what}"
            );
            std::thread::sleep(std::time::Duration::from_millis(5));
        }
    }

    /// solution 操作落定轮询 (change solution-service 5.2): 回执经
    /// mailbox 泵拉取 (pull 模式) — 每轮冲执行器 + 驱动 poll_sessions +
    /// 真实让时给服务线程, 5s 未落定 panic (带 what)。
    fn wait_sol_settled(
        cx: &mut TestAppContext,
        app: &gpui::gpui_kit::Entity<TerminalApp>,
        mut pred: impl FnMut(&TerminalApp) -> bool,
        what: &str,
    ) {
        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(5);
        loop {
            cx.run_until_parked();
            app.update(cx, |app, cx| {
                app.poll_sessions(cx);
            });
            if cx.update(|cx| pred(app.read(cx))) {
                // 补一拍 (同 wait_startup_settled): 效果先于 state ⇒ 补拍
                // 排干壳半边, 断言与效果消费同拍。
                app.update(cx, |app, cx| {
                    app.poll_sessions(cx);
                });
                return;
            }
            assert!(
                std::time::Instant::now() < deadline,
                "solution 操作未落定: {what}"
            );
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

    /// 渲染一帧并收集全部文本 (空态/行存在性断言用)。
    pub(crate) fn render_texts(
        handle: gpui::gpui_kit::AnyWindowHandle,
        cx: &mut TestAppContext,
    ) -> Vec<String> {
        cx.update_window(handle, |_, window, cx| {
            window.render_frame(cx);
            gpui::gpui_kit::base::test_support::texts(window)
                .iter()
                .map(|t| t.text().to_string())
                .collect()
        })
        .expect("update window")
    }

    // change workspace-kameo-migration (D2): `stale_epoch_commit_is_discarded`
    // 随 `commit_open`/epoch 退役 —— 代际守卫迁 VM actor (`land_open`),
    // latest-wins 由 `two_begin_opens_settle_on_latest_workspace` 与域 crate
    // vm 测试 (陈旧结局不弹框不落树) 钉住。

    /// 4.2: 连续两次 begin_open → 最终状态 = 最后一次的目标 (旧 probe 被丢)。
    #[gpui::gpui_kit::test]
    fn two_begin_opens_settle_on_latest_workspace(cx: &mut TestAppContext) {
        let ws_old = temp_dir("begin-old");
        let ws_new = temp_dir("begin-new");
        let history = fresh_history_path();
        let (_handle, app_entity) = open_app(cx, history, None);
        app_entity.update(cx, |app, cx| {
            project_model::create_workspace_files(&ws_old).unwrap();
            project_model::create_workspace_files(&ws_new).unwrap();
            app.begin_open(ws_old.clone(), cx); // epoch 1
            app.begin_open(ws_new.clone(), cx); // epoch 2 — 立即覆盖
        });
        // task 2.8 (D23): 编排顺泵走 —— 等最后一次打开落定 (断言不变)
        wait_startup_settled(
            cx,
            &app_entity,
            |app| {
                app.domains.workspace_of(None).workspace.is_some()
                    || app.domains.workspace_of(None).open_failure.is_some()
            },
            "两次 begin_open 只允许最后一次落定",
        );
        cx.update(|cx| {
            let app = app_entity.read(cx);
            assert_eq!(
                app.domains
                    .workspace_of(None)
                    .workspace
                    .as_ref()
                    .unwrap()
                    .path,
                ws_new,
                "只允许最后一次打开生效"
            );
            // load_epoch 断言随 epoch 退役 (D2: 代际守卫在 VM actor 内)
            assert!(app.domains.workspace_of(None).open_failure.is_none());
        });
    }

    /// 主窗侧: 显式启动 path → 打开该工作区并载入其树。
    ///
    /// "从历史里挑最近的"已随自动恢复退场 — 那一半归 Launcher
    /// (`launcher::tests::history_entries_render_most_recent_first`);
    /// 本条只验交棒之后主窗侧的打开与装载 (launcher-startup 6.1)。
    #[gpui::gpui_kit::test]
    fn startup_opens_the_chosen_workspace(cx: &mut TestAppContext) {
        let ws = temp_dir("restore");
        let project_dir = ws.join("foo");
        fs::create_dir_all(&project_dir).unwrap();
        project_model::create_workspace_files(&ws).unwrap();
        fs::write(
            project_model::files::solutions_path(&ws),
            app_core::serde_json::json!([{"type": "simple", "path": project_dir}]).to_string(),
        )
        .unwrap();
        let history = fresh_history_path();

        let (_handle, app_entity) = open_app(cx, history, Some(ws.clone()));
        // probe 在真实后台线程 — 限时轮询等落定 (run_until_parked 不等它)
        wait_startup_settled(
            cx,
            &app_entity,
            |app| app.domains.workspace_of(None).workspace.is_some(),
            "打开交棒的 path",
        );
        cx.update(|cx| {
            let app = app_entity.read(cx);
            assert!(
                app.domains.workspace_of(None).open_failure.is_none(),
                "合法工作区不报错"
            );
            let __snap = app.domains.workspace_of(None);
            let ws_view = __snap.workspace.as_ref().expect("应打开交棒的 path");
            assert_eq!(ws_view.path, ws);
            let tree = app.domains.tree_view(None).expect("镜像在场");
            assert_eq!(tree.tree().projects.len(), 1);
            assert_eq!(tree.tree().projects[0].name, "foo");
            assert_eq!(tree.tree().projects[0].root, project_dir);
        });
    }

    /// 3.1: 坏 marker → open_failure 记录 (正式构建: 同点 dialog+exit)。
    /// (启动期的 marker 预检已前移到 Launcher — 本条验的是主窗侧
    ///  `probe_open` 的权威探测, 即 Launcher 交棒后的竞态路径)
    #[gpui::gpui_kit::test]
    fn startup_corrupt_marker_records_open_failure(cx: &mut TestAppContext) {
        let ws = temp_dir("corrupt-marker");
        fs::write(ws.join(project_model::files::MARKER_FILE), "{ nope").unwrap();
        let history = fresh_history_path();
        let mut h = History::default();
        h.push(ws.clone());
        h.save_at(&history).unwrap();

        let (_handle, app_entity) = open_app(cx, history, Some(ws));
        // 恢复 probe 在真实后台线程 — 限时轮询等失败落定 (单次冲执行器会
        // 在 probe 未跑完时误判 "未记录")
        wait_startup_settled(
            cx,
            &app_entity,
            |app| app.domains.workspace_of(None).open_failure.is_some(),
            "坏 marker 记录失败",
        );
        cx.update(|cx| {
            let app = app_entity.read(cx);
            let msg = app
                .domains
                .workspace_of(None)
                .open_failure
                .clone()
                .expect("坏 marker 必须记录失败");
            assert!(msg.contains("parse"), "错误点名解析失败: {msg}");
            assert!(
                app.domains.workspace_of(None).workspace.is_none(),
                "失败不得打开工作区"
            );
        });
    }

    /// 3.2: 交棒后目录失效 → 记 open_failure 走 fatal, 而非静默回空态。
    /// (design D3: `Empty` 并入 `Failure` — Launcher 已预检过, 主窗再失效
    ///  只可能是竞态; `open_failure` 即错误框+退出路径的测试观测面)
    #[gpui::gpui_kit::test]
    fn startup_missing_target_is_fatal_not_empty_state(cx: &mut TestAppContext) {
        let ghost = std::env::temp_dir().join(format!("sw-ghost-{}", std::process::id()));
        let _ = fs::remove_dir_all(&ghost);
        let history = fresh_history_path();
        let mut h = History::default();
        h.push(ghost.clone());
        h.save_at(&history).unwrap();

        let (_handle, app_entity) = open_app(cx, history, Some(ghost));
        wait_startup_settled(
            cx,
            &app_entity,
            |app| app.domains.workspace_of(None).open_failure.is_some(),
            "交棒后目录失效应记 open_failure (fatal), 而非静默回空态",
        );
        cx.update(|cx| {
            let app = app_entity.read(cx);
            assert!(
                app.domains.workspace_of(None).workspace.is_none(),
                "失效路径不得打开工作区"
            );
            assert!(
                app.domains
                    .workspace_of(None)
                    .open_failure
                    .as_ref()
                    .is_some_and(|m| m.contains("does not exist")),
                "错误点名目录不存在: {:?}",
                app.domains.workspace_of(None).open_failure
            );
        });
    }

    /// 3.3 core: 确认创建后 (两文件落盘) → 打开为空工作区。
    /// (确认对话框本身是 rfd 胶水, 无头不触碰; 创建文件契约见
    ///  project_model::files 测试)
    #[gpui::gpui_kit::test]
    fn confirmed_creation_then_open_lands_workspace(cx: &mut TestAppContext) {
        let ws = temp_dir("create-open");
        project_model::create_workspace_files(&ws).unwrap();
        assert!(ws.join(project_model::files::MARKER_FILE).exists());
        assert!(ws.join(project_model::files::SOLUTIONS_FILE).exists());

        let history = fresh_history_path();
        let (_handle, app_entity) = open_app(cx, history, None);
        app_entity.update(cx, |app, cx| {
            app.begin_open(ws.clone(), cx);
        });
        // task 2.8 (D23): 编排顺泵走 —— 等待助手代泵, 断言原样
        wait_startup_settled(
            cx,
            &app_entity,
            |app| {
                app.domains.workspace_of(None).workspace.is_some()
                    || app.domains.workspace_of(None).open_failure.is_some()
            },
            "begin_open 落定",
        );
        let back = cx.update(|cx| {
            let app = app_entity.read(cx);
            assert!(app.domains.workspace_of(None).open_failure.is_none());
            let __snap = app.domains.workspace_of(None);
            let ws_view = __snap.workspace.as_ref().expect("创建后应打开");
            assert_eq!(ws_view.path, ws);
            assert!(
                app.domains
                    .tree_view(None,)
                    .is_none_or(|t| t.tree().projects.is_empty()),
                "空 solutions = 零 project"
            );
            // 打开即写历史 (下次启动直开)
            History::load_at(&app.history_path)
        });
        assert_eq!(back.most_recent(), Some(ws.as_path()));
    }

    /// 5.2: create ask 合并 — 成功支进镜像 + 注册; 写失败支落 notice +
    /// **内存变更保留** (spec: in-memory state keeps the change — 服务侧
    /// 保留, 镜像照发; workspace-management: Save failure shown in UI)。
    #[gpui::gpui_kit::test]
    fn add_solution_merges_and_surfaces_write_failure(cx: &mut TestAppContext) {
        let history = fresh_history_path();
        let (_handle, app_entity) = open_app(cx, history, None);
        let ws = temp_dir("sol-merge");
        fs::create_dir_all(&ws).unwrap();
        project_model::create_workspace_files(&ws).unwrap();
        let p1 = ws.join("one");
        fs::create_dir_all(&p1).unwrap();
        let p2 = ws.join("two");
        fs::create_dir_all(&p2).unwrap();
        app_entity.update(cx, |app, cx| app.begin_open(ws.clone(), cx));
        wait_sol_settled(
            cx,
            &app_entity,
            |app| app.domains.workspace_of(None).workspace.is_some(),
            "打开落定",
        );

        // 成功支: create p1 → 镜像 1 项, 无红条无 notice
        app_entity.update(cx, |app, cx| {
            app.request_create_solution_at(p1.clone(), true, true, cx)
        });
        wait_sol_settled(
            cx,
            &app_entity,
            |app| {
                app.domains
                    .tree_view(None)
                    .is_some_and(|t| t.tree().projects.len() == 1)
            },
            "create p1 落定",
        );
        cx.update(|cx| {
            let app = app_entity.read(cx);
            let t = app.domains.tree_view(None).unwrap();
            assert_eq!(t.tree().projects[0].root, p1);
            assert!(
                app.domains.workspace_of(None).save_error.is_none(),
                "成功写入无红条"
            );
            assert!(
                crate::view::test_kit::queued_notice(app).is_none(),
                "成功无通知框"
            );
        });

        // 写失败支: 把 solutions 文件换成同名目录 → 服务落盘必败。
        // (design D5 后落盘目标由服务绑定, 改 view 侧 `workspace.path`
        //  已不再影响写入位置 — 只能从绑定的目标下手)
        break_persist(&ws);
        app_entity.update(cx, |app, cx| {
            app.request_create_solution_at(p2.clone(), true, true, cx);
        });
        wait_sol_settled(
            cx,
            &app_entity,
            |app| crate::view::test_kit::queued_notice(app).is_some(),
            "写失败通知框",
        );
        cx.update(|cx| {
            let app = app_entity.read(cx);
            let n = crate::view::test_kit::notice_text(app, cx).unwrap();
            assert!(!n.is_empty(), "失败产生通知框: {n}");
            // 路由按 action_id (design D7) — 落签即证明, 不再匹配文案
            assert!(
                app.domains.workspace_of(None).sol_config_error.is_some(),
                "失败按 action_id 路由到表单签"
            );
            // 内存变更保留 (spec): 镜像仍含 p2
            let t = app.domains.tree_view(None).unwrap();
            assert_eq!(t.tree().projects.len(), 2, "写失败仍进内存 (spec)");
            assert!(t.tree().projects.iter().any(|p| p.root == p2));
        });
    }

    /// change solution-create-flags 2.2: 提交缝透传 flag — 创建时指定
    /// register=false → 树快照里该 solution 的 item 值为 false (design D1)。
    #[gpui::gpui_kit::test]
    fn create_seam_passes_register_flag(cx: &mut TestAppContext) {
        let history = fresh_history_path();
        let (_handle, app_entity) = open_app(cx, history, None);
        let ws = temp_dir("sol-flags");
        fs::create_dir_all(&ws).unwrap();
        project_model::create_workspace_files(&ws).unwrap();
        let p1 = ws.join("noreg");
        fs::create_dir_all(&p1).unwrap();
        app_entity.update(cx, |app, cx| app.begin_open(ws.clone(), cx));
        wait_sol_settled(
            cx,
            &app_entity,
            |app| app.domains.workspace_of(None).workspace.is_some(),
            "打开落定",
        );

        // 创建时指定 register=false, git 未动 (true)
        app_entity.update(cx, |app, cx| {
            app.request_create_solution_at(p1.clone(), false, true, cx)
        });
        wait_sol_settled(
            cx,
            &app_entity,
            |app| {
                app.domains
                    .tree_view(None)
                    .is_some_and(|t| !t.solutions.is_empty())
            },
            "create 落定",
        );
        cx.update(|cx| {
            let app = app_entity.read(cx);
            let t = app.domains.tree_view(None).unwrap();
            match &t.solutions[0] {
                workspace_subsystem::SolutionItem::Simple {
                    register_to_asset_manager,
                    git_enabled,
                    ..
                } => {
                    assert!(!*register_to_asset_manager, "register=false 原样进快照");
                    assert!(*git_enabled, "git 未指定 → enabled");
                }
            }
        });
    }

    /// change solution-config-panel 4.1: configure 缝 — 一次 invoke 携带
    /// 两面值, 持久化项两个新值都落地且无 OpError 回执; 拒绝 → notice
    /// 点名「配置 solution」(design D8: 走既有 notice 链路)。
    #[gpui::gpui_kit::test]
    fn configure_seam_saves_both_flags_and_names_rejection(cx: &mut TestAppContext) {
        let history = fresh_history_path();
        let (_handle, app_entity) = open_app(cx, history, None);
        let ws = temp_dir("sol-cfg");
        fs::create_dir_all(&ws).unwrap();
        project_model::create_workspace_files(&ws).unwrap();
        let p1 = ws.join("proj");
        fs::create_dir_all(&p1).unwrap();
        app_entity.update(cx, |app, cx| app.begin_open(ws.clone(), cx));
        wait_sol_settled(
            cx,
            &app_entity,
            |app| app.domains.workspace_of(None).workspace.is_some(),
            "打开落定",
        );

        // 双 true 创建 → 基线
        app_entity.update(cx, |app, cx| {
            app.request_create_solution_at(p1.clone(), true, true, cx)
        });
        wait_sol_settled(
            cx,
            &app_entity,
            |app| {
                app.domains
                    .tree_view(None)
                    .is_some_and(|t| !t.solutions.is_empty())
            },
            "create 落定",
        );

        // 两面值一次落地 (spec: One request sets both flags) — 无 notice =
        // 无 OpError 回执
        let node = crate::app::sol_node_id(&p1);
        app_entity.update(cx, |app, cx| {
            app.request_configure_solution_at(node.clone(), false, false, cx)
        });
        wait_sol_settled(
            cx,
            &app_entity,
            |app| {
                app.domains.tree_view(None).is_some_and(|t| {
                    t.solutions
                        .iter()
                        .any(|i| !i.register_to_asset_manager() && !i.git_enabled())
                })
            },
            "configure 双 flag 落定",
        );
        cx.update(|cx| {
            let app = app_entity.read(cx);
            assert!(
                crate::view::test_kit::queued_notice(app).is_none(),
                "成功无 OpError 回执"
            );
            let on_disk = project_model::files::solutions_path(&ws);
            let text = fs::read_to_string(on_disk).unwrap();
            let items: app_core::serde_json::Value = app_core::serde_json::from_str(&text).unwrap();
            let first = &items[0];
            assert_eq!(
                first["register_to_asset_manager"], false,
                "持久化项 register=false: {text}"
            );
            assert_eq!(first["git_enabled"], false, "持久化项 git=false: {text}");
        });

        // 拒绝支: 不存在的节点 → notice 点名「配置 solution」(design D8)
        app_entity.update(cx, |app, cx| {
            app.request_configure_solution_at(
                crate::app::sol_node_id(&ws.join("gone")),
                true,
                true,
                cx,
            )
        });
        wait_sol_settled(
            cx,
            &app_entity,
            |app| crate::view::test_kit::queued_notice(app).is_some(),
            "拒绝通知框",
        );
        cx.update(|cx| {
            let app = app_entity.read(cx);
            let n = crate::view::test_kit::notice_text(app, cx).unwrap();
            assert!(n.contains("配置 solution"), "通知框点名配置操作: {n}");
        });
    }

    /// 右键某行 → 点其中指定 label 的菜单项（app 级手势, 菜单内容取自快照
    /// 声明）。change `agent-launch-trust-menu` 用例共用。
    fn click_menu_item(
        handle: gpui::gpui_kit::AnyWindowHandle,
        row_id: String,
        label: &str,
        cx: &mut TestAppContext,
    ) {
        use gpui::gpui_kit::Role;
        use gpui::gpui_kit::test::{TestQueryExt, TestWindowExt};

        cx.update_window(handle, |_, window, cx| {
            window.render_frame(cx);
            window.right_click(row_id.clone(), cx)
        })
        .expect("right click row");
        cx.run_until_parked();
        cx.update_window(handle, |_, window, cx| window.render_frame(cx))
            .expect("render menu");
        let item = cx
            .update_window(handle, |_, window, _| {
                window
                    .find_all_by_role(Role::MenuItem)
                    .iter()
                    .find(|i| i.label() == Some(label))
                    .and_then(|i| i.path().last().cloned())
            })
            .expect("menu items")
            .unwrap_or_else(|| panic!("菜单缺 {label:?}"));
        cx.update_window(handle, |_, window, cx| {
            let mut menu = window.within("popup-menu");
            menu.click(item, cx);
        })
        .expect("click menu item");
        cx.run_until_parked();
    }

    /// 右键某行 → 读菜单 label 集（菜单项必须与服务声明一一对应）。
    fn menu_labels(
        handle: gpui::gpui_kit::AnyWindowHandle,
        row_id: String,
        cx: &mut TestAppContext,
    ) -> Vec<String> {
        use gpui::gpui_kit::Role;
        use gpui::gpui_kit::test::{TestQueryExt, TestWindowExt};

        cx.update_window(handle, |_, window, cx| {
            window.render_frame(cx);
            window.right_click(row_id.clone(), cx)
        })
        .expect("right click row");
        cx.run_until_parked();
        cx.update_window(handle, |_, window, cx| {
            window.render_frame(cx);
            window
                .find_all_by_role(Role::MenuItem)
                .iter()
                .filter_map(|i| i.label().map(str::to_string))
                .collect::<Vec<_>>()
        })
        .expect("menu labels")
    }

    /// change `add-agent-templates` D4: project/worktree 只留单会话入口
    /// (`+ agent`)；真实手势 activate → 打开模板选择框 → 确认 Default 建会话。
    #[gpui::gpui_kit::test]
    fn project_row_menu_entry_opens_template_picker_and_creates_session(cx: &mut TestAppContext) {
        use agent_subsystem::contract::TemplateId;
        use gpui::gpui_kit::Role;
        use gpui::gpui_kit::test::{TestQueryExt, TestWindowExt};
        use workspace_subsystem::contract::project_actions;

        let (handle, app_entity) = open_app(cx, fresh_history_path(), None);
        let root = PathBuf::from(
            app_entity.update(cx, |app, _cx| inject_test_workspace(app, "menu-template")),
        );
        let root_str = root.to_string_lossy().into_owned();
        let proj = root.file_name().unwrap().to_string_lossy().into_owned();
        app_entity.update(cx, |app, _cx| {
            let mut snap = app.domains.tree_view(None).unwrap().clone();
            let mut hierarchy = snap.hierarchy.to_vec();
            let mut projects = hierarchy[0].projects.to_vec();
            projects[0].actions = project_actions(&[]);
            hierarchy[0].projects = projects.into();
            snap.hierarchy = hierarchy.into();
            app.domains.set_tree_view_for_test(snap);
        });
        cx.run_until_parked();

        let row = format!("project-name-{root_str}");
        // 菜单只有单入口，无 retired trust 入口
        let labels = menu_labels(handle, row.clone(), cx);
        assert!(
            labels.contains(&"+ agent".to_string()),
            "单入口在场: {labels:?}"
        );
        assert!(
            !labels.iter().any(|l| l.contains("trust")),
            "trust 入口已退役: {labels:?}"
        );

        // 激活单入口 → 模板选择框（尚未建会话）
        let activate_entry = |cx: &mut TestAppContext, label: &str| {
            cx.update_window(handle, |_, window, cx| window.right_click(row.clone(), cx))
                .expect("right click project row");
            cx.run_until_parked();
            cx.update_window(handle, |_, window, cx| window.render_frame(cx))
                .expect("render menu");
            let item = cx
                .update_window(handle, |_, window, _| {
                    window
                        .find_all_by_role(Role::MenuItem)
                        .iter()
                        .find(|i| i.label() == Some(label))
                        .and_then(|i| i.path().last().cloned())
                })
                .expect("menu items")
                .unwrap_or_else(|| panic!("project 行菜单缺 {label:?}"));
            cx.update_window(handle, |_, window, cx| {
                let mut menu = window.within("popup-menu");
                menu.click(item, cx);
            })
            .expect("click menu item");
            cx.run_until_parked();
        };
        activate_entry(cx, "+ agent");

        // 等选择框效果入队，确认前零会话
        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(5);
        loop {
            cx.run_until_parked();
            app_entity.update(cx, |app, cx| {
                app.poll_sessions(cx);
            });
            if test_sessions::confirm_template_picker(cx, &app_entity, TemplateId::DEFAULT) {
                break;
            }
            assert!(std::time::Instant::now() < deadline, "模板选择框未出现");
            std::thread::sleep(std::time::Duration::from_millis(5));
        }
        wait_sol_settled(
            cx,
            &app_entity,
            |a| {
                a.domains
                    .sessions_view()
                    .is_some_and(|v| v.sessions.len() == 1)
            },
            "确认 Default 后建会话",
        );
        assert_eq!(
            test_sessions::launch_recipes_of(&root),
            vec![agent_subsystem::template::default_template().recipe()],
            "Default 模板配方抵达工厂"
        );
        assert!(
            cx.update(|cx| app_entity
                .read(cx)
                .domains
                .sessions_view()
                .and_then(|v| v.active)
                .is_some()),
            "新建会话即 active"
        );
        assert_eq!(
            cx.update(|cx| {
                app_entity.read(cx).domains.sessions_view().map(|v| {
                    v.sessions
                        .iter()
                        .map(|s| s.name.clone())
                        .collect::<Vec<_>>()
                })
            }),
            Some(vec![format!("{proj}/pi-1")]),
        );
    }

    /// change `add-agent-templates`: 自定义模板经服务保存后可被模板选择框
    /// 选中建会话（配方原样抵达工厂）。
    #[gpui::gpui_kit::test]
    fn create_path_records_chosen_template_recipe(cx: &mut TestAppContext) {
        use agent_subsystem::contract::{TemplateDraft, TemplateId, TemplateKind, ToolSwitches};

        let (_handle, app_entity) = open_app(cx, fresh_history_path(), None);
        let ws = PathBuf::from(
            app_entity.update(cx, |app, _cx| inject_test_workspace(app, "launch-recipe")),
        );
        fs::create_dir_all(&ws).unwrap();
        let root = temp_dir("launch-recipe-root");
        fs::create_dir_all(&root).unwrap();

        // 绑定工作区并保存自定义模板（服务唯一写者）
        assert!(app_entity.update(cx, |app, _| app.domains.sessions.bind_workspace(ws.clone())));
        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(3);
        let mut tools = ToolSwitches::default();
        tools.read = true;
        assert!(
            app_entity.update(cx, |app, _| app.domains.sessions.save_template(
                TemplateDraft::new("Reader", TemplateKind::Explorer, "be brief", tools, false)
            ))
        );
        loop {
            cx.run_until_parked();
            app_entity.update(cx, |app, cx| {
                app.poll_sessions(cx);
            });
            let ready = app_entity.read_with(cx, |app, _| {
                app.domains
                    .sessions
                    .snapshot()
                    .templates
                    .as_ref()
                    .is_some_and(|s| s.templates.iter().any(|t| t.name == "Reader"))
            });
            if ready {
                break;
            }
            assert!(
                std::time::Instant::now() < deadline,
                "模板快照未镜像自定义模板"
            );
            std::thread::sleep(std::time::Duration::from_millis(5));
        }
        let custom_id = app_entity.read_with(cx, |app, _| {
            app.domains
                .sessions
                .snapshot()
                .templates
                .as_ref()
                .unwrap()
                .templates
                .iter()
                .find(|t| t.name == "Reader")
                .unwrap()
                .id
        });
        assert_ne!(custom_id, TemplateId::DEFAULT);

        let (_id1, _) = test_sessions::create_session_with_template(
            cx,
            &app_entity,
            &root,
            TemplateId::DEFAULT,
        );
        let (_id2, _) =
            test_sessions::create_session_with_template(cx, &app_entity, &root, custom_id);
        let recipes = test_sessions::launch_recipes_of(&root);
        assert_eq!(recipes.len(), 2);
        assert_eq!(
            recipes[0],
            agent_subsystem::template::default_template().recipe()
        );
        assert!(!recipes[1].trusted, "自定义模板 trust=false");
        assert_eq!(recipes[1].system_prompt, "be brief");
        assert_eq!(recipes[1].tools.allowlist(), vec!["read"]);
        let _ = fs::remove_dir_all(&ws);
    }

    /// 3.2: 路由键 = action_id — **改 label 文案不影响行内错误落签**。
    /// (design D7: 之前靠对 notice 文案做子串匹配来路由 — 文案一改错误
    ///  就静默漏掉; 现按 action_id)
    #[gpui::gpui_kit::test]
    fn inline_error_routing_ignores_label_wording(cx: &mut TestAppContext) {
        let history = fresh_history_path();
        let (handle, app_entity) = open_app(cx, history, None);
        cx.run_until_parked();

        // 开表单签 (走真实入口)
        cx.update_window(handle, |_, window, cx| {
            app_entity.update(cx, |app, cx| app.open_solution_config_tab(None, window, cx));
        })
        .expect("open solution config tab");
        cx.run_until_parked();

        // 用一个与 "添加 solution" 毫无共同子串的 label 提交; 无工作区 →
        // 服务回 "no workspace bound" 失败
        let path = std::env::temp_dir().join(format!("lbl-fail-{}", std::process::id()));
        app_entity.update(cx, |app, _cx| {
            // change workspace-kameo-migration (D3): 动作经 VM 命令 (VM 内
            // ask 服务, 嵌入式回执) —— label 只进文案的语义不变。
            let ok = app.domains.workspace.op(
                workspace_subsystem::ActionInvoke {
                    node: None,
                    action_id: SOL_ACTION_CREATE.to_string(),
                    args: Some(app_core::vocab::payload::Payload::new(SolCreateReq {
                        name: path
                            .file_name()
                            .map(|s| s.to_string_lossy().into_owned())
                            .unwrap_or_default(),
                        paths: vec![path],
                        register_to_asset_manager: None,
                        git_enabled: None,
                    })),
                },
                "ZZZ-unrelated-wording".to_string(),
            );
            assert!(ok, "op 命令受理");
            app.domains.workspace.form_start();
        });
        wait_sol_settled(
            cx,
            &app_entity,
            |a| a.domains.workspace_of(None).sol_config_error.is_some(),
            "行内错误按 action_id 落签",
        );
        cx.update(|cx| {
            let app = app_entity.read(cx);
            let err = app
                .domains
                .workspace_of(None)
                .sol_config_error
                .clone()
                .expect("行内错误应落签");
            assert!(
                err.contains("ZZZ-unrelated-wording"),
                "文案原样显示 (label 只管显示): {err}"
            );
            assert!(
                app.tab_open(
                    crate::vm::tabs::TabKind::SolutionForm,
                    crate::view::solution_config::SOLUTION_CONFIG_TAB_KEY,
                    cx
                ),
                "失败时签保留 (spec: the tab stays)"
            );
            assert!(
                !app.domains.workspace_of(None).sol_config_inflight,
                "回执已消费"
            );
        });
    }

    /// 3.2: 路由键 = action_id — **改 label 文案不影响表单签自关**。
    #[gpui::gpui_kit::test]
    fn tab_auto_close_ignores_label_wording(cx: &mut TestAppContext) {
        let history = fresh_history_path();
        let (handle, app_entity) = open_app(cx, history, None);
        let ws = temp_dir("lbl-close");
        fs::create_dir_all(&ws).unwrap();
        project_model::create_workspace_files(&ws).unwrap();
        app_entity.update(cx, |app, cx| app.begin_open(ws.clone(), cx));
        wait_sol_settled(
            cx,
            &app_entity,
            |a| a.domains.workspace_of(None).workspace.is_some(),
            "工作区打开",
        );

        cx.update_window(handle, |_, window, cx| {
            app_entity.update(cx, |app, cx| app.open_solution_config_tab(None, window, cx));
        })
        .expect("open solution config tab");
        cx.run_until_parked();

        let target = ws.join("newproj");
        fs::create_dir_all(&target).unwrap();
        app_entity.update(cx, |app, _cx| {
            // change workspace-kameo-migration (D3): 动作经 VM 命令 (VM 内
            // ask 服务, 嵌入式回执) —— label 只进文案的语义不变。
            let ok = app.domains.workspace.op(
                workspace_subsystem::ActionInvoke {
                    node: None,
                    action_id: SOL_ACTION_CREATE.to_string(),
                    args: Some(app_core::vocab::payload::Payload::new(SolCreateReq {
                        name: (target)
                            .file_name()
                            .map(|s| s.to_string_lossy().into_owned())
                            .unwrap_or_default(),
                        paths: vec![target],
                        register_to_asset_manager: None,
                        git_enabled: None,
                    })),
                },
                "ZZZ-unrelated-wording".to_string(),
            );
            assert!(ok, "op 命令受理");
            app.domains.workspace.form_start();
        });
        // 驱动缝适配 (D12): `inflight` 改异步命令后是**瞬态**（成功回执
        // 可能在首查前就清位）—— 直接钉终态: 签自关 (poll 的
        // inflight && success → form_ok + close 链路), 断言语义不变。
        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(5);
        loop {
            cx.run_until_parked();
            app_entity.update(cx, |app, cx| {
                app.poll_sessions(cx);
            });
            let closed = cx.update(|cx| {
                let app = app_entity.read(cx);
                !app.tab_open(
                    crate::vm::tabs::TabKind::SolutionForm,
                    crate::view::solution_config::SOLUTION_CONFIG_TAB_KEY,
                    cx,
                )
            });
            if closed {
                break;
            }
            assert!(
                std::time::Instant::now() < deadline,
                "label 文案不同, 表单签仍自关 (路由按 action_id)"
            );
            std::thread::sleep(std::time::Duration::from_millis(5));
        }
        let _ = fs::remove_dir_all(&ws);
    }

    /// change workspace-kameo-migration (design D10): metrics 按域计数
    /// 补 workspace 一对 —— 一拍泵后采样面含 `workspace` 键 (投递失败/
    /// ask 超时归因到域, debug 第六行按域展开自动携带)。
    #[gpui::gpui_kit::test]
    fn metrics_samples_workspace_actor_counts(cx: &mut TestAppContext) {
        let (_handle, app_entity) = open_app(cx, fresh_history_path(), None);
        // change retire-router-vml 4.2: actor 计数采样迁 threads section
        // 可见时路径 —— 本钉直喂采样口 (驱动缝适配, 断言零改写)。
        app_entity.update(cx, |app, cx| {
            let c = app.domains.workspace.counters();
            app.domains
                .sample_actor(Some(cx), "workspace", c.failed_sends, c.ask_timeouts);
        });
        let vm = cx.update(|cx| {
            let app = app_entity.read(cx);
            app.domains.metrics_of(None).actor_counts.clone()
        });
        assert!(
            vm.contains_key("workspace"),
            "workspace 对入按域采样: {:?}",
            vm.keys().collect::<Vec<_>>()
        );
    }

    /// 5.1+5.4: agent 按 project root 分组 (含工作区外项目) + 状态栏显示
    /// project root 路径 (spec: Console status bar content)。
    #[gpui::gpui_kit::test]
    fn agents_group_under_project_roots_and_status_bar_shows_root(cx: &mut TestAppContext) {
        let history = fresh_history_path();
        let (handle, app_entity) = open_app(cx, history, None);
        let external = temp_dir("external-project"); // 工作区外的 project
        let ws_path = app_entity.update(cx, |app, _cx| {
            inject_test_workspace(app, "grouping"); // project root1 = ws 目录
            let ws_path = app
                .domains
                .workspace_of(None)
                .workspace
                .as_ref()
                .unwrap()
                .path
                .clone();
            // 工作区外 project 经镜像追加 (5.4: 视图读镜像)。
            // tree() 从 hierarchy 派生 → 追加即塞一个 solution 节点
            // (spec: Root outside the workspace is accepted — 外部目录本
            //  就是一个合法 solution 的 project)。
            let mut snap = app.domains.tree_view(None).unwrap().clone();
            let mut hierarchy = snap.hierarchy.to_vec();
            hierarchy.push(workspace_subsystem::SolutionNode {
                item: workspace_subsystem::SolutionItem::Simple {
                    name: (external.clone())
                        .file_name()
                        .map(|s| s.to_string_lossy().into_owned())
                        .unwrap_or_default(),
                    paths: vec![external.clone()],
                    register_to_asset_manager: true,
                    git_enabled: false,
                },
                projects: std::sync::Arc::from(vec![workspace_subsystem::ProjectNode {
                    desc: workspace_subsystem::ProjectDesc {
                        name: "external-project".into(),
                        root: external.clone(),
                        is_git: false,
                    },
                    worktrees: std::sync::Arc::from([]),
                    actions: std::sync::Arc::from([]),
                }]),
                actions: std::sync::Arc::from([]),
            });
            snap.hierarchy = hierarchy.into();
            app.domains.set_tree_view_for_test(snap);
            ws_path
        });
        // 两个会话归两个 project 根 (cwd 分组) — 注入服务投影镜像
        let ids = test_sessions::inject_view(
            cx,
            &app_entity,
            vec![
                (
                    ws_path,
                    "recorder".into(),
                    agent_subsystem::contract::SessionStatus::Running,
                ),
                (
                    external.clone(),
                    "recorder".into(),
                    agent_subsystem::contract::SessionStatus::Running,
                ),
            ],
            None,
        );
        let (a_ws, a_ext) = (ids[0], ids[1]);
        app_entity.update(cx, |app, cx| {
            // 状态栏外部 root: 投影已置 active (服务新建即 active,
            // create_session 自举已 sync_terminal_view — 无需直写)
            app.workspace_overview.update(cx, |_, cx| cx.notify());
        });
        cx.run_until_parked();

        // id 类锚点走 try_find (texts() 只收录 test_text 文本)
        let (has_ws_agent, has_ext_agent) = cx
            .update_window(handle, |_, window, _cx| {
                (
                    window.try_find(format!("agent-name-{a_ws}")).is_some(),
                    window.try_find(format!("agent-name-{a_ext}")).is_some(),
                )
            })
            .expect("update window");
        assert!(has_ws_agent, "ws 根下的 agent 行应渲染");
        assert!(
            has_ext_agent,
            "工作区外 project 的 agent 行也应渲染 (cwd 分组)"
        );
        let texts = render_texts(handle, cx);
        let external_str = external.to_string_lossy().into_owned();
        assert!(
            texts
                .iter()
                .any(|t| t.contains(&external_str) && t.contains("/pi-1")),
            "状态栏应显示 project root 绝对路径 + `<project>/pi-1` 名, 实际: {texts:?}"
        );
    }

    /// 5.2: 点 project 行只切折叠 — active 会话与 active tab 均不变
    /// (spec: Click project row does not switch main pane / collapse toggle)。
    #[gpui::gpui_kit::test]
    fn project_row_click_keeps_active_session_and_tab(cx: &mut TestAppContext) {
        let history = fresh_history_path();
        let (handle, app_entity) = open_app(cx, history, None);
        app_entity.update(cx, |app, _cx| {
            inject_test_workspace(app, "row-keep");
        });
        let ws_path = cx.update(|cx| {
            app_entity
                .read(cx)
                .domains
                .workspace_of(None)
                .workspace
                .as_ref()
                .unwrap()
                .path
                .clone()
        });
        let ids = test_sessions::inject_view(
            cx,
            &app_entity,
            vec![(
                ws_path,
                "recorder".into(),
                agent_subsystem::contract::SessionStatus::Running,
            )],
            Some(0),
        );
        let agent_id = ids[0];
        app_entity.update(cx, |app, cx| {
            app.workspace_overview.update(cx, |_, cx| cx.notify());
        });
        cx.run_until_parked();
        render_texts(handle, cx); // 首帧让行进观测注册表

        let (active_before, tab_before) = app_entity.update(cx, |app, _cx| {
            let area = app.dock_area.read(_cx);
            (
                app.active_session(_cx),
                crate::view::center::active_center_panel_id(area),
            )
        });
        let row_id = cx.update(|cx| {
            let app = app_entity.read(cx);
            format!(
                "project-name-{}",
                app.domains
                    .workspace_of(None)
                    .workspace
                    .as_ref()
                    .unwrap()
                    .path
                    .display()
            )
        });
        cx.update_window(handle, |_, window, cx| window.click(row_id, cx))
            .expect("update window");
        cx.run_until_parked();

        let (active_after, tab_after) = app_entity.update(cx, |app, _cx| {
            let area = app.dock_area.read(_cx);
            (
                app.active_session(_cx),
                crate::view::center::active_center_panel_id(area),
            )
        });
        assert_eq!(active_after, Some(agent_id), "active 会话不变");
        assert_eq!(active_after, active_before);
        assert_eq!(tab_after, tab_before, "active tab 不变");
        let collapsed = app_entity.update(cx, |app, _| {
            let snap = app.domains.workspace_of(None);
            let ws = snap.workspace.as_ref().unwrap();
            ws.collapsed_projects.contains(&ws.path)
        });
        assert!(collapsed, "折叠态应被切换");
    }

    /// 取中心槽的 (签列表, 活动下标) — 断言"没切 tab"用。
    fn center_tabs(
        cx: &mut TestAppContext,
        app: &gpui::gpui_kit::Entity<TerminalApp>,
    ) -> (Vec<gpui::gpui_kit::base::dock::PanelId>, usize) {
        cx.update(|cx| {
            let app = app.read(cx);
            let area = app.dock_area.read(cx);
            let tree = area
                .layout(gpui::gpui_kit::component::dock::DockPlacement::Center)
                .expect("center 槽在场");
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

    /// 取元素 id 列表 (文档序) 与 test_text 列表。
    fn ids_and_texts(
        handle: gpui::gpui_kit::AnyWindowHandle,
        cx: &mut TestAppContext,
    ) -> (Vec<String>, Vec<String>) {
        use gpui::gpui_kit::test::TestQueryExt;
        cx.update_window(handle, |_, window, cx| {
            window.render_frame(cx);
            let ids = window
                .elements()
                .iter()
                .filter_map(|e| e.path().last().map(|id| id.to_string()))
                .collect::<Vec<_>>();
            let texts = gpui::gpui_kit::base::test_support::texts(window)
                .iter()
                .map(|t| t.text().to_string())
                .collect::<Vec<_>>();
            (ids, texts)
        })
        .expect("update window")
    }

    /// 2.5: 表单提交经 `ActionInvoke` → solution 行出现;
    /// `create_is_noop` 前置检行为不变 (重复提交零变化)。
    #[gpui::gpui_kit::test]
    fn form_submit_creates_a_solution_row_via_action_invoke(cx: &mut TestAppContext) {
        let history = fresh_history_path();
        let (handle, app_entity) = open_app(cx, history, None);

        let ws = temp_dir("form-create");
        fs::create_dir_all(&ws).unwrap();
        project_model::create_workspace_files(&ws).unwrap();
        let target = ws.join("newproj");
        fs::create_dir_all(&target).unwrap();

        app_entity.update(cx, |app, cx| app.begin_open(ws.clone(), cx));
        wait_sol_settled(
            cx,
            &app_entity,
            |a| a.domains.workspace_of(None).workspace.is_some(),
            "工作区打开",
        );

        // 提交 — 走 request_create_solution → `ActionInvoke` 单点 (design D6)
        app_entity.update(cx, |app, cx| {
            app.request_create_solution_at(target.clone(), true, true, cx)
        });
        wait_sol_settled(
            cx,
            &app_entity,
            |a| {
                a.domains
                    .tree_view(None)
                    .is_some_and(|t| t.hierarchy.len() == 1)
            },
            "create 落定",
        );

        let texts = render_texts(handle, cx);
        assert!(
            texts.iter().any(|t| t.contains("· simple")),
            "提交后 solution 行出现, 实际: {texts:?}"
        );

        // create_is_noop 前置检 (design D6: view 与 Server 同一 ValidChecker)
        app_entity.update(cx, |app, cx| {
            app.request_create_solution_at(target.clone(), true, true, cx)
        });
        cx.run_until_parked();
        cx.update(|cx| {
            let t = app_entity
                .read(cx)
                .domains
                .tree_view(None)
                .expect("镜像在场");
            assert_eq!(t.hierarchy.len(), 1, "重复提交零变化 (create_is_noop)");
            assert_eq!(t.tree().projects.len(), 1, "无重复 project");
        });
        let _ = fs::remove_dir_all(&ws);
    }

    /// 4.4: 空态条件 = **零 solution** (project-model delta) —
    /// 零 solution 渲染 add-solution 入口, 有 solution 后消失。
    #[gpui::gpui_kit::test]
    fn add_solution_entry_disappears_once_a_solution_exists(cx: &mut TestAppContext) {
        let history = fresh_history_path();
        let (handle, app_entity) = open_app(cx, history, None);

        // workspace 已开但镜像里零 solution → 入口在场
        app_entity.update(cx, |app, _cx| {
            app.domains
                .workspace
                .set_workspace_for_test(Some(Workspace::new(
                    std::env::temp_dir().join(format!("add-sol-empty-{}", std::process::id())),
                )));
        });
        cx.run_until_parked();
        let texts = render_texts(handle, cx);
        assert!(
            texts.iter().any(|t| t.contains("+ add solution")),
            "零 solution 应渲染 add-solution 入口, 实际: {texts:?}"
        );

        // 镜像出现一个 solution → 入口消失
        app_entity.update(cx, |app, _cx| inject_test_workspace(app, "add-sol-has"));
        cx.run_until_parked();
        let texts = render_texts(handle, cx);
        assert!(
            !texts.iter().any(|t| t.contains("+ add solution")),
            "有 solution 后入口消失, 实际: {texts:?}"
        );
    }

    /// 4.1: solution 行渲染 (change solution-overview D2) —
    /// 位于其 project 之上、id 带 `solution://` 命名空间前缀、与 project
    /// 行 id 不相等 (v1 两者 path 相同, 裸路径会撞)。
    #[gpui::gpui_kit::test]
    fn solution_row_renders_above_its_project_with_namespaced_id(cx: &mut TestAppContext) {
        let history = fresh_history_path();
        let (handle, app_entity) = open_app(cx, history, None);
        let full = app_entity.update(cx, |app, _cx| {
            inject_test_workspace(app, "sol-row") // ws 目录即 project root
        });
        cx.run_until_parked();
        let proj_prefix = format!("project-name-{full}");

        // 用内层 `*-name-*` 观测锚点 (外层 row div 无 test_support, 且
        // 点击/观测都走内层 — 冒泡是本仓既定模式)
        let (ids, texts) = ids_and_texts(handle, cx);
        let sol_pos = ids
            .iter()
            .position(|i| i.starts_with("solution-name-solution://"))
            .unwrap_or_else(|| panic!("solution 行应渲染, 实际 id: {ids:?}"));
        let proj_pos = ids
            .iter()
            .position(|i| i.starts_with(proj_prefix.as_str()))
            .unwrap_or_else(|| panic!("project 行应渲染, 实际 id: {ids:?}"));

        assert!(
            sol_pos < proj_pos,
            "solution 行在其 project 之上 (文档序), ids: {ids:?}"
        );
        let sol_id = &ids[sol_pos];
        let proj_id = &ids[proj_pos];
        assert!(
            sol_id.contains("solution://"),
            "solution 行 id 带命名空间前缀: {sol_id}"
        );
        assert_ne!(sol_id, proj_id, "两行 id 不相等 (D2: v1 path 相同)");

        assert!(
            texts.iter().any(|t| t.contains("· simple")),
            "label 带类型标记 (与同名 project 行的唯一区分), 实际: {texts:?}"
        );
    }

    /// 4.3: 右键 Solution 行 → 菜单**来自服务声明的 actions** (同步、零往返)
    /// → 点击发 `ActionInvoke` → 服务处理 (交树收缩)。
    /// 扩展 (change solution-git-worktree): project 行右键 → 恒声明三项
    /// 菜单, 点「拉取」→ `project://` 节点 id 派发 → 非 git 项目被服务端
    /// 门拒 → notice 点名动作; 零声明 → 无菜单。
    /// (specs/node-actions: Menu is built from the snapshot;
    ///  spec: Solution row context menu offers declared actions)
    #[gpui::gpui_kit::test]
    fn solution_row_context_menu_dispatches_declared_actions(cx: &mut TestAppContext) {
        use gpui::gpui_kit::Role;
        use gpui::gpui_kit::test::{TestQueryExt, TestWindowExt};

        let history = fresh_history_path();
        let (handle, app_entity) = open_app(cx, history, None);

        // 真实打开: 服务侧载入一个 register=true 的 simple solution
        let ws = temp_dir("sol-menu");
        fs::create_dir_all(&ws).unwrap();
        project_model::create_workspace_files(&ws).unwrap();
        let proj = ws.join("proj");
        fs::create_dir_all(&proj).unwrap();
        // serde_json 构造而非手拼: Windows 路径含 `\` 是非法 JSON 转义,
        // 手拼会让 load 在 Parse 就炸 (本机实测)。
        let items =
            app_core::serde_json::json!([{"type": "simple", "path": proj.display().to_string()}]);
        fs::write(project_model::files::solutions_path(&ws), items.to_string()).unwrap();
        app_entity.update(cx, |app, cx| app.begin_open(ws.clone(), cx));
        wait_sol_settled(
            cx,
            &app_entity,
            |a| a.domains.workspace_of(None).workspace.is_some(),
            "工作区打开",
        );
        cx.run_until_parked();

        // 期望 label 从**镜像的服务声明**取 — 不是视图自己的文案表
        let expected: Vec<String> = cx.update(|cx| {
            app_entity
                .read(cx)
                .domains
                .tree_view(None)
                .expect("镜像在场")
                .hierarchy[0]
                .actions
                .iter()
                .map(|a| a.label.clone())
                .collect::<Vec<_>>()
        });
        assert!(!expected.is_empty(), "服务应声明至少一个动作");

        let sol_id = format!("solution-name-{}", crate::app::sol_node_id(&proj));
        let tabs_before = center_tabs(cx, &app_entity);

        // 左键 = 纯折叠, 不打开任何签 (D2)
        cx.update_window(handle, |_, window, cx| window.click(sol_id.clone(), cx))
            .expect("left click solution row");
        cx.run_until_parked();
        assert_eq!(
            center_tabs(cx, &app_entity),
            tabs_before,
            "左键不打开任何签"
        );
        // 再点展开, 以免折叠影响右键命中
        cx.update_window(handle, |_, window, cx| window.click(sol_id.clone(), cx))
            .expect("left click again");
        cx.run_until_parked();

        // 右键 → 菜单
        cx.update_window(handle, |_, window, cx| window.right_click(sol_id, cx))
            .expect("right click solution row");
        cx.run_until_parked();
        cx.update_window(handle, |_, window, cx| window.render_frame(cx))
            .expect("render");

        let labels = cx
            .update_window(handle, |_, window, _| {
                window
                    .find_all_by_role(Role::MenuItem)
                    .iter()
                    .filter_map(|i| i.label().map(str::to_string))
                    .collect::<Vec<_>>()
            })
            .expect("menu items");
        assert_eq!(
            labels, expected,
            "菜单项与服务声明的 label 一致 (label 归服务, design D3)"
        );

        // 点唯一项「配置…」(view-executed, change solution-config-panel 5.1)
        // → 开该 solution 的 edit 签 (dedup key = 节点 id), **零 invoke**
        // (交树不变 = 服务未收到任何写消息)。
        let sol_node = crate::app::sol_node_id(&proj);
        let item_id = cx
            .update_window(handle, |_, window, _| {
                window.find_all_by_role(Role::MenuItem)[0]
                    .path()
                    .last()
                    .expect("菜单项路径")
                    .clone()
            })
            .expect("menu item id");
        cx.update_window(handle, |_, window, cx| {
            let mut menu = window.within("popup-menu");
            menu.click(item_id, cx);
        })
        .expect("click menu item");
        cx.run_until_parked();
        // edit 签在场 (key = 节点 id 逐字, D2 两个命名空间)
        assert!(
            cx.update(|cx| {
                app_entity
                    .read(cx)
                    .tab_open(crate::vm::tabs::TabKind::SolutionForm, &sol_node, cx)
            }),
            "配置… → 该 solution 的 edit 签开"
        );
        // 零 invoke: 交树不变 (register 仍 true → project 仍在交树)
        cx.run_until_parked();
        assert!(
            cx.update(|cx| {
                app_entity
                    .read(cx)
                    .domains
                    .tree_view(None)
                    .expect("镜像在场")
                    .handoff()
                    .projects
                    .len()
                    == 1
            }),
            "view-executed 点击零 invoke (交树不变)"
        );
        // project 行右键 → 菜单来自服务声明 (node-actions: Menu is built
        // from the snapshot; 恒声明 拉取/推送/创建 worktree, design D5)。
        // label 从镜像取 (label 归服务), 只钉声明项数不钉文案。
        let proj_expected: Vec<String> = cx.update(|cx| {
            app_entity
                .read(cx)
                .domains
                .tree_view(None)
                .expect("镜像在场")
                .hierarchy[0]
                .projects[0]
                .actions
                .iter()
                .map(|a| a.label.clone())
                .collect::<Vec<_>>()
        });
        // change `add-agent-templates` D4: 三个 git 动作 + 会话单入口；
        // change `add-node-path-actions`: 尾部再带两个路径动作。
        assert_eq!(
            proj_expected.len(),
            6,
            "project 节点恒声明三项 git + 单个会话入口 + 两个路径动作"
        );
        let proj_row = format!("project-name-{}", proj.display());
        cx.update_window(handle, |_, window, cx| {
            window.right_click(proj_row.clone(), cx)
        })
        .expect("right click project row");
        cx.run_until_parked();
        cx.update_window(handle, |_, window, cx| window.render_frame(cx))
            .expect("render");
        let on_project = cx
            .update_window(handle, |_, window, _| {
                window
                    .find_all_by_role(Role::MenuItem)
                    .iter()
                    .filter_map(|i| i.label().map(str::to_string))
                    .collect::<Vec<_>>()
            })
            .expect("menu items on project row");
        assert_eq!(
            on_project, proj_expected,
            "project 行菜单项与服务声明一致 (label 归服务, design D3)"
        );

        // 点首项 (拉取) → invoke 带 `project://` 节点 id → 非 git 项目被
        // 服务端门拒 → reply 配对出**点名动作**的 notice (node-actions:
        // Failed action names itself)。若节点 id 少前缀 → 服务端 reject →
        // 路由错误只出笼统文案, 正好被本断言抦下。
        crate::view::test_kit::dismiss_notices(cx, &app_entity);
        let pull_item = cx
            .update_window(handle, |_, window, _| {
                window.find_all_by_role(Role::MenuItem)[0]
                    .path()
                    .last()
                    .expect("菜单项路径")
                    .clone()
            })
            .expect("pull menu item id");
        cx.update_window(handle, |_, window, cx| {
            let mut menu = window.within("popup-menu");
            menu.click(pull_item, cx);
        })
        .expect("click pull menu item");
        wait_sol_settled(
            cx,
            &app_entity,
            |a| crate::view::test_kit::queued_notice(a).is_some(),
            "拉取被服务端拒 → 通知框",
        );
        let notice = cx
            .update(|cx| crate::view::test_kit::notice_text(app_entity.read(cx), cx))
            .unwrap();
        assert!(
            notice.contains(&format!("{}失败", proj_expected[0])),
            "通知框点名首项动作 (label 取自声明): {notice}"
        );

        // 零声明 → 无菜单 (node-actions: A node with no declared actions
        // has no menu) —— 注入 actions 为空的 project 快照; **必须重渲染**
        // (菜单构建器在 render 期捕获 actions, 旧构建器还带着三项)。
        app_entity.update(cx, |app, cx| {
            let mut snap = app.domains.tree_view(None).expect("镜像在场").clone();
            let mut hierarchy = snap.hierarchy.to_vec();
            let mut projects = hierarchy[0].projects.to_vec();
            projects[0].actions = std::sync::Arc::from([]);
            hierarchy[0].projects = projects.into();
            snap.hierarchy = hierarchy.into();
            app.domains.set_tree_view_for_test(snap);
            app.workspace_overview.update(cx, |_, cx| cx.notify());
        });
        cx.run_until_parked();
        cx.update_window(handle, |_, window, cx| window.render_frame(cx))
            .expect("render after inject");
        cx.update_window(handle, |_, window, cx| window.right_click(proj_row, cx))
            .expect("right click project row (zero actions)");
        cx.run_until_parked();
        cx.update_window(handle, |_, window, cx| window.render_frame(cx))
            .expect("render");
        let on_empty = cx
            .update_window(handle, |_, window, _| {
                window.find_all_by_role(Role::MenuItem).len()
            })
            .expect("menu items on zero-action project row");
        assert_eq!(on_empty, 0, "零声明动作的 project 行右键无菜单");

        let _ = fs::remove_dir_all(&ws);
    }

    /// 6.2 冒烟的自动化半场（(b) 方案, OQ2 表单未就绪）：右键 git
    /// project →「创建 worktree」→ 视图经契约构造**默认名**
    /// `<project>-<毫秒>` → 服务端真建出目录。project 名带空格 →
    /// 默认名必须折成 `my-proj-<毫秒>` 才能过 git（按 basename 自建
    /// 分支, 名字非法 git 直接 fatal）。顺带覆盖 Windows 真机 git.exe
    /// PATH 解析（git setup 与 worktree add 都经 `crate::git` 出口）。
    #[gpui::gpui_kit::test]
    fn create_worktree_menu_builds_default_name(cx: &mut TestAppContext) {
        use gpui::gpui_kit::Role;
        use gpui::gpui_kit::test::{TestQueryExt, TestWindowExt};

        let history = fresh_history_path();
        let (handle, app_entity) = open_app(cx, history, None);

        // 真 git 项目（worktree add 需要 HEAD 可解析 → 至少一个 commit）；
        // project 名带空格, 专门钉默认名的分支名消毒。
        let ws = temp_dir("wt-create");
        project_model::create_workspace_files(&ws).unwrap();
        let proj = ws.join("my proj");
        fs::create_dir_all(&proj).unwrap();
        let git = |args: &[&str]| {
            block_on_git(workspace_subsystem::git::run_ok_async(args, &proj))
                .unwrap_or_else(|e| panic!("git {args:?}: {e}"))
        };
        git(&["init", "-q"]);
        git(&["config", "user.email", "t@t"]);
        git(&["config", "user.name", "t"]);
        fs::write(proj.join("f.txt"), "v1").unwrap();
        git(&["add", "f.txt"]);
        git(&["commit", "-q", "-m", "init"]);
        let items =
            app_core::serde_json::json!([{"type": "simple", "path": proj.display().to_string()}]);
        fs::write(project_model::files::solutions_path(&ws), items.to_string()).unwrap();

        app_entity.update(cx, |app, cx| app.begin_open(ws.clone(), cx));
        wait_sol_settled(
            cx,
            &app_entity,
            |a| a.domains.workspace_of(None).workspace.is_some(),
            "工作区打开",
        );
        cx.run_until_parked();

        // 菜单项 label 从**镜像的服务声明**取 (label 归服务)
        let create_label = cx.update(|cx| {
            app_entity
                .read(cx)
                .domains
                .tree_view(None)
                .expect("镜像在场")
                .hierarchy[0]
                .projects[0]
                .actions
                .iter()
                .find(|a| a.id == workspace_subsystem::ACTION_CREATE_WORKTREE)
                .expect("create 动作已声明")
                .label
                .clone()
        });

        let proj_row = format!("project-name-{}", proj.display());
        cx.update_window(handle, |_, window, cx| window.right_click(proj_row, cx))
            .expect("right click project row");
        cx.run_until_parked();
        cx.update_window(handle, |_, window, cx| window.render_frame(cx))
            .expect("render");
        let item_id = cx
            .update_window(handle, |_, window, _| {
                let items = window.find_all_by_role(Role::MenuItem);
                let idx = items
                    .iter()
                    .position(|i| i.label() == Some(create_label.as_str()))
                    .expect("创建 worktree 菜单项在场");
                items[idx].path().last().expect("菜单项路径").clone()
            })
            .expect("create menu item id");
        cx.update_window(handle, |_, window, cx| {
            let mut menu = window.within("popup-menu");
            menu.click(item_id, cx);
        })
        .expect("click create worktree menu item");

        // 服务端真建目录 → 等落盘; 名字 = <消毒后 project>-<毫秒>
        let wt_parent = ws.join(".balabala.worktrees");
        wait_sol_settled(
            cx,
            &app_entity,
            |_| {
                wt_parent
                    .read_dir()
                    .map(|mut d| d.next().is_some())
                    .unwrap_or(false)
            },
            "worktree 目录出现",
        );
        let entries: Vec<_> = wt_parent
            .read_dir()
            .unwrap()
            .filter_map(|e| e.ok())
            .collect();
        assert_eq!(entries.len(), 1, "恰一个 worktree 目录");
        let dir_name = entries[0].file_name().to_string_lossy().into_owned();
        assert!(
            dir_name.starts_with("my-proj-"),
            "空格 project 段已消毒: {dir_name}"
        );
        let ts = dir_name.trim_start_matches("my-proj-");
        assert!(
            !ts.is_empty() && ts.chars().all(|c| c.is_ascii_digit()),
            "毫秒时间戳段: {dir_name}"
        );

        // 快照第三层指向新建目录 (TreeChanged/回执已消费)
        wait_sol_settled(
            cx,
            &app_entity,
            |a| {
                a.domains.tree_view(None).is_some_and(|t| {
                    t.hierarchy[0].projects[0]
                        .worktrees
                        .iter()
                        .any(|w| w.path.ends_with(&dir_name))
                })
            },
            "快照列出新建 worktree",
        );

        let _ = fs::remove_dir_all(&ws);
    }

    /// solution-git-sync 4.1: project 行子菜单 —— children 非空渲染
    /// submenu, 子项点击 invoke(node=child.node, 父 action id)。用
    /// equal-heads 拒绝（无副作用）反证: notice 含 "无可同步" ⇒ node =
    /// worktree 裸路径（错路径会是 no such worktree）, 动作文案 ⇒
    /// action_id = project.sync_from_worktree。
    #[gpui::gpui_kit::test]
    fn project_row_sync_submenu_invokes_child(cx: &mut TestAppContext) {
        use gpui::gpui_kit::Role;
        use gpui::gpui_kit::test::{TestQueryExt, TestWindowExt};

        let history = fresh_history_path();
        let (handle, app_entity) = open_app(cx, history, None);

        let ws = temp_dir("wt-submenu");
        project_model::create_workspace_files(&ws).unwrap();
        let proj = ws.join("sub proj");
        fs::create_dir_all(&proj).unwrap();
        let git = |args: &[&str]| {
            block_on_git(workspace_subsystem::git::run_ok_async(args, &proj))
                .unwrap_or_else(|e| panic!("git {args:?}: {e}"))
        };
        git(&["init", "-q"]);
        git(&["config", "user.email", "t@t"]);
        git(&["config", "user.name", "t"]);
        fs::write(proj.join("f.txt"), "v1").unwrap();
        git(&["add", "f.txt"]);
        git(&["commit", "-q", "-m", "init"]);
        // 应用外注册 worktree（同 commit → equal heads, 子项点击必被门4
        // 拒为 no-op, 全程零副作用）
        let wt_parent = ws.join(".balabala.worktrees");
        fs::create_dir_all(&wt_parent).unwrap();
        block_on_git(workspace_subsystem::git::worktree::add_async(
            &proj, &wt_parent, "feat",
        ))
        .expect("worktree 注册");

        let items =
            app_core::serde_json::json!([{"type": "simple", "path": proj.display().to_string()}]);
        fs::write(project_model::files::solutions_path(&ws), items.to_string()).unwrap();

        app_entity.update(cx, |app, cx| app.begin_open(ws.clone(), cx));
        wait_sol_settled(
            cx,
            &app_entity,
            |a| a.domains.workspace_of(None).workspace.is_some(),
            "工作区打开",
        );
        cx.run_until_parked();

        // 服务声明到达视图: sync 父描述符带 1 个 child（label = 行显示名）
        let (sync_label, child_label, child_node) = cx.update(|cx| {
            let snap = app_entity
                .read(cx)
                .domains
                .tree_view(None)
                .expect("镜像在场");
            let desc = snap.hierarchy[0].projects[0]
                .actions
                .iter()
                .find(|a| a.id == workspace_subsystem::ACTION_SYNC_PROJECT_FROM_WORKTREE)
                .expect("sync 父描述符已声明");
            assert_eq!(desc.children.len(), 1, "每 worktree 一条 child");
            (
                desc.label.clone(),
                desc.children[0].label.clone(),
                desc.children[0].node.clone(),
            )
        });
        assert_eq!(child_label, "feat", "child label = 行显示名（分支）");
        assert!(
            child_node.ends_with("feat"),
            "child node = worktree 裸路径: {child_node}"
        );

        // 右键 → 父项在场 → 点击展开 → 子项在场 → 点击子项
        let proj_row = format!("project-name-{}", proj.display());
        cx.update_window(handle, |_, window, cx| window.right_click(proj_row, cx))
            .expect("right click project row");
        cx.run_until_parked();
        cx.update_window(handle, |_, window, cx| window.render_frame(cx))
            .expect("render");
        let parent_id = cx
            .update_window(handle, |_, window, _| {
                let items = window.find_all_by_role(Role::MenuItem);
                let idx = items
                    .iter()
                    .position(|i| i.label() == Some(sync_label.as_str()))
                    .expect("从 worktree 同步父项在场");
                items[idx].path().last().expect("父项路径").clone()
            })
            .expect("parent item id");
        cx.update_window(handle, |_, window, cx| {
            window.within("popup-menu").click(parent_id, cx);
        })
        .expect("click submenu parent");
        cx.run_until_parked();
        cx.update_window(handle, |_, window, cx| window.render_frame(cx))
            .expect("render");

        let child_id = cx
            .update_window(handle, |_, window, _| {
                let items = window.find_all_by_role(Role::MenuItem);
                let idx = items
                    .iter()
                    .position(|i| i.label() == Some(child_label.as_str()))
                    .expect("子项应在展开的子菜单里");
                items[idx].path().last().expect("子项路径").clone()
            })
            .expect("child item id");
        cx.update_window(handle, |_, window, cx| {
            window.within("submenu").click(child_id, cx);
        })
        .expect("click submenu child");
        cx.run_until_parked();

        // 子项点击 → invoke(node=wt 裸路径) → equal-heads 拒（零副作用）
        wait_sol_settled(
            cx,
            &app_entity,
            |a| {
                crate::view::test_kit::queued_notice(a).is_some_and(|s| {
                    s.contains("无可同步")
                        && (s.contains("project.sync_from_worktree") || s.contains(&sync_label))
                })
            },
            "子项 invoke 的 equal 拒绝通知框",
        );
        let _ = fs::remove_dir_all(&ws);
    }

    /// solution-git-sync 4.2: 行徽标 —— git 结果喂入后涉及行变色、未涉及
    /// 行保持未知、TreeChanged 刷新不丢; create 成功 → 新行即绿。
    #[gpui::gpui_kit::test]
    fn repo_badge_follows_git_outcomes(cx: &mut TestAppContext) {
        use gpui::gpui_kit::test::TestWindowExt;

        fn git_proj(ws: &std::path::Path, name: &str) -> std::path::PathBuf {
            let root = ws.join(name);
            fs::create_dir_all(&root).unwrap();
            let g = |args: &[&str]| {
                block_on_git(workspace_subsystem::git::run_ok_async(args, &root))
                    .unwrap_or_else(|e| panic!("git {args:?}: {e}"))
            };
            g(&["init", "-q"]);
            g(&["config", "user.email", "t@t"]);
            g(&["config", "user.name", "t"]);
            fs::write(root.join("f.txt"), "v1").unwrap();
            g(&["add", "f.txt"]);
            g(&["commit", "-q", "-m", "init"]);
            root
        }

        let history = fresh_history_path();
        let (handle, app_entity) = open_app(cx, history, None);

        let ws = temp_dir("repo-badge");
        project_model::create_workspace_files(&ws).unwrap();
        let a = git_proj(&ws, "proj-a");
        let b = git_proj(&ws, "proj-b");
        let wt_parent = ws.join(".balabala.worktrees");
        fs::create_dir_all(&wt_parent).unwrap();
        block_on_git(workspace_subsystem::git::worktree::add_async(
            &a, &wt_parent, "feat",
        ))
        .expect("wt 注册");
        // 归一到 canonical: 树里 worktree 行的路径来自 git 枚举 (realpath,
        // macOS 上 temp_dir 的 /var 是 /private/var 的 symlink) — 不归一则
        // 键对不上行, Linux CI 无 symlink 所以一直绿 (存量 macOS 测试 bug)。
        let wt = fs::canonicalize(wt_parent.join("feat")).expect("wt 路径归一");
        let items = app_core::serde_json::json!([
            {"type": "simple", "path": a.display().to_string()},
            {"type": "simple", "path": b.display().to_string()}
        ]);
        fs::write(project_model::files::solutions_path(&ws), items.to_string()).unwrap();

        app_entity.update(cx, |app, cx| app.begin_open(ws.clone(), cx));
        wait_sol_settled(
            cx,
            &app_entity,
            |a| a.domains.workspace_of(None).workspace.is_some(),
            "工作区打开",
        );
        cx.run_until_parked();

        let key = |p: &std::path::Path| {
            workspace_subsystem::contract::badge_key(&p.display().to_string())
        };
        let (a_key, b_key, wt_key) = (key(&a), key(&b), key(&wt));

        // 初始: 三行皆 unknown, 无 clean
        cx.update_window(handle, |_, window, cx| {
            window.render_frame(cx);
            assert!(
                window
                    .try_find(format!("repo-badge-{a_key}-unknown"))
                    .is_some(),
                "A 初始 unknown"
            );
            assert!(
                window
                    .try_find(format!("repo-badge-{b_key}-unknown"))
                    .is_some(),
                "B 初始 unknown"
            );
            assert!(
                window
                    .try_find(format!("repo-badge-{wt_key}-unknown"))
                    .is_some(),
                "wt 初始 unknown"
            );
        })
        .expect("初始徽标");

        // 喂事件: D2 sync equal 拒 → statuses [A Clean, wt Clean]（B 未涉及）
        let wt_node = wt.display().to_string();
        app_entity.update(cx, |app, cx| {
            app.invoke_solution_action(
                &wt_node,
                workspace_subsystem::ACTION_SYNC_PROJECT_FROM_WORKTREE,
                "从 worktree 同步",
                None,
                cx,
            );
        });
        wait_sol_settled(
            cx,
            &app_entity,
            |a| crate::view::test_kit::queued_notice(a).is_some_and(|s| s.contains("无可同步")),
            "equal 拒通知框",
        );
        cx.run_until_parked();

        // 涉及行 → clean; B 保持 unknown
        cx.update_window(handle, |_, window, cx| {
            window.render_frame(cx);
            assert!(
                window
                    .try_find(format!("repo-badge-{a_key}-clean"))
                    .is_some(),
                "A → clean"
            );
            assert!(
                window
                    .try_find(format!("repo-badge-{a_key}-unknown"))
                    .is_none(),
                "A 不再 unknown"
            );
            assert!(
                window
                    .try_find(format!("repo-badge-{wt_key}-clean"))
                    .is_some(),
                "wt → clean"
            );
            assert!(
                window
                    .try_find(format!("repo-badge-{b_key}-unknown"))
                    .is_some(),
                "B 未涉及 → 保持 unknown"
            );
            assert!(
                window
                    .try_find(format!("repo-badge-{b_key}-clean"))
                    .is_none(),
                "B 不得凭空变色"
            );
        })
        .expect("喂入后徽标");

        // 刷新不丢 + create 成功 → 新行即绿: 在 B 上 create worktree
        app_entity.update(cx, |app, cx| {
            app.invoke_solution_action(
                &workspace_subsystem::project_node_id(&b),
                workspace_subsystem::ACTION_CREATE_WORKTREE,
                "创建 worktree",
                None,
                cx,
            );
        });
        wait_sol_settled(
            cx,
            &app_entity,
            |a| {
                a.domains.tree_view(None).is_some_and(|t| {
                    t.hierarchy
                        .iter()
                        .flat_map(|s| s.projects.iter())
                        .any(|p| p.desc.root == b && !p.worktrees.is_empty())
                })
            },
            "B 的 worktree 入快照",
        );
        cx.run_until_parked();
        let new_wt = cx.update(|cx| {
            let t = app_entity
                .read(cx)
                .domains
                .tree_view(None)
                .expect("镜像在场");
            t.hierarchy
                .iter()
                .flat_map(|s| s.projects.iter())
                .find(|p| p.desc.root == b)
                .expect("B 在场")
                .worktrees[0]
                .path
                .clone()
        });
        let nw_key = key(&new_wt);
        cx.update_window(handle, |_, window, cx| {
            window.render_frame(cx);
            assert!(
                window
                    .try_find(format!("repo-badge-{a_key}-clean"))
                    .is_some(),
                "刷新后 A 徽标不丢"
            );
            assert!(
                window
                    .try_find(format!("repo-badge-{b_key}-unknown"))
                    .is_some(),
                "B 仍 unknown (create 只检视了新 wt)"
            );
            assert!(
                window
                    .try_find(format!("repo-badge-{nw_key}-clean"))
                    .is_some(),
                "新行即绿 (create 成功 statuses)"
            );
        })
        .expect("刷新后徽标");

        // git 操作成功 → notice Effect::Show 携带 **Info** (change
        // `migrate-notice-to-notice-subsystem` 3.3 / design D4.1: 级别由
        // 效果变体 `Completed` 携带, bin 泵唯一映射 —— 不再是居中红卡)
        let info = {
            let deadline = std::time::Instant::now() + std::time::Duration::from_secs(5);
            loop {
                let hit = cx.update(|c| {
                    let a = app_entity.read(c);
                    a.domains
                        .notice
                        .peek_effects()
                        .into_iter()
                        .find_map(|e| match e {
                            notice_subsystem::Effect::Show { spec, .. }
                                if spec.level == notice_subsystem::NoticeLevel::Info =>
                            {
                                Some(spec)
                            }
                            _ => None,
                        })
                        .or_else(|| {
                            a.notice_view
                                .read(c)
                                .rows()
                                .iter()
                                .map(|r| r.spec.clone())
                                .find(|s| s.level == notice_subsystem::NoticeLevel::Info)
                        })
                });
                if let Some(spec) = hit {
                    break spec;
                }
                cx.executor()
                    .advance_clock(std::time::Duration::from_millis(
                        crate::app::NOTICE_WAKE_INTERVAL_MS + 5,
                    ));
                cx.run_until_parked();
                app_entity.update(cx, |app, cx| app.poll_sessions(cx));
                assert!(
                    std::time::Instant::now() < deadline,
                    "成功完成的 Info 提示条未落"
                );
                std::thread::sleep(std::time::Duration::from_millis(5));
            }
        };
        assert!(
            info.message.contains("完成"),
            "成功完成文案上屏: {}",
            info.message
        );
        let _ = fs::remove_dir_all(&ws);
    }

    /// change `migrate-notice-to-notice-subsystem` 6.2 样本② / design D4：
    /// **git 拉取成功** → 右下角 `NoticeLevel::Info`「拉取完成」提示条
    /// （`GitOpFinished ok=true` → `Completed` → 泵映射 Info —— 不再是
    /// 居中红卡）。服务端真跑 `git pull`（bare origin + upstream）。
    #[gpui::gpui_kit::test]
    fn git_pull_success_shows_info_notice(cx: &mut TestAppContext) {
        use std::time::Duration;

        let history = fresh_history_path();
        let (_handle, app_entity) = open_app(cx, history, None);

        let ws = temp_dir("git-pull-info");
        project_model::create_workspace_files(&ws).unwrap();

        // 目标仓: bare origin + `push -u` → `git pull` 必成功
        let origin = ws.join("origin.git");
        fs::create_dir_all(&origin).unwrap();
        let g_origin = |args: &[&str]| {
            block_on_git(workspace_subsystem::git::run_ok_async(args, &origin))
                .unwrap_or_else(|e| panic!("git {args:?}: {e}"))
        };
        g_origin(&["init", "-q", "--bare"]);

        let repo = ws.join("proj-pull");
        fs::create_dir_all(&repo).unwrap();
        let g = |args: &[&str]| {
            block_on_git(workspace_subsystem::git::run_ok_async(args, &repo))
                .unwrap_or_else(|e| panic!("git {args:?}: {e}"))
        };
        g(&["init", "-q"]);
        g(&["config", "user.email", "t@t"]);
        g(&["config", "user.name", "t"]);
        fs::write(repo.join("f.txt"), "v1").unwrap();
        g(&["add", "f.txt"]);
        g(&["commit", "-q", "-m", "init"]);
        g(&["branch", "-M", "main"]);
        let origin_s = origin.display().to_string();
        g(&["remote", "add", "origin", &origin_s]);
        g(&["push", "-q", "-u", "origin", "main"]);

        let items = app_core::serde_json::json!([{
            "type": "simple",
            "path": repo.display().to_string()
        }]);
        fs::write(project_model::files::solutions_path(&ws), items.to_string()).unwrap();

        app_entity.update(cx, |app, cx| app.begin_open(ws.clone(), cx));
        wait_sol_settled(
            cx,
            &app_entity,
            |a| a.domains.workspace_of(None).workspace.is_some(),
            "工作区打开",
        );
        cx.run_until_parked();

        // invoke 拉取 → 服务真跑 git pull → GitOpFinished ok → Completed → Info
        app_entity.update(cx, |app, cx| {
            app.invoke_solution_action(
                &workspace_subsystem::project_node_id(&repo),
                workspace_subsystem::contract::ACTION_PULL,
                "拉取",
                None,
                cx,
            );
        });

        let deadline = Instant::now() + Duration::from_secs(10); // git 子进程留余量
        let info = loop {
            cx.executor().advance_clock(Duration::from_millis(
                crate::app::NOTICE_WAKE_INTERVAL_MS + 5,
            ));
            cx.run_until_parked();
            app_entity.update(cx, |app, cx| app.poll_sessions(cx));
            let hit = cx.update(|c| {
                let a = app_entity.read(c);
                a.domains
                    .notice
                    .peek_effects()
                    .into_iter()
                    .find_map(|e| match e {
                        notice_subsystem::Effect::Show { spec, .. }
                            if spec.level == notice_subsystem::NoticeLevel::Info
                                && spec.message.contains("拉取完成") =>
                        {
                            Some(spec.message)
                        }
                        _ => None,
                    })
                    .or_else(|| {
                        a.notice_view
                            .read(c)
                            .rows()
                            .iter()
                            .find(|r| {
                                r.spec.level == notice_subsystem::NoticeLevel::Info
                                    && r.spec.message.contains("拉取完成")
                            })
                            .map(|r| r.spec.message.clone())
                    })
            });
            if let Some(msg) = hit {
                break msg;
            }
            assert!(Instant::now() < deadline, "拉取完成的 Info 提示条未落");
            std::thread::sleep(Duration::from_millis(5));
        };
        assert!(info.contains("拉取完成"), "成功文案: {info}");
        let _ = fs::remove_dir_all(&ws);
    }

    /// 4.2: Solution 行左键 = **纯折叠** (D2) — 隐藏子行, 不动 active
    /// session、不切 tab、不抢焦点; 折叠态易失 (类型上就无持久化)。
    #[gpui::gpui_kit::test]
    fn solution_row_click_toggles_collapse_only(cx: &mut TestAppContext) {
        let history = fresh_history_path();
        let (handle, app_entity) = open_app(cx, history, None);
        let full = app_entity.update(cx, |app, _cx| inject_test_workspace(app, "sol-collapse"));
        cx.run_until_parked();

        let sol_id = format!(
            "solution-name-{}",
            crate::app::sol_node_id(std::path::Path::new(&full))
        );
        let proj_prefix = format!("project-name-{full}");
        let (ids_before, _) = ids_and_texts(handle, cx);
        assert!(
            ids_before
                .iter()
                .any(|i| i.starts_with(proj_prefix.as_str())),
            "折叠前 project 行在场, 实际: {ids_before:?}"
        );
        let active_before = cx.update(|cx| {
            app_entity
                .read(cx)
                .domains
                .sessions_view()
                .and_then(|v| v.active)
        });
        let tabs_before = center_tabs(cx, &app_entity);

        // 点 solution 行 → 折叠
        cx.update_window(handle, |_, window, cx| window.click(sol_id.clone(), cx))
            .expect("click solution row");
        cx.run_until_parked();

        let (ids_after, _) = ids_and_texts(handle, cx);
        assert!(
            !ids_after
                .iter()
                .any(|i| i.starts_with(proj_prefix.as_str())),
            "折叠隐藏子行, 实际: {ids_after:?}"
        );
        assert!(
            ids_after
                .iter()
                .any(|i| i.starts_with("solution-name-solution://")),
            "分组头自身仍可见, 实际: {ids_after:?}"
        );
        let active_after = cx.update(|cx| {
            app_entity
                .read(cx)
                .domains
                .sessions_view()
                .and_then(|v| v.active)
        });
        assert_eq!(active_after, active_before, "不切 active session");
        assert_eq!(center_tabs(cx, &app_entity), tabs_before, "不切 tab");
        assert!(
            cx.update(|cx| {
                app_entity
                    .read(cx)
                    .domains
                    .workspace_of(None)
                    .workspace
                    .as_ref()
                    .unwrap()
                    .collapsed_solutions
                    .contains(&crate::app::sol_node_id(std::path::Path::new(&full)))
            }),
            "折叠态记在 collapsed_solutions (键 = 节点 id)"
        );

        // 再点 → 展开
        cx.update_window(handle, |_, window, cx| window.click(sol_id, cx))
            .expect("click solution row again");
        cx.run_until_parked();
        let (ids_again, _) = ids_and_texts(handle, cx);
        assert!(
            ids_again
                .iter()
                .any(|i| i.starts_with(proj_prefix.as_str())),
            "再点恢复子行, 实际: {ids_again:?}"
        );

        // 易失: 新建的 Workspace 不带折叠态 (类型上无持久化)
        assert!(
            crate::vm::workspace::Workspace::new(std::path::PathBuf::from("/fresh"))
                .collapsed_solutions
                .is_empty(),
            "折叠态不持久化 — 新 workspace 默认展开"
        );
    }

    /// 5.2: 零 project 工作区 → 只给 add-solution 动作, 无会话创建入口
    /// (spec: No project renders no button / 入口不再以按钮渲染)。
    /// change `agent-launch-trust-menu` 5.1: 按钮已删 —— 本用例改按**元素 id**
    /// 断言"零 project 行 ⇒ 无可激活会话入口的节点", 并保留按钮文本不再出现
    /// 的反证 (入口只可能来自菜单)。
    #[gpui::gpui_kit::test]
    fn no_project_workspace_renders_add_solution_and_no_session_entries(cx: &mut TestAppContext) {
        let history = fresh_history_path();
        let (handle, app_entity) = open_app(cx, history, None);
        app_entity.update(cx, |app, _| {
            let path = std::env::temp_dir().join(format!(
                "sw-noproj-{}-{}",
                std::process::id(),
                SystemTime::now()
                    .duration_since(UNIX_EPOCH)
                    .unwrap()
                    .as_nanos()
            ));
            app.domains
                .workspace
                .set_workspace_for_test(Some(Workspace::new(path)));
        });
        let texts = render_texts(handle, cx);
        assert!(
            texts.iter().any(|t| t.contains("+ add solution")),
            "零 project 应给 add-solution 动作, 实际: {texts:?}"
        );
        assert!(
            !texts.iter().any(|t| t.contains("+ agent")),
            "会话入口不再以按钮渲染, 实际: {texts:?}"
        );
        // 零 project 行 ⇒ 没有携带会话入口声明的节点 (菜单唯一来源是快照)
        let ids = cx
            .update_window(handle, |_, window, cx| {
                use gpui::gpui_kit::test::TestQueryExt;
                window.render_frame(cx);
                window
                    .elements()
                    .iter()
                    .filter_map(|e| e.path().last().map(|id| id.to_string()))
                    .collect::<Vec<_>>()
            })
            .expect("elements");
        assert!(
            !ids.iter()
                .any(|i| i.starts_with("project-row-") || i.starts_with("worktree-row-")),
            "零 project 不得出现 project/worktree 行, 实际: {ids:?}"
        );
    }

    /// 4.1: 切换入口与空态提示两块渲染已删 (launcher-startup 4.1)。
    /// 按**元素 id** 断言 (文案会随文案改版漂移, id 不会)。
    #[gpui::gpui_kit::test]
    fn workspace_overview_renders_neither_switch_entry_nor_empty_hint(cx: &mut TestAppContext) {
        use gpui::gpui_kit::test::TestQueryExt;

        fn element_ids(
            cx: &mut TestAppContext,
            handle: gpui::gpui_kit::AnyWindowHandle,
        ) -> Vec<String> {
            cx.update_window(handle, |_, window, cx| {
                window.render_frame(cx);
                window
                    .elements()
                    .iter()
                    .filter_map(|e| e.path().last().map(|id| id.to_string()))
                    .collect()
            })
            .expect("update window")
        }

        let history = fresh_history_path();
        let (handle, app_entity) = open_app(cx, history, None);
        cx.run_until_parked();

        // 无 workspace: 原空态提示块
        let ids = element_ids(cx, handle);
        assert!(
            !ids.iter().any(|i| i == "workspace-empty-hint"),
            "空态提示块已删, 实际: {ids:?}"
        );

        // 有 workspace: 切换入口原本恒在 (空态与已开态都是同一个控件)
        app_entity.update(cx, |app, _| {
            let path = std::env::temp_dir().join(format!("sw-noswitch-{}", std::process::id()));
            app.domains
                .workspace
                .set_workspace_for_test(Some(Workspace::new(path)));
        });
        let ids = element_ids(cx, handle);
        assert!(
            !ids.iter().any(|i| i == "workspace-switch"),
            "切换入口块已删, 实际: {ids:?}"
        );

        // 不受影响: add-solution 动作照旧 (spec: Solution creation path picker)
        let texts = render_texts(handle, cx);
        assert!(
            texts.iter().any(|t| t.contains("+ add solution")),
            "add-solution 动作仍在, 实际: {texts:?}"
        );
    }

    /// 7.1 全链路: 打开 → add-solution 出项目 → 建会话
    /// (cwd=project root, 行入树, 状态栏正确)。
    ///
    /// 原链路起点的空态断言与门控尾部已随切换口删除
    /// (launcher-startup 4.4 / 6.2 — 空态不可达)。
    #[gpui::gpui_kit::test]
    fn full_chain_create_add_agent(cx: &mut TestAppContext) {
        let history = fresh_history_path();
        let (handle, app_entity) = open_app(cx, history, None);
        cx.run_until_parked();

        // 模拟确认创建 + 打开
        let ws = temp_dir("chain");
        project_model::create_workspace_files(&ws).unwrap();
        app_entity.update(cx, |app, cx| app.begin_open(ws.clone(), cx));
        // task 2.8 (D23): 编排顺泵走 —— 等待助手代泵, 断言原样
        wait_startup_settled(
            cx,
            &app_entity,
            |app| {
                app.domains.workspace_of(None).workspace.is_some()
                    || app.domains.workspace_of(None).open_failure.is_some()
            },
            "begin_open 落定",
        );
        cx.update(|cx| {
            assert!(
                app_entity
                    .read(cx)
                    .domains
                    .workspace_of(None)
                    .workspace
                    .is_some(),
                "工作区已打开"
            )
        });

        // add-solution (5.2: create ask + 镜像/注册同步)
        let project_dir = ws.join("bar");
        fs::create_dir_all(&project_dir).unwrap();
        app_entity.update(cx, |app, cx| {
            app.request_create_solution_at(project_dir.clone(), true, true, cx)
        });
        wait_sol_settled(
            cx,
            &app_entity,
            |app| {
                app.domains
                    .tree_view(None)
                    .is_some_and(|t| t.tree().projects.iter().any(|p| p.root == project_dir))
            },
            "add-solution 落定",
        );
        let texts = render_texts(handle, cx);
        assert!(
            texts.iter().any(|t| t.contains("bar")),
            "项目行名已渲染, 实际: {texts:?}"
        );
        let project_row_found = cx
            .update_window(handle, |_, window, _cx| {
                window
                    .try_find(format!("project-name-{}", project_dir.display()))
                    .is_some()
            })
            .expect("update window");
        assert!(project_row_found, "项目行 id 进观测注册表");

        // 建会话 (经服务创建, cwd = project root — spec: working directory;
        // .pi_bin 标记 → 工厂真 spawn stub, task 3.2)
        let unique = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        let stub_dir = std::env::temp_dir().join(format!("chain-stub-{unique}"));
        fs::create_dir_all(&stub_dir).unwrap();
        let stub = write_stub(&stub_dir);
        fs::write(project_dir.join(".pi_bin"), stub.to_str().unwrap()).unwrap();
        let (agent_id, _) = test_sessions::create_session(cx, &app_entity, &project_dir);
        cx.run_until_parked();

        let texts = render_texts(handle, cx);
        let agent_row_found = cx
            .update_window(handle, |_, window, _cx| {
                window.try_find(format!("agent-name-{agent_id}")).is_some()
            })
            .expect("update window");
        assert!(
            agent_row_found,
            "会话行已渲染 (cwd == project root 分组命中)"
        );
        let project_str = project_dir.to_string_lossy().into_owned();
        assert!(
            texts.iter().any(|t| t.contains(&project_str)),
            "状态栏显示 project root (cwd), 实际: {texts:?}"
        );

        let _ = fs::remove_dir_all(&stub_dir);
    }

    // ---- change `graceful-session-close`：关闭链三态 + 中断确认 ----
    // (spec: Manual session close / Interrupt confirmation before closing a
    // busy session；design D2/D5。弹框外壳走 rfd 不测，只测判决与执行体。)

    /// 关闭链测试的公共装配（task 3.1/3.2/3.3 三测共用）：hermetic
    /// workspace + `.rpc_bin` 真 spawn + 投影就位。返回 (窗口, 实体, 会话 id)。
    fn setup_close_session(
        cx: &mut TestAppContext,
        tag: &str,
    ) -> (
        gpui::gpui_kit::AnyWindowHandle,
        gpui::gpui_kit::Entity<TerminalApp>,
        agent_subsystem::contract::SessionId,
    ) {
        cx.update(gpui::gpui_kit::init);
        cx.executor().allow_parking();
        let (handle, app_entity) = open_app(cx, fresh_history_path(), None);
        app_entity.update(cx, |app, _cx| {
            inject_test_workspace(app, tag);
        });
        let ws_path = cx.update(|cx| {
            app_entity
                .read(cx)
                .domains
                .workspace_of(None)
                .workspace
                .as_ref()
                .unwrap()
                .path
                .clone()
        });
        fs::create_dir_all(&ws_path).unwrap();
        let root = std::env::temp_dir().join(format!(
            "{tag}-root-{}-{}",
            std::process::id(),
            SystemTime::now()
                .duration_since(UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        fs::create_dir_all(&root).unwrap();
        let stub = write_selection_stub(&root);
        fs::write(root.join(".rpc_bin"), stub.to_str().unwrap()).unwrap();
        let (id, _) = test_sessions::create_session(cx, &app_entity, &root);
        cx.run_until_parked();
        (handle, app_entity, id)
    }

    /// 泵到投影不再含该会话（关闭链是两跳异步：idle 回执 → 分派 → ask）。
    fn wait_session_gone(
        cx: &mut TestAppContext,
        app: &gpui::gpui_kit::Entity<TerminalApp>,
        id: agent_subsystem::contract::SessionId,
    ) {
        use std::time::Duration;
        let deadline = Instant::now() + Duration::from_secs(3);
        loop {
            cx.run_until_parked();
            app.update(cx, |app, cx| app.poll_sessions(cx));
            let gone = cx.update(|cx| {
                app.read(cx)
                    .domains
                    .sessions_view()
                    .map(|v| v.sessions.iter().all(|s| s.id != id))
                    .unwrap_or(true)
            });
            if gone {
                break;
            }
            assert!(Instant::now() < deadline, "会话未被关闭: {id:?}");
            std::thread::sleep(Duration::from_millis(5));
        }
    }

    /// task 3.1：三态判决表（design D5 纯函数，无头可测）。
    /// `None`（不在清单）也必须**不弹** —— 否则未知 id 会被问"要中断吗"，
    /// 且与 `Session control failure feedback` 的红条路径打架。
    #[test]
    fn close_gate_decides_three_states_without_prompt() {
        use agent_subsystem::contract::SessionStatus as St;
        let cases: [(Option<St>, Option<bool>, bool, &str); 7] = [
            (None, None, false, "不在清单 → 直接关 (失败走红条)"),
            (Some(St::Exited), None, false, "Exited → 直接关"),
            (Some(St::Running), Some(true), false, "idle → 零打扰"),
            (Some(St::Running), Some(false), true, "忙 → 弹框"),
            (Some(St::Running), None, true, "不可答 → 保守弹框"),
            (
                Some(St::Starting),
                Some(true),
                false,
                "starting 且 idle → 直接关",
            ),
            (Some(St::Starting), None, true, "starting 不可答 → 保守弹框"),
        ];
        for (status, idle, want, what) in cases {
            assert_eq!(
                TerminalApp::needs_interrupt_confirm(status, idle),
                want,
                "{what}"
            );
        }
    }

    /// `None` 状态（不在清单）那一支的**真实分派**：直接关 → 失败点名
    /// 通知框，**不弹确认框**（若误走弹框分支，原生框会阻断 → 本测到点必红）。
    #[gpui::gpui_kit::test]
    fn close_gate_absent_session_closes_without_prompt(cx: &mut TestAppContext) {
        use agent_subsystem::contract::SessionId;
        let (_handle, app, _id) = setup_close_session(cx, "close-absent");
        crate::view::test_kit::dismiss_notices(cx, &app); // 换场清场
        app.update(cx, |app, cx| {
            app.on_close_idle(SessionId(999_999), None, cx);
        });
        crate::view::test_kit::wait_notice(
            cx,
            &app,
            |n| n.contains("关闭会话失败"),
            "未知 id 应直接关并出通知框 (不弹确认框)",
        );
    }

    /// spec 场景 "Idle session closes without a prompt"：idle 关闭零打扰 ——
    /// `on_close_idle(..., Some(true))` 走直接关分支，全程不进弹框。
    #[gpui::gpui_kit::test]
    fn idle_close_skips_prompt_and_closes(cx: &mut TestAppContext) {
        let (_handle, app, id) = setup_close_session(cx, "close-idle");
        app.update(cx, |app, cx| app.on_close_idle(id, Some(true), cx));
        wait_session_gone(cx, &app, id);
    }

    /// spec 场景 "Confirming interrupts and closes" + design D2 决策执行体
    /// （rfd 之外的全部副作用 —— 无头可测）：确认 → 关闭。
    #[gpui::gpui_kit::test]
    fn close_decision_confirmed_closes_session(cx: &mut TestAppContext) {
        let (_handle, app, id) = setup_close_session(cx, "close-yes");
        app.update(cx, |app, cx| app.on_close_decision(true, id, cx));
        wait_session_gone(cx, &app, id);
    }

    /// spec 场景 "Cancelling keeps the session"：取消 → 会话与 active
    /// **逐字不变**、零 notice（spec: Interrupt confirmation … cancellation）。
    #[gpui::gpui_kit::test]
    fn close_decision_cancelled_keeps_session(cx: &mut TestAppContext) {
        let (_handle, app, id) = setup_close_session(cx, "close-no");
        let before = cx.update(|cx| {
            app.read(cx)
                .domains
                .sessions_view()
                .map(|v| (v.sessions.len(), v.active))
        });
        assert!(
            before.is_some_and(|(_, active)| active.is_some()),
            "前置: 会话在场且为 active"
        );

        crate::view::test_kit::dismiss_notices(cx, &app); // 换场清场
        app.update(cx, |app, cx| {
            app.on_close_decision(false, id, cx);
        });
        cx.run_until_parked();
        app.update(cx, |app, cx| app.poll_sessions(cx));
        cx.run_until_parked();

        let after = cx.update(|cx| {
            app.read(cx)
                .domains
                .sessions_view()
                .map(|v| (v.sessions.len(), v.active))
        });
        assert_eq!(
            after, before,
            "取消 → 会话与 active 逐字不变 (spec: Cancelling keeps the session)"
        );
        assert_eq!(
            cx.update(|cx| crate::view::test_kit::notice_text(app.read(cx), cx)),
            None,
            "取消零通知框"
        );
    }

    // ---- change activity-badge-and-quit-intent task 4.x：退出意图接线 ----

    /// task 4.1：`QuitIntent` 订阅与组件实体同生共死——挂载即订阅、
    /// 意图持续被消费（多次发射均落槽）、投影掉行随 `live_ids` retain
    /// 同落（退订后同一实体再发不再被消费）。
    #[gpui::gpui_kit::test]
    fn quit_intent_subscription_mounts_and_lives_with_component(cx: &mut TestAppContext) {
        use agent_subsystem::contract::SessionView;
        use pi_shell_rs::gpui_agent::terminal::Event as TerminalEvent;
        use std::time::Duration;

        cx.update(gpui::gpui_kit::init);
        cx.executor().allow_parking();
        let (handle, app_entity) = open_app(cx, fresh_history_path(), None);
        let _ = handle;
        app_entity.update(cx, |app, _cx| {
            inject_test_workspace(app, "quit-sub");
        });
        let ws_path = cx.update(|cx| {
            app_entity
                .read(cx)
                .domains
                .workspace_of(None)
                .workspace
                .as_ref()
                .unwrap()
                .path
                .clone()
        });
        fs::create_dir_all(&ws_path).unwrap();
        let stub = write_rpc_stub(&ws_path);
        fs::write(Path::new(&ws_path).join(".rpc_bin"), stub.to_str().unwrap()).unwrap();
        let (id, _) = test_sessions::create_session(cx, &app_entity, &ws_path);

        // 等组件挂载（attach 回执 + defer flush）
        let deadline = Instant::now() + Duration::from_secs(5);
        let comp = loop {
            cx.run_until_parked();
            app_entity.update(cx, |app, cx| app.poll_sessions(cx));
            cx.run_until_parked();
            let got = cx.update(|cx| {
                app_entity
                    .read(cx)
                    .console_surface
                    .read(cx)
                    .components
                    .get(&id)
                    .cloned()
            });
            if let Some(c) = got {
                break c;
            }
            assert!(Instant::now() < deadline, "组件未挂载");
            std::thread::sleep(Duration::from_millis(20));
        };

        // 挂载即订阅
        assert!(
            cx.update(|cx| app_entity
                .read(cx)
                .console_surface
                .read(cx)
                .quit_subs
                .contains_key(&id)),
            "挂载即建 QuitIntent 订阅"
        );

        // 发射 → 意图被消费（pending 落 Quit 槽；不泵回执，避免进弹框）
        comp.update(cx, |_, cx| cx.emit(TerminalEvent::QuitIntent));
        cx.run_until_parked();
        assert_eq!(
            cx.update(|cx| app_entity.read(cx).pending_idle_op),
            Some((id, super::IdleOp::Quit)),
            "意图消费 → Quit 槽"
        );

        // 清槽再发：订阅持续有效（多次意图逐次消费）
        app_entity.update(cx, |app, _| app.pending_idle_op = None);
        comp.update(cx, |_, cx| cx.emit(TerminalEvent::QuitIntent));
        cx.run_until_parked();
        assert_eq!(
            cx.update(|cx| app_entity.read(cx).pending_idle_op),
            Some((id, super::IdleOp::Quit)),
            "重复意图仍被消费"
        );

        // 投影掉行 → retain 同落（订阅与实体同寿命）
        app_entity.update(cx, |app, cx| {
            app.pending_idle_op = None;
            app.domains.set_sessions_view_for_test(SessionView {
                sessions: std::sync::Arc::from(vec![]),
                active: None,
            });
            app.poll_sessions(cx);
        });
        let (subs_gone, comps_gone) = cx.update(|cx| {
            let cs = app_entity.read(cx).console_surface.read(cx);
            (
                !cs.quit_subs.contains_key(&id),
                !cs.components.contains_key(&id),
            )
        });
        assert!(subs_gone && comps_gone, "投影掉行 → 订阅与实体同落");

        // 已退订：同一实体（测试仍持强引用）再发不再被消费
        comp.update(cx, |_, cx| cx.emit(TerminalEvent::QuitIntent));
        cx.run_until_parked();
        assert_eq!(
            cx.update(|cx| app_entity.read(cx).pending_idle_op),
            None,
            "退订后不再消费"
        );
    }

    /// task 4.2/4.3：idle 路径直接执行 Quit——不弹框、执行体为退进程
    /// **留行**（行在、转 `exited` = 红点态），计数走 quit 口不走 close 口。
    #[gpui::gpui_kit::test]
    fn quit_idle_finishes_quit_and_keeps_row(cx: &mut TestAppContext) {
        use super::IdleOp;
        use std::time::Duration;

        let (_handle, app, id) = setup_close_session(cx, "quit-idle");
        let before = cx.update(|cx| app.read(cx).domains.sessions.counters());
        app.update(cx, |app, cx| {
            app.pending_idle_op = Some((id, IdleOp::Quit));
            app.on_close_idle(id, Some(true), cx); // idle → 直接执行
        });
        // 不弹：确认分支未进
        let (task, d_op) = cx.update(|cx| {
            let a = app.read(cx);
            (a._dialog_task.is_some(), a.dialog_op)
        });
        assert!(!task && d_op.is_none(), "idle 零打扰，不进弹框");

        // 泵到行在且转 exited（若误走 Close，行会被删 → 本循环到点必红）
        let deadline = Instant::now() + Duration::from_secs(5);
        loop {
            cx.run_until_parked();
            app.update(cx, |app, cx| app.poll_sessions(cx));
            let hit = cx.update(|cx| {
                app.read(cx)
                    .domains
                    .sessions_view()
                    .and_then(|v| v.sessions.iter().find(|s| s.id == id).map(|s| s.status))
            });
            if hit == Some(agent_subsystem::contract::SessionStatus::Exited) {
                break;
            }
            assert!(
                Instant::now() < deadline,
                "quit 后行应在且转 exited: {hit:?}"
            );
            std::thread::sleep(Duration::from_millis(10));
        }
        let after = cx.update(|cx| app.read(cx).domains.sessions.counters());
        assert!(after.op_sends > before.op_sends, "quit 消息已发出");
        assert_eq!(
            after.close_sends, before.close_sends,
            "Quit 不计 close 口（动词分野）"
        );
    }

    /// task 4.2：忙 / 不可答 → 确认分支（判决复用 `needs_interrupt_confirm`），
    /// 动词落 `dialog_op` 供决策取用；取消 → 槽取走、会话逐字不变。
    /// （弹框外壳已门控为 no-op——change no-native-dialogs-in-tests，
    /// 测试构建不弹原生框，任务可自由轮询。）
    #[gpui::gpui_kit::test]
    fn quit_busy_routes_to_confirm_slot_and_cancel_keeps_session(cx: &mut TestAppContext) {
        use super::IdleOp;

        let (_handle, app, id) = setup_close_session(cx, "quit-busy");
        let before = cx.update(|cx| {
            app.read(cx)
                .domains
                .sessions_view()
                .map(|v| (v.sessions.len(), v.active))
        });

        // 忙 → 确认分支：Quit 槽 + 弹框在途
        app.update(cx, |app, cx| {
            app.pending_idle_op = Some((id, IdleOp::Quit));
            app.on_close_idle(id, Some(false), cx);
            assert_eq!(app.dialog_op, Some(IdleOp::Quit), "忙 → 确认分支落 Quit 槽");
            assert!(app._dialog_task.is_some(), "弹框在途");
        });
        // 取消 → 取走槽、零变化
        app.update(cx, |app, cx| {
            app.on_close_decision(false, id, cx);
            assert!(app.dialog_op.is_none(), "决策取走弹框槽");
        });
        cx.run_until_parked();
        app.update(cx, |app, cx| app.poll_sessions(cx));
        cx.run_until_parked();
        let after = cx.update(|cx| {
            app.read(cx)
                .domains
                .sessions_view()
                .map(|v| (v.sessions.len(), v.active))
        });
        assert_eq!(after, before, "取消 → 会话与 active 逐字不变");

        // 不可答 → 同入确认分支（保守口径）
        app.update(cx, |app, cx| {
            app.pending_idle_op = Some((id, IdleOp::Quit));
            app.on_close_idle(id, None, cx);
            assert_eq!(app.dialog_op, Some(IdleOp::Quit), "不可答 → 确认分支");
        });
    }

    /// task 4.2 配对序列：连点 × 与 /quit —— 后问覆盖先问（真实 ask 路），
    /// 回执按最后问的动词分派；非本回执的陈槽不被误取、按 Close 兑底。
    #[gpui::gpui_kit::test]
    fn quit_pairing_last_ask_wins_and_unmatched_slot_survives(cx: &mut TestAppContext) {
        use super::IdleOp;
        use agent_subsystem::contract::SessionId;
        use std::time::Duration;

        let (_handle, app, id) = setup_close_session(cx, "quit-pair");
        // 真实 ask：close_agent 受理 → quit_intent 覆盖（后问赢）
        app.update(cx, |app, cx| {
            app.close_agent(id, cx);
            app.quit_intent(id, cx);
            assert_eq!(
                app.pending_idle_op,
                Some((id, IdleOp::Quit)),
                "受理才落槽，后问覆盖先问"
            );
        });
        // 泵回执 → 按最后问的 Quit 分派（selection 桩 idle 不可答 → 确认分支）。
        // sleep 给 vm_runtime 完成 ask，手动 pump 取件——弹框外壳已门控为
        // no-op（change no-native-dialogs-in-tests），轮询不再有弹框之忧。
        let deadline = Instant::now() + Duration::from_secs(3);
        loop {
            std::thread::sleep(Duration::from_millis(10));
            app.update(cx, |app, cx| app.poll_sessions(cx));
            let d_op = cx.update(|cx| app.read(cx).dialog_op);
            if d_op == Some(IdleOp::Quit) {
                break;
            }
            assert!(
                Instant::now() < deadline,
                "回执应按最后问的 Quit 分派: {d_op:?}"
            );
        }
        app.update(cx, |app, cx| {
            assert!(app._dialog_task.is_some(), "确认分支在途");
            let _ = cx;
        });

        // 陈槽不误配：别 id 的回执按 Close 兑底执行，槽留给它自己的回执
        crate::view::test_kit::dismiss_notices(cx, &app); // 换场清场
        app.update(cx, |app, cx| {
            app.pending_idle_op = Some((id, IdleOp::Quit));
            app.on_close_idle(SessionId(999_999), Some(true), cx);
            assert_eq!(
                app.pending_idle_op,
                Some((id, IdleOp::Quit)),
                "非本回执不取槽"
            );
        });
        crate::view::test_kit::wait_notice(
            cx,
            &app,
            |t| t.contains("关闭会话失败"),
            "陈回执应按 Close 兑底并点名通知框",
        );
    }

    /// change `no-native-dialogs-in-tests` (spec `test-hermeticity` req1)：
    /// 测试构建走到 Quit 确认分支 → 门控外壳 no-op 立即完成——
    /// `run_until_parked` 即返（不阻塞、不弹原生框）、探针恰记 1 次、
    /// `dialog_op` 照常落槽并由任务按"取消"语义消费。
    #[gpui::gpui_kit::test]
    fn confirm_branch_is_silent_in_test_build(cx: &mut TestAppContext) {
        use super::IdleOp;

        let (_handle, app, id) = setup_close_session(cx, "confirm-silent");
        app.update(cx, |app, cx| {
            app.pending_idle_op = Some((id, IdleOp::Quit));
            app.on_close_idle(id, Some(false), cx); // 忙 → 确认分支（同 quit_busy）
            assert_eq!(app.dialog_op, Some(IdleOp::Quit), "动词槽照常落槽");
            assert!(app._dialog_task.is_some(), "门控任务在途");
        });
        // 门控外壳 no-op：立即完成，泵不阻塞、无原生框（目击确认见任务 4.2）
        cx.run_until_parked();
        let hits = crate::host::dialogs::probe::take();
        assert_eq!(hits, 1, "确认分支恰经过门控外壳一次");
        let op = app.update(cx, |app, _| app.dialog_op.take());
        assert!(op.is_none(), "任务已按取消语义消费 dialog_op");
    }

    /// task 4.3 失败面：quit 未知 id → 回执 Err → notice 点名（与关闭
    /// 路径同款文案前缀，spec: Session control failure feedback）。
    #[gpui::gpui_kit::test]
    fn quit_absent_session_fails_with_notice(cx: &mut TestAppContext) {
        use agent_subsystem::contract::SessionId;

        let (_handle, app, _id) = setup_close_session(cx, "quit-absent");
        crate::view::test_kit::dismiss_notices(cx, &app); // 换场清场
        app.update(cx, |app, cx| {
            app.quit_intent(SessionId(999_999), cx);
        });
        crate::view::test_kit::wait_notice(
            cx,
            &app,
            |n| n.contains("退出会话失败"),
            "未知 id 应点名通知框",
        );
    }

    // ---- change activity-badge-and-quit-intent task 4.4：退出意图端到端 ----

    /// e2e 地基：挂载一个 idle 种子会话（`rpc-mode=idle` → get_state 双
    /// false → 宿主 `ask_idle` 回 `Some(true)` → 退出路径零弹框，不碰 rfd）。
    fn setup_quit_intent_session(
        cx: &mut TestAppContext,
        tag: &str,
        stub_fn: fn(&std::path::Path) -> std::path::PathBuf,
    ) -> (
        gpui::gpui_kit::AnyWindowHandle,
        gpui::gpui_kit::Entity<TerminalApp>,
        agent_subsystem::contract::SessionId,
        gpui::gpui_kit::Entity<pi_shell_rs::gpui_agent::terminal::GPUIAgentTerminal>,
    ) {
        use std::time::Duration;
        cx.update(gpui::gpui_kit::init);
        cx.executor().allow_parking();
        let (handle, app_entity) = open_app(cx, fresh_history_path(), None);
        app_entity.update(cx, |app, _cx| {
            inject_test_workspace(app, tag);
        });
        let ws_path = cx.update(|cx| {
            app_entity
                .read(cx)
                .domains
                .workspace_of(None)
                .workspace
                .as_ref()
                .unwrap()
                .path
                .clone()
        });
        fs::create_dir_all(&ws_path).unwrap();
        let stub = stub_fn(&ws_path);
        fs::write(Path::new(&ws_path).join(".rpc_bin"), stub.to_str().unwrap()).unwrap();
        let (id, _) = test_sessions::create_session(cx, &app_entity, &ws_path);

        let deadline = Instant::now() + Duration::from_secs(5);
        let comp = loop {
            cx.run_until_parked();
            app_entity.update(cx, |app, cx| app.poll_sessions(cx));
            cx.run_until_parked();
            let got = cx.update(|cx| {
                app_entity
                    .read(cx)
                    .console_surface
                    .read(cx)
                    .components
                    .get(&id)
                    .cloned()
            });
            if let Some(c) = got {
                break c;
            }
            assert!(Instant::now() < deadline, "组件未挂载");
            std::thread::sleep(Duration::from_millis(20));
        };
        (handle, app_entity, id, comp)
    }

    /// 进程退出收场断言（spec: Observed subprocess exit —— quit 触发面与
    /// pi 自退共用同一下游）：行留且转 `exited`（Close 会删行 → 到点必红）、
    /// overview 徽章红点锚点、组件断开通知（`is_closed`）、宿主窗口未被移除
    /// （应用不退）。
    fn wait_process_exit_end_state(
        cx: &mut TestAppContext,
        handle: gpui::gpui_kit::AnyWindowHandle,
        app: &gpui::gpui_kit::Entity<TerminalApp>,
        comp: &gpui::gpui_kit::Entity<pi_shell_rs::gpui_agent::terminal::GPUIAgentTerminal>,
        id: agent_subsystem::contract::SessionId,
    ) {
        use agent_subsystem::contract::SessionStatus;
        use std::time::Duration;

        // 泵到行在且转 exited（行不在 = 误走 Close 删行 → 循环到点必红）
        let deadline = Instant::now() + Duration::from_secs(5);
        loop {
            std::thread::sleep(Duration::from_millis(10));
            app.update(cx, |a, cx| a.poll_sessions(cx));
            let st = cx.update(|cx| {
                app.read(cx)
                    .domains
                    .sessions_view()
                    .and_then(|v| v.sessions.iter().find(|s| s.id == id).map(|s| s.status))
            });
            if st == Some(SessionStatus::Exited) {
                break;
            }
            assert!(
                Instant::now() < deadline,
                "quit 后行应在且转 exited: {st:?}"
            );
        }

        // overview 徽章红点（面板随 notify 重渲读到新投影）
        let badge = cx
            .update_window(handle, |_, window, cx| {
                window.render_frame(cx);
                window
                    .try_find(format!("agent-status-{id}-exited"))
                    .is_some()
            })
            .expect("窗口应仍在（未被移除）");
        assert!(badge, "徽章红点锚点 agent-status-{id}-exited");

        // 断开通知（组件呈现断开态 —— 上游 6.1 宿主观测点）。Closed 事件
        // 经组件归约泵落地，需 park 消费（泵内无弹框风险：quit 已执行完）。
        let closed_deadline = Instant::now() + Duration::from_secs(3);
        loop {
            cx.run_until_parked();
            if cx.update(|cx| comp.read(cx).is_closed()) {
                break;
            }
            assert!(Instant::now() < closed_deadline, "断开通知（组件断开态）");
            std::thread::sleep(Duration::from_millis(10));
        }

        // 宿主窗口数不变 —— 应用不退
        let n = cx.update(|cx| cx.windows().len());
        assert_eq!(n, 1, "退出意图 MUST NOT 移除宿主窗口/退出应用");
    }

    /// task 4.4 径 1：`/quit` 斜杠命令 → 退出意图 → 进程退 → 红点留行。
    #[gpui::gpui_kit::test]
    fn quit_intent_e2e_via_slash_quit(cx: &mut TestAppContext) {
        let (handle, app, id, comp) =
            setup_quit_intent_session(cx, "quit-e2e-slash", write_idle_stub);
        cx.update_window(handle, |_, window, cx| {
            let c = app
                .read(cx)
                .console_surface
                .read(cx)
                .components
                .get(&id)
                .expect("组件在场")
                .clone();
            assert!(
                c.read(cx).input_focus().is_focused(window),
                "焦点应在组件输入区"
            );
            window.input("/quit", cx);
            window.press("enter", cx);
        })
        .expect("驱动 /quit 径");
        wait_process_exit_end_state(cx, handle, &app, &comp, id);
    }

    /// task 4.4 径 2：500ms 内双击 ctrl+c（手滑可触 —— busy 时确认框的
    /// 动因；上游 host_form_quit_paths_emit_single_intent 同径）。
    #[gpui::gpui_kit::test]
    fn quit_intent_e2e_via_double_ctrl_c(cx: &mut TestAppContext) {
        let (handle, app, id, comp) =
            setup_quit_intent_session(cx, "quit-e2e-ctrlc", write_idle_stub);
        cx.update_window(handle, |_, window, cx| {
            window.press("ctrl-c", cx);
            window.press("ctrl-c", cx); // 500ms 内双击 = 退出意图
        })
        .expect("驱动双击 ctrl+c 径");
        wait_process_exit_end_state(cx, handle, &app, &comp, id);
    }

    /// task 4.4 径 3：空输入 ctrl+d → 退出意图 → 进程退 → 红点留行。
    #[gpui::gpui_kit::test]
    fn quit_intent_e2e_via_empty_ctrl_d(cx: &mut TestAppContext) {
        let (handle, app, id, comp) =
            setup_quit_intent_session(cx, "quit-e2e-ctrld", write_idle_stub);
        cx.update_window(handle, |_, window, cx| window.press("ctrl-d", cx))
            .expect("驱动空输入 ctrl+d 径");
        wait_process_exit_end_state(cx, handle, &app, &comp, id);
    }

    /// task 5.2 场景 "Subprocess exits on its own"：pi 自退（提交 prompt 后
    /// 进程结束 → Closed）→ 行留转红 + 断开通知 + 应用不退——与 quit 触发面
    /// 共用同一下游（无 quit 意图参与）。
    #[gpui::gpui_kit::test]
    fn natural_process_exit_keeps_row_and_badges_exited(cx: &mut TestAppContext) {
        let (handle, app, id, comp) =
            setup_quit_intent_session(cx, "natural-exit", write_natural_exit_stub);
        cx.update_window(handle, |_, window, cx| {
            window.input("hi", cx);
            window.press("enter", cx); // prompt → fake pi 即退（pi 自退同途）
        })
        .expect("驱动 prompt");
        wait_process_exit_end_state(cx, handle, &app, &comp, id);
    }

    /// task 5.2 场景 "User closes an exited session"：对已退出（红点）会话
    /// 点关闭 → 行移除、零弹框（无进程可终止）。
    #[gpui::gpui_kit::test]
    fn close_exited_session_removes_item(cx: &mut TestAppContext) {
        use std::time::Duration;

        let (handle, app, id, comp) =
            setup_quit_intent_session(cx, "close-exited", write_natural_exit_stub);
        cx.update_window(handle, |_, window, cx| {
            window.input("hi", cx);
            window.press("enter", cx);
        })
        .expect("驱动 prompt");
        wait_process_exit_end_state(cx, handle, &app, &comp, id);

        // 关闭已退出会话：Exited 直接关（needs_interrupt_confirm = false）→ 零弹框
        app.update(cx, |app, cx| app.close_agent(id, cx));
        let deadline = Instant::now() + Duration::from_secs(5);
        loop {
            std::thread::sleep(Duration::from_millis(10));
            app.update(cx, |app, cx| app.poll_sessions(cx));
            let gone = cx.update(|cx| {
                app.read(cx)
                    .domains
                    .sessions_view()
                    .map(|v| v.sessions.iter().all(|s| s.id != id))
                    .unwrap_or(true)
            });
            if gone {
                break;
            }
            assert!(Instant::now() < deadline, "已退出会话关闭后行应移除");
        }
        let dialog = cx.update(|cx| app.read(cx)._dialog_task.is_some());
        assert!(!dialog, "Exited 直接关，零弹框");
    }

    /// change agent-subsystem task 3.2 (spec delta: Session control failure
    /// feedback 三场景): 失败选/失败关/失败建 → 状态保持原样 + notice 点名。
    /// 失败注入: select/close = 未知 id (回执 Err 路径); create = `.pi_bin`
    /// 指向坏二进制 (工厂 spawn 失败 — spec 场景原文 "pi cannot be started")。
    #[gpui::gpui_kit::test]
    fn control_failure_feedback_covers_delta_scenarios(cx: &mut TestAppContext) {
        use agent_subsystem::contract::SessionId;
        use workspace_subsystem::view::WorkspaceOverviewEvent;

        let history = fresh_history_path();
        let (handle, app_entity) = open_app(cx, history, None);
        app_entity.update(cx, |app, _cx| {
            inject_test_workspace(app, "delta-fail");
        });
        let ws_path = cx.update(|cx| {
            app_entity
                .read(cx)
                .domains
                .workspace_of(None)
                .workspace
                .as_ref()
                .unwrap()
                .path
                .clone()
        });
        let (agent_id, _shared) = test_sessions::create_session(cx, &app_entity, &ws_path);
        render_texts(handle, cx);

        let center_tab = |cx: &mut TestAppContext| {
            cx.update(|cx| {
                let app = app_entity.read(cx);
                let area = app.dock_area.read(cx);
                crate::view::center::active_center_panel_id(area)
            })
        };
        let center_before = center_tab(cx);
        // 换场清场：串行单槽 —— 上一条通知框不关，下一条只排队不呈现
        let wait_notice = |cx: &mut TestAppContext, needle: &str| {
            crate::view::test_kit::wait_notice(cx, &app_entity, |n| n.contains(needle), needle);
            crate::view::test_kit::dismiss_notices(cx, &app_entity);
        };

        // ---- 场景 2: 失败选 (未知 id) → 通知框点名 + active 不变 + 键仍达原会话
        crate::view::test_kit::dismiss_notices(cx, &app_entity);
        cx.update_window(handle, |_, window, cx| {
            app_entity.update(cx, |app, cx| {
                app.on_workspace_overview_event(
                    WorkspaceOverviewEvent::SelectAgent(SessionId(9999)),
                    window,
                    cx,
                );
            });
        })
        .expect("update window");
        wait_notice(cx, "切换会话失败");
        assert_eq!(
            cx.update(|cx| app_entity.read(cx).active_session(cx)),
            Some(agent_id),
            "失败 select 不动 active (spec delta 场景 2)"
        );
        assert_eq!(center_tab(cx), center_before, "失败 select 不切 console 签");

        // ---- 场景 1: 失败关 (未知 id) → 会话仍在清单 + active/签不变 + 通知框
        app_entity.update(cx, |app, cx| {
            app.close_agent(SessionId(9998), cx);
        });
        wait_notice(cx, "关闭会话失败");
        let (len, active) = cx.update(|cx| {
            let app = app_entity.read(cx);
            let v = app
                .domains
                .sessions_view()
                .map(|v| (v.sessions.len(), v.active))
                .expect("投影在场");
            (v.0, v.1)
        });
        assert_eq!(len, 1, "失败关后会话仍在清单 (spec delta 场景 1)");
        assert_eq!(active, Some(agent_id), "失败关不动 active");
        assert_eq!(center_tab(cx), center_before, "失败关后 console 签内容不变");

        // ---- 场景 3: 失败建 (.rpc_bin 指坏二进制) → 无新行 + notice 点名
        let bad_root = std::env::temp_dir().join(format!(
            "delta-badpi-{}-{}",
            std::process::id(),
            SystemTime::now()
                .duration_since(UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        fs::create_dir_all(&bad_root).unwrap();
        fs::write(bad_root.join(".rpc_bin"), "/nonexistent/pi-binary-xyz").unwrap();
        app_entity.update(cx, |app, cx| {
            app.create_agent(
                agent_subsystem::contract::SessionLocation::from_working_dir(bad_root.clone()),
                cx,
            );
        });
        // 驱动泵直到模板选择框出现并确认 Default（触发真实工厂失败）
        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(5);
        loop {
            cx.run_until_parked();
            app_entity.update(cx, |app, cx| {
                app.poll_sessions(cx);
            });
            if test_sessions::confirm_template_picker(
                cx,
                &app_entity,
                agent_subsystem::contract::TemplateId::DEFAULT,
            ) {
                break;
            }
            assert!(
                std::time::Instant::now() < deadline,
                "模板选择框未出现 (bad pi)"
            );
            std::thread::sleep(std::time::Duration::from_millis(5));
        }
        wait_notice(cx, "创建会话失败");
        let len = cx.update(|cx| {
            app_entity
                .read(cx)
                .domains
                .sessions_view()
                .map(|v| v.sessions.len())
                .expect("投影在场")
        });
        assert_eq!(len, 1, "失败建无新行 (spec delta 场景 3)");
        let _ = fs::remove_dir_all(&bad_root);
        let _ = fs::remove_dir_all(&ws_path);
    }

    /// change add-global-settings task 2.2 (spec: Invalid configured path
    /// fails session creation visibly): 全局设置里配了陈旧 pi 路径 →
    /// **既有** failed-create 通知框上浮且**点名该路径**, 无新会话行
    /// (工厂 Err → 服务回执 → 通知框, 与 .rpc_bin 坏二进制同链路)。
    #[gpui::gpui_kit::test]
    fn stale_settings_path_fails_create_with_named_notice(cx: &mut TestAppContext) {
        let history = fresh_history_path();
        let (_handle, app_entity) = open_app(cx, history, None);
        app_entity.update(cx, |app, _cx| {
            inject_test_workspace(app, "stale-pi");
        });
        let ws_path = cx.update(|cx| {
            app_entity
                .read(cx)
                .domains
                .workspace_of(None)
                .workspace
                .as_ref()
                .unwrap()
                .path
                .clone()
        });

        // 注入陈旧配置路径 (直接写共享句柄 — 等价于面板存了后来被删的路径)
        let stale = "/nonexistent/stale-pi-binary-xyz";
        app_entity.update(cx, |app, _| {
            *app.domains
                .settings
                .write()
                .expect("settings handle poisoned") = crate::vm::settings::AppSettings {
                pi_agent_path: stale.to_string(),
            };
        });

        let before = cx.update(|cx| {
            app_entity
                .read(cx)
                .domains
                .sessions_view()
                .map(|v| v.sessions.len())
                .unwrap_or(0)
        });
        app_entity.update(cx, |app, cx| {
            app.create_agent(
                agent_subsystem::contract::SessionLocation::from_working_dir(ws_path.clone()),
                cx,
            )
        });
        // 驱动泵直到模板选择框出现并确认 Default
        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(5);
        loop {
            cx.run_until_parked();
            app_entity.update(cx, |app, cx| {
                app.poll_sessions(cx);
            });
            if test_sessions::confirm_template_picker(
                cx,
                &app_entity,
                agent_subsystem::contract::TemplateId::DEFAULT,
            ) {
                break;
            }
            assert!(
                std::time::Instant::now() < deadline,
                "模板选择框未出现 (stale)"
            );
            std::thread::sleep(std::time::Duration::from_millis(5));
        }

        // 既有 failed-create 通路上浮 + 点名陈旧路径
        crate::view::test_kit::wait_notice(
            cx,
            &app_entity,
            |n| n.contains("创建会话失败") && n.contains(stale),
            "失败通知框未点名陈旧路径",
        );

        // 无新行 (spec: no new session row)
        let after = cx.update(|cx| {
            app_entity
                .read(cx)
                .domains
                .sessions_view()
                .map(|v| v.sessions.len())
                .expect("投影在场")
        });
        assert_eq!(after, before, "陈旧路径失败建无新行");
        let _ = fs::remove_dir_all(&ws_path);
    }

    // ===== 4.1: 资产注册接线（现走总线 → 镜像）=====

    /// 打开工作区 → 项目全量注册落树 (commit_open 钩子)。
    #[gpui::gpui_kit::test]
    fn workspace_open_registers_projects_into_manager(cx: &mut TestAppContext) {
        let history = fresh_history_path();
        let (_handle, app_entity) = open_app(cx, history, None);
        let ws = temp_dir("reg-open");
        let project_dir = ws.join("foo");
        fs::create_dir_all(&project_dir).unwrap();
        fs::write(project_dir.join("lib.rs"), "x").unwrap();
        project_model::create_workspace_files(&ws).unwrap();
        fs::write(
            project_model::files::solutions_path(&ws),
            app_core::serde_json::json!([{"type": "simple", "path": project_dir}]).to_string(),
        )
        .unwrap();

        app_entity.update(cx, |app, cx| app.begin_open(ws.clone(), cx));
        wait_asset_settled(
            cx,
            &app_entity,
            |state| matches!(state, AssetState::Forest { .. }),
            "workspace 打开后注册落树",
        );
        cx.update(|cx| {
            let app = app_entity.read(cx);
            let view = asset_state(app);
            let AssetState::Forest { nodes, .. } = &view else {
                panic!("应注册落树, got {view:?}")
            };
            assert_eq!(nodes.len(), 1);
            assert_eq!(nodes[0].id, project_id(&project_dir));
            assert_eq!(nodes[0].kind, AssetKind::Project);
        });
    }

    // ===== change solution-service 2.3: 三个 load 边界的错误契约 =====

    /// 启动边界 (spec: Solution load failures): corrupt solutions
    /// → open_failure + 工作区不打开。
    #[gpui::gpui_kit::test]
    fn startup_load_failure_shows_error_and_no_workspace(cx: &mut TestAppContext) {
        let history = fresh_history_path();
        let ws = temp_dir("load-fail-startup");
        fs::create_dir_all(&ws).unwrap();
        project_model::create_workspace_files(&ws).unwrap();
        fs::write(project_model::files::solutions_path(&ws), "{oops").unwrap();
        {
            let mut h = crate::launcher::history::History::load_at(&history);
            h.push(ws.clone());
            h.save_at(&history).unwrap();
        }
        let (_handle, app_entity) = open_app(cx, history, Some(ws));
        wait_startup_settled(
            cx,
            &app_entity,
            |app| app.domains.workspace_of(None).open_failure.is_some(),
            "启动 restore 的 load 失败应记录 open_failure",
        );
        cx.update(|cx| {
            let app = app_entity.read(cx);
            assert!(
                app.domains
                    .workspace_of(None)
                    .open_failure
                    .as_ref()
                    .is_some_and(|m| m.contains("solution configuration invalid")),
                "失败文案点名解析失败: {:?}",
                app.domains.workspace_of(None).open_failure
            );
            assert!(
                app.domains.workspace_of(None).workspace.is_none(),
                "load 失败不得打开工作区"
            );
        });
    }

    /// 手动切换边界 (spec): unknown SolutionType → open_failure + 不打开。
    #[gpui::gpui_kit::test]
    fn switch_load_failure_shows_error_and_no_workspace(cx: &mut TestAppContext) {
        let history = fresh_history_path();
        let (_handle, app_entity) = open_app(cx, history, None);
        let ws = temp_dir("load-fail-switch");
        fs::create_dir_all(&ws).unwrap();
        project_model::create_workspace_files(&ws).unwrap();
        fs::write(
            project_model::files::solutions_path(&ws),
            r#"[{"type": "nope", "path": "/x"}]"#,
        )
        .unwrap();
        // 切换流的 picker 确认后走同一入口 (begin_open) — 测试直驱该入口
        app_entity.update(cx, |app, cx| app.begin_open(ws, cx));
        wait_startup_settled(
            cx,
            &app_entity,
            |app| app.domains.workspace_of(None).open_failure.is_some(),
            "切换 load 失败应记录 open_failure",
        );
        cx.update(|cx| {
            let app = app_entity.read(cx);
            assert!(
                app.domains
                    .workspace_of(None)
                    .open_failure
                    .as_ref()
                    .is_some_and(|m| m.contains("unknown solution type")),
                "失败文案点名未知类型: {:?}",
                app.domains.workspace_of(None).open_failure
            );
            assert!(
                app.domains.workspace_of(None).workspace.is_none(),
                "失败不打开工作区"
            );
        });
    }

    /// 显式 reload 边界 (spec): 一项合法 + 一项死 path → MissingPath,
    /// 失败绝不缓存部分树 — 旧工作区原样保留 (不 2 不 0)。
    #[gpui::gpui_kit::test]
    fn reload_failure_keeps_previous_workspace_without_partial(cx: &mut TestAppContext) {
        let history = fresh_history_path();
        let (_handle, app_entity) = open_app(cx, history, None);
        let ws = temp_dir("load-fail-reload");
        let foo = ws.join("foo");
        fs::create_dir_all(&foo).unwrap();
        project_model::create_workspace_files(&ws).unwrap();
        fs::write(
            project_model::files::solutions_path(&ws),
            app_core::serde_json::json!([{"type": "simple", "path": foo}]).to_string(),
        )
        .unwrap();
        app_entity.update(cx, |app, cx| app.begin_open(ws.clone(), cx));
        wait_startup_settled(
            cx,
            &app_entity,
            |app| app.domains.workspace_of(None).workspace.is_some(),
            "首次打开落定",
        );
        cx.update(|cx| {
            let app = app_entity.read(cx);
            assert_eq!(
                app.domains.tree_view(None,).unwrap().tree().projects.len(),
                1
            );
        });

        // 显式 reload: solutions 改为 [合法 foo, 死 path] → MissingPath
        let dead = ws.join("nope-never");
        fs::write(
            project_model::files::solutions_path(&ws),
            app_core::serde_json::json!([
                {"type": "simple", "path": foo},
                {"type": "simple", "path": dead}
            ])
            .to_string(),
        )
        .unwrap();
        app_entity.update(cx, |app, cx| app.begin_open(ws.clone(), cx));
        wait_startup_settled(
            cx,
            &app_entity,
            |app| app.domains.workspace_of(None).open_failure.is_some(),
            "reload 失败应记录 open_failure",
        );
        cx.update(|cx| {
            let app = app_entity.read(cx);
            assert!(
                app.domains
                    .workspace_of(None)
                    .open_failure
                    .as_ref()
                    .is_some_and(|m| m.contains("solution path does not exist")),
                "失败文案点名死 path: {:?}",
                app.domains.workspace_of(None).open_failure
            );
            app.domains
                .workspace_of(None)
                .workspace
                .as_ref()
                .expect("旧工作区保留 (失败不缓存部分树)");
            let t = app.domains.tree_view(None).expect("旧镜像保留");
            assert_eq!(
                t.tree().projects.len(),
                1,
                "旧状态原样保留 — 无部分树 (不 2 不 0)"
            );
        });
    }

    /// add-solution → 增量注册, 新项目行无重启出现 (spec: register
    /// incrementally … without restarting)。
    #[gpui::gpui_kit::test]
    fn add_solution_registers_project_incrementally(cx: &mut TestAppContext) {
        let history = fresh_history_path();
        let (_handle, app_entity) = open_app(cx, history, None);
        let ws = temp_dir("reg-add");
        project_model::create_workspace_files(&ws).unwrap();
        app_entity.update(cx, |app, cx| app.begin_open(ws.clone(), cx));
        // task 2.8 (D23): 编排顺泵走 —— 等待助手代泵, 断言原样
        wait_startup_settled(
            cx,
            &app_entity,
            |app| {
                app.domains.workspace_of(None).workspace.is_some()
                    || app.domains.workspace_of(None).open_failure.is_some()
            },
            "begin_open 落定",
        );
        // 零 solution → 空视图
        cx.update(|cx| {
            let app = app_entity.read(cx);
            assert_eq!(asset_state(app), AssetState::Empty);
        });

        let pdir = ws.join("bar");
        fs::create_dir_all(&pdir).unwrap();
        fs::write(pdir.join("main.rs"), "x").unwrap();
        // 5.2: create 走 ask (picker 之后的发送点), 回执/树变更经泵消费
        app_entity.update(cx, |app, cx| {
            app.request_create_solution_at(pdir.clone(), true, true, cx)
        });
        wait_sol_settled(
            cx,
            &app_entity,
            |app| {
                app.domains
                    .tree_view(None)
                    .is_some_and(|t| t.tree().projects.iter().any(|p| p.root == pdir))
            },
            "create 落定",
        );
        // 注册与枚举走总线 → 泵到镜像真的落树 (旧 manager 是同步的)
        wait_asset_settled(
            cx,
            &app_entity,
            |state| matches!(state, AssetState::Forest { .. }),
            "增量注册后落树",
        );
        cx.update(|cx| {
            let app = app_entity.read(cx);
            let view = asset_state(app);
            let AssetState::Forest { nodes, .. } = &view else {
                panic!("增量注册后应落树, got {view:?}")
            };
            assert_eq!(nodes.len(), 1);
            assert_eq!(nodes[0].id, project_id(&pdir));
        });
    }

    /// 切换工作区 → 注册集整体替换, 旧项目行无残留 (spec: Workspace
    /// switch replaces the registration … no stale rows)。
    #[gpui::gpui_kit::test]
    fn switching_workspace_replaces_registration(cx: &mut TestAppContext) {
        let history = fresh_history_path();
        let (_handle, app_entity) = open_app(cx, history, None);
        let ws1 = temp_dir("reg-switch-1");
        let one = ws1.join("one");
        fs::create_dir_all(&one).unwrap();
        project_model::create_workspace_files(&ws1).unwrap();
        fs::write(
            project_model::files::solutions_path(&ws1),
            app_core::serde_json::json!([{"type": "simple", "path": one}]).to_string(),
        )
        .unwrap();
        let ws2 = temp_dir("reg-switch-2");
        let two = ws2.join("two");
        fs::create_dir_all(&two).unwrap();
        project_model::create_workspace_files(&ws2).unwrap();
        fs::write(
            project_model::files::solutions_path(&ws2),
            app_core::serde_json::json!([{"type": "simple", "path": two}]).to_string(),
        )
        .unwrap();

        app_entity.update(cx, |app, cx| app.begin_open(ws1, cx));
        wait_asset_settled(
            cx,
            &app_entity,
            |state| matches!(state, AssetState::Forest { nodes } if nodes.iter().any(|n| n.id == project_id(&one))),
            "ws1 落树",
        );
        cx.update(|cx| {
            let app = app_entity.read(cx);
            let AssetState::Forest { nodes, .. } = asset_state(app) else {
                panic!("ws1 应落树")
            };
            assert_eq!(nodes[0].id, project_id(&one));
        });

        app_entity.update(cx, |app, cx| app.begin_open(ws2.clone(), cx));
        // 等「只剩 ws2 的注册」—— 仅等 Forest 会被 ws1 的旧树满足
        wait_asset_settled(
            cx,
            &app_entity,
            |state| {
                matches!(state, AssetState::Forest { nodes }
                if nodes.len() == 1 && nodes[0].id == project_id(&two))
            },
            "ws2 替换落树",
        );
        cx.update(|cx| {
            let app = app_entity.read(cx);
            assert_eq!(
                app.domains
                    .workspace_of(None)
                    .workspace
                    .as_ref()
                    .unwrap()
                    .path,
                ws2
            );
            let AssetState::Forest { nodes, .. } = asset_state(app) else {
                panic!("ws2 应落树")
            };
            assert_eq!(nodes.len(), 1, "只剩 ws2 的注册");
            assert_eq!(nodes[0].id, project_id(&two));
            assert!(
                !nodes.iter().any(|n| n.id == project_id(&one)),
                "旧项目行不得残留"
            );
        });
    }

    /// 3.4 (B2): 切换工作区 → 清场关停旧工作区的全部会话。
    ///
    /// **端到端钉投递路径** —— 既有 `switching_workspace_replaces_registration`
    /// 虽走到清场分支, 但全程未建会话 (发 0 条), 清场行为无人钉。这里建两个
    /// 真实会话再切走, 断言 (a) 旧 id 从投影消失 (agent 真关了会话并回推
    /// 投影消失), (b) 每个 id 恰发一条 close 命令 → sessions 域 (typed
    /// 命令口 op_sends 计数)。
    #[gpui::gpui_kit::test]
    fn switching_workspace_clears_old_sessions(cx: &mut TestAppContext) {
        use agent_subsystem::contract::SessionStatus;

        let history = fresh_history_path();
        let (_handle, app_entity) = open_app(cx, history, None);

        // 两个合法空工作区 (marker + `[]` solutions)
        let ws1 = temp_dir("clear-old-1");
        let ws2 = temp_dir("clear-old-2");
        project_model::create_workspace_files(&ws1).unwrap();
        project_model::create_workspace_files(&ws2).unwrap();

        // 首开 ws1: 此前 `vm.workspace` 为 None → 不触发清场
        app_entity.update(cx, |app, cx| app.begin_open(ws1.clone(), cx));
        wait_startup_settled(
            cx,
            &app_entity,
            |app| app.domains.workspace_of(None).workspace.is_some(),
            "ws1 打开",
        );

        // ws1 下建两个**真实**会话 (经服务创建 —— 服务投影是 sessions_view
        // 的唯一写者, 直写字段会被冷启动/事件投影覆盖)。
        let old_ids = test_sessions::inject_view(
            cx,
            &app_entity,
            vec![
                (ws1.clone(), "pi-1".into(), SessionStatus::Running),
                (ws1.clone(), "pi-2".into(), SessionStatus::Running),
            ],
            None,
        );
        assert_eq!(old_ids.len(), 2, "两会话创建");
        let seeded = cx.update(|cx| {
            app_entity
                .read(cx)
                .domains
                .sessions_view()
                .map(|v| v.sessions.len())
                .unwrap_or_default()
        });
        assert_eq!(seeded, 2, "两会话入投影");

        // 切到 ws2 → `commit_open` 检出 `vm.workspace == Some(ws1)` → 清场
        // (b) 的投递计数基线: typed 通路 = sessions 域命令口 op_sends
        let close_before =
            cx.update(|cx| app_entity.read(cx).domains.sessions.counters().close_sends);
        app_entity.update(cx, |app, cx| app.begin_open(ws2.clone(), cx));
        wait_startup_settled(
            cx,
            &app_entity,
            |app| {
                app.domains
                    .workspace_of(None)
                    .workspace
                    .as_ref()
                    .is_some_and(|w| w.path == ws2)
            },
            "ws2 打开 (清场触发)",
        );

        // (a) 旧 id 必须从投影消失 —— 会话被真关掉
        wait_startup_settled(
            cx,
            &app_entity,
            |app| {
                app.domains
                    .sessions_view()
                    .is_some_and(|v| v.sessions.iter().all(|s| !old_ids.contains(&s.id)))
            },
            "清场后旧会话从投影消失",
        );

        // (b) 每个 id 恰发一条 close 命令 → sessions 域 (typed 通路的投递
        // 计数, 断言期望值 2 零改写)。
        let close_after =
            cx.update(|cx| app_entity.read(cx).domains.sessions.counters().close_sends);
        assert_eq!(
            close_after - close_before,
            2,
            "每个旧会话恰发一条 close 命令 → agent"
        );
    }

    /// change solution-git-worktree 5.1 + agent-worktree-sessions D2:
    /// delete-worktree 会话前置门 = **删前清场** —— 属主 project 或
    /// worktree 根下有**任何状态**（含 Exited）的会话即拦、零消息发出、
    /// notice 点名；无任何会话才放行。
    #[gpui::gpui_kit::test]
    fn worktree_delete_gated_by_any_session(cx: &mut TestAppContext) {
        use agent_subsystem::contract::{SessionId, SessionInfo, SessionStatus, SessionView};
        use workspace_subsystem::ACTION_DELETE_WORKTREE;

        let history = fresh_history_path();
        let (_handle, app_entity) = open_app(cx, history, None);
        cx.run_until_parked();

        // 假路径即可 —— 门只比对字符串 (canonicalize 失败回退原值), 不碰盘
        let proj_root = std::env::temp_dir().join(format!("wt-gate-proj-{}", std::process::id()));
        let wt_path = proj_root.join(".balabala.worktrees").join("feat");
        let mk_sessions = |root: &std::path::Path, name: &str, status: SessionStatus| SessionView {
            sessions: std::sync::Arc::from(vec![SessionInfo {
                id: SessionId(42),
                name: name.into(),
                display_name: None,
                location: agent_subsystem::contract::SessionLocation::from_working_dir(
                    root.to_path_buf(),
                ),
                status,
                busy: false,
            }]),
            active: None,
        };

        // 树镜像: project 带一个 worktree 层 (门的属主解析源)
        app_entity.update(cx, |app, _cx| {
            inject_test_workspace(app, "wt-gate");
            use workspace_subsystem::{
                ProjectDesc, ProjectNode, SolutionItem, SolutionNode, TreeSnapshot, WorktreeNode,
            };
            app.domains.set_tree_view_for_test(TreeSnapshot {
                solutions: std::sync::Arc::from(vec![SolutionItem::Simple {
                    name: (proj_root.clone())
                        .file_name()
                        .map(|s| s.to_string_lossy().into_owned())
                        .unwrap_or_default(),
                    paths: vec![proj_root.clone()],
                    register_to_asset_manager: true,
                    git_enabled: true,
                }]),
                hierarchy: std::sync::Arc::from(vec![SolutionNode {
                    item: SolutionItem::Simple {
                        name: (proj_root.clone())
                            .file_name()
                            .map(|s| s.to_string_lossy().into_owned())
                            .unwrap_or_default(),
                        paths: vec![proj_root.clone()],
                        register_to_asset_manager: true,
                        git_enabled: true,
                    },
                    projects: std::sync::Arc::from(vec![ProjectNode {
                        desc: ProjectDesc {
                            name: "proj".into(),
                            root: proj_root.clone(),
                            is_git: true,
                        },
                        worktrees: std::sync::Arc::from(vec![WorktreeNode {
                            path: wt_path.clone(),
                            branch: Some("feat".into()),
                            actions: workspace_subsystem::worktree_actions(),
                        }]),
                        actions: workspace_subsystem::project_actions(&[]),
                    }]),
                    actions: std::sync::Arc::from([]),
                }]),
            });
            app.domains
                .workspace
                .set_workspace_for_test(Some(Workspace::new(proj_root.clone())));
        });

        // 态1: 属主 project 有 Running 会话 → 拦下 (原语义保持)
        crate::view::test_kit::dismiss_notices(cx, &app_entity); // 换场清场
        app_entity.update(cx, |app, cx| {
            app.domains.set_sessions_view_for_test(mk_sessions(
                &proj_root,
                "pi-1",
                SessionStatus::Running,
            ));
            app.invoke_solution_action(
                &wt_path.to_string_lossy(),
                ACTION_DELETE_WORKTREE,
                "删除 worktree",
                None,
                cx,
            );
        });
        let notice = crate::view::test_kit::wait_notice(
            cx,
            &app_entity,
            |n| n.contains("删除 worktree") && n.contains("pi-1"),
            "Running 应拦下并出通知框",
        );
        cx.update(|cx| {
            let app = app_entity.read(cx);
            assert!(notice.contains("删除 worktree"), "通知框点名动作: {notice}");
            assert!(notice.contains("pi-1"), "通知框点名阻塞会话: {notice}");
            assert_eq!(
                app.domains.workspace.counters().op_sends,
                0,
                "拦下时必须零消息发出 (不碰服务)"
            );
        });

        // 态2: 同 project 会话已 Exited → 也拦 (D2 任何状态) + 文案中性化
        crate::view::test_kit::dismiss_notices(cx, &app_entity); // 换场清场
        app_entity.update(cx, |app, cx| {
            app.domains.set_sessions_view_for_test(mk_sessions(
                &proj_root,
                "pi-1",
                SessionStatus::Exited,
            ));
            app.invoke_solution_action(
                &wt_path.to_string_lossy(),
                ACTION_DELETE_WORKTREE,
                "删除 worktree",
                None,
                cx,
            );
        });
        let notice = crate::view::test_kit::wait_notice(
            cx,
            &app_entity,
            |n| n.contains("pi-1"),
            "project 根 Exited 也拦",
        );
        cx.update(|cx| {
            let app = app_entity.read(cx);
            assert!(notice.contains("pi-1"), "点名: {notice}");
            assert!(
                !notice.contains("运行中"),
                "文案已中性化 (任何状态): {notice}"
            );
            assert_eq!(
                app.domains.workspace.counters().op_sends,
                0,
                "Exited 同样零消息"
            );
        });

        // 态3: wt 根会话 Exited → 也拦 (点名; spec: Exited in the worktree)
        crate::view::test_kit::dismiss_notices(cx, &app_entity); // 换场清场
        app_entity.update(cx, |app, cx| {
            app.domains.set_sessions_view_for_test(mk_sessions(
                &wt_path,
                "feat/pi-1",
                SessionStatus::Exited,
            ));
            app.invoke_solution_action(
                &wt_path.to_string_lossy(),
                ACTION_DELETE_WORKTREE,
                "删除 worktree",
                None,
                cx,
            );
        });
        let notice = crate::view::test_kit::wait_notice(
            cx,
            &app_entity,
            |n| n.contains("feat/pi-1"),
            "wt 根 Exited 也拦",
        );
        cx.update(|cx| {
            let app = app_entity.read(cx);
            assert!(notice.contains("feat/pi-1"), "点名 wt 会话: {notice}");
            assert_eq!(
                app.domains.workspace.counters().op_sends,
                0,
                "wt 根同样零消息"
            );
        });

        // 态4: 无任何会话 → 放行 (消息真的发出; spec: Clean idle)
        crate::view::test_kit::dismiss_notices(cx, &app_entity); // 换场清场
        app_entity.update(cx, |app, cx| {
            app.domains.set_sessions_view_for_test(SessionView {
                sessions: std::sync::Arc::from(vec![]),
                active: None,
            });
            app.invoke_solution_action(
                &wt_path.to_string_lossy(),
                ACTION_DELETE_WORKTREE,
                "删除 worktree",
                None,
                cx,
            );
        });
        cx.run_until_parked();
        cx.update(|cx| {
            let app = app_entity.read(cx);
            assert_eq!(
                app.domains.workspace.counters().op_sends,
                1,
                "无会话放行 → 消息发出"
            );
            assert!(
                crate::view::test_kit::notice_text(app, cx).is_none(),
                "放行路径不在 view 层出通知框"
            );
        });
    }

    /// change `migrate-notice-to-notice-subsystem` 6.2 样本③ / design D1：
    /// B2 门拒（目标仓下有 agent 会话）→ **居中 `NoticeError` 卡**（留
    /// dialog：无回执、需手动点「关闭」），且门拒文案**不落** notice 域 ——
    /// 与右下角提示条的 37 点分派相对（注：仓内唯一带此门的 worktree 动作
    /// 是「删除 worktree」，`git.pull` 无会话门）。
    #[gpui::gpui_kit::test]
    fn worktree_gate_rejection_opens_centered_notice_error(cx: &mut TestAppContext) {
        use agent_subsystem::contract::{SessionId, SessionInfo, SessionStatus, SessionView};
        use std::time::Duration;
        use workspace_subsystem::ACTION_DELETE_WORKTREE;

        let history = fresh_history_path();
        let (_handle, app_entity) = open_app(cx, history, None);
        cx.run_until_parked();

        // 假路径即可 —— 门只比对字符串 (canonicalize 失败回退原值), 不碰盘
        let proj_root = std::env::temp_dir().join(format!("wt-gate-card-{}", std::process::id()));
        let wt_path = proj_root.join(".balabala.worktrees").join("feat");

        // 树镜像: project 带 worktree 层 (门的属主解析源) + 会话投影命中
        app_entity.update(cx, |app, _cx| {
            inject_test_workspace(app, "wt-gate-card");
            use workspace_subsystem::{
                ProjectDesc, ProjectNode, SolutionItem, SolutionNode, TreeSnapshot, WorktreeNode,
            };
            let name = proj_root
                .file_name()
                .map(|s| s.to_string_lossy().into_owned())
                .unwrap_or_default();
            let item = SolutionItem::Simple {
                name: name.clone(),
                paths: vec![proj_root.clone()],
                register_to_asset_manager: true,
                git_enabled: true,
            };
            app.domains.set_tree_view_for_test(TreeSnapshot {
                solutions: std::sync::Arc::from(vec![item.clone()]),
                hierarchy: std::sync::Arc::from(vec![SolutionNode {
                    item,
                    projects: std::sync::Arc::from(vec![ProjectNode {
                        desc: ProjectDesc {
                            name: "proj".into(),
                            root: proj_root.clone(),
                            is_git: true,
                        },
                        worktrees: std::sync::Arc::from(vec![WorktreeNode {
                            path: wt_path.clone(),
                            branch: Some("feat".into()),
                            actions: workspace_subsystem::worktree_actions(),
                        }]),
                        actions: workspace_subsystem::project_actions(&[]),
                    }]),
                    actions: std::sync::Arc::from([]),
                }]),
            });
            app.domains
                .workspace
                .set_workspace_for_test(Some(Workspace::new(proj_root.clone())));
            app.domains.set_sessions_view_for_test(SessionView {
                sessions: std::sync::Arc::from(vec![SessionInfo {
                    id: SessionId(42),
                    name: "pi-1".into(),
                    display_name: None,
                    location: agent_subsystem::contract::SessionLocation::from_working_dir(
                        proj_root.clone(),
                    ),
                    status: SessionStatus::Running,
                    busy: false,
                }]),
                active: None,
            });
        });

        // invoke 被门拒 → notify_dialog → 居中 NoticeError 卡 (不发消息)
        app_entity.update(cx, |app, cx| {
            app.invoke_solution_action(
                &wt_path.to_string_lossy(),
                ACTION_DELETE_WORKTREE,
                "删除 worktree",
                None,
                cx,
            );
        });

        // 等 dialog 单槽上屏 (泵拍驱动; 真实线程 VM 落效果 → 墙钟轮询)
        let deadline = Instant::now() + Duration::from_secs(5);
        let spec = loop {
            cx.executor().advance_clock(Duration::from_millis(
                crate::app::DIALOG_WAKE_INTERVAL_MS + 5,
            ));
            cx.run_until_parked();
            app_entity.update(cx, |app, cx| app.poll_sessions(cx));
            let hit = cx.update(|c| {
                app_entity
                    .read(c)
                    .dialog_view
                    .read(c)
                    .frame()
                    .map(|f| f.spec.clone())
            });
            if let Some(spec) = hit {
                break spec;
            }
            assert!(Instant::now() < deadline, "门拒错误卡未上屏");
            std::thread::sleep(Duration::from_millis(3));
        };
        match spec {
            dialog_subsystem::DialogSpec::NoticeError { title, message } => {
                assert_eq!(title, "操作失败", "B1/B2 卡标题不变");
                assert!(
                    message.contains("下有 agent 会话"),
                    "点名门拒理由: {message}"
                );
                assert!(message.contains("删除 worktree"), "点名动作: {message}");
                assert!(
                    !dialog_subsystem::DialogSpec::NoticeError { title, message }.needs_feedback(),
                    "错误卡无回执 (需手动点关闭)"
                );
            }
            other => panic!("门拒应为居中 NoticeError 卡: {other:?}"),
        }
        // 分派对面: 门拒文案不得落 notice 提示条 (右下角归 37 点)
        cx.update(|c| {
            let a = app_entity.read(c);
            let leaked = a.domains.notice.peek_effects().iter().any(|e| {
                matches!(e, notice_subsystem::Effect::Show { spec, .. }
                    if spec.message.contains("下有 agent 会话"))
            });
            assert!(!leaked, "门拒不得同时落 notice 提示条");
        });
        let _ = std::fs::remove_dir_all(&proj_root);
    }

    /// change solution-git-worktree 5.3: hierarchy 第三层渲染 ——
    /// 有 worktree 的 project 展开见行、无 worktree 的 project 层为空。
    #[gpui::gpui_kit::test]
    fn workspace_overview_renders_worktree_rows(cx: &mut TestAppContext) {
        use workspace_subsystem::{
            ProjectDesc, ProjectNode, SolutionItem, SolutionNode, TreeSnapshot, WorktreeNode,
        };

        let history = fresh_history_path();
        let (handle, app_entity) = open_app(cx, history, None);
        cx.run_until_parked();

        let ws_path = std::env::temp_dir().join(format!("wt-rows-{}", std::process::id()));
        let with_wt = ws_path.join("with-wt");
        let without_wt = ws_path.join("without-wt");
        let wt_path = ws_path.join(".balabala.worktrees").join("feat");

        app_entity.update(cx, |app, cx| {
            inject_test_workspace(app, "wt-rows");
            let mk_project = |root: std::path::PathBuf, wts: Vec<WorktreeNode>| ProjectNode {
                desc: ProjectDesc {
                    name: root
                        .file_name()
                        .map(|s| s.to_string_lossy().into_owned())
                        .unwrap_or_default(),
                    root,
                    is_git: true,
                },
                worktrees: wts.into(),
                actions: workspace_subsystem::project_actions(&[]),
            };
            app.domains.set_tree_view_for_test(TreeSnapshot {
                solutions: std::sync::Arc::from(vec![SolutionItem::Simple {
                    name: (ws_path.clone())
                        .file_name()
                        .map(|s| s.to_string_lossy().into_owned())
                        .unwrap_or_default(),
                    paths: vec![ws_path.clone()],
                    register_to_asset_manager: true,
                    git_enabled: true,
                }]),
                hierarchy: std::sync::Arc::from(vec![SolutionNode {
                    item: SolutionItem::Simple {
                        name: (ws_path.clone())
                            .file_name()
                            .map(|s| s.to_string_lossy().into_owned())
                            .unwrap_or_default(),
                        paths: vec![ws_path.clone()],
                        register_to_asset_manager: true,
                        git_enabled: true,
                    },
                    projects: std::sync::Arc::from(vec![
                        mk_project(
                            with_wt.clone(),
                            vec![WorktreeNode {
                                path: wt_path.clone(),
                                branch: Some("feat".into()),
                                actions: workspace_subsystem::worktree_actions(),
                            }],
                        ),
                        mk_project(without_wt.clone(), vec![]),
                    ]),
                    actions: std::sync::Arc::from([]),
                }]),
            });
            app.domains
                .workspace
                .set_workspace_for_test(Some(Workspace::new(ws_path.clone())));
            app.workspace_overview.update(cx, |_, cx| cx.notify());
        });
        cx.run_until_parked();

        // 有 worktree 的 project: 展开见行 (文本 + 元素 id 锚点)
        let texts = render_texts(handle, cx);
        assert!(
            texts.iter().any(|t| t == "feat"),
            "worktree 行应渲染分支名, 实际: {texts:?}"
        );
        let wt_ids = cx
            .update_window(handle, |_, window, cx| {
                use gpui::gpui_kit::test::TestQueryExt;
                window.render_frame(cx);
                window
                    .elements()
                    .iter()
                    .filter_map(|e| e.path().last().map(|id| id.to_string()))
                    .filter(|id| id.starts_with("worktree-name-"))
                    .collect::<Vec<_>>()
            })
            .expect("update window");
        assert_eq!(
            wt_ids.len(),
            1,
            "快照只有一个 worktree → 恰好一行, 实际: {wt_ids:?}"
        );
        assert!(
            wt_ids[0].contains(&wt_path.display().to_string()),
            "行 id 锚 worktree 裸路径: {}",
            wt_ids[0]
        );

        // 无 worktree 的 project: 层为空 —— 全部 worktree 行只属于有树的
        // 那个 project (上面已断言总数 == 1), 且 without_wt 下无任何行
        assert!(
            !wt_ids
                .iter()
                .any(|id| id.contains(&without_wt.display().to_string())),
            "无 worktree 的 project 不得有 worktree 行: {wt_ids:?}"
        );
    }

    /// change agent-worktree-sessions 1.3 (spec: Worktree session creation
    /// 场景 First session / Empty worktree layer renders no button):
    /// wt 行后紧跟其 agent 行; 会话入口在两类节点的右键菜单里。
    #[gpui::gpui_kit::test]
    fn worktree_row_renders_sessions_and_declares_session_entries(cx: &mut TestAppContext) {
        use workspace_subsystem::{
            ProjectDesc, ProjectNode, SolutionItem, SolutionNode, TreeSnapshot, WorktreeNode,
        };

        let history = fresh_history_path();
        let (handle, app_entity) = open_app(cx, history, None);
        cx.run_until_parked();

        let ws_path = std::env::temp_dir().join(format!("wt-children-{}", std::process::id()));
        let with_wt = ws_path.join("with-wt");
        let without_wt = ws_path.join("without-wt");
        let wt_path = ws_path.join(".balabala.worktrees").join("feat");

        app_entity.update(cx, |app, cx| {
            inject_test_workspace(app, "wt-children");
            let mk_project = |root: std::path::PathBuf, wts: Vec<WorktreeNode>| ProjectNode {
                desc: ProjectDesc {
                    name: root
                        .file_name()
                        .map(|s| s.to_string_lossy().into_owned())
                        .unwrap_or_default(),
                    root,
                    is_git: true,
                },
                worktrees: wts.into(),
                actions: workspace_subsystem::project_actions(&[]),
            };
            app.domains.set_tree_view_for_test(TreeSnapshot {
                solutions: std::sync::Arc::from(vec![SolutionItem::Simple {
                    name: (ws_path.clone())
                        .file_name()
                        .map(|s| s.to_string_lossy().into_owned())
                        .unwrap_or_default(),
                    paths: vec![ws_path.clone()],
                    register_to_asset_manager: true,
                    git_enabled: true,
                }]),
                hierarchy: std::sync::Arc::from(vec![SolutionNode {
                    item: SolutionItem::Simple {
                        name: (ws_path.clone())
                            .file_name()
                            .map(|s| s.to_string_lossy().into_owned())
                            .unwrap_or_default(),
                        paths: vec![ws_path.clone()],
                        register_to_asset_manager: true,
                        git_enabled: true,
                    },
                    projects: std::sync::Arc::from(vec![
                        mk_project(
                            with_wt.clone(),
                            vec![WorktreeNode {
                                path: wt_path.clone(),
                                branch: Some("feat".into()),
                                actions: workspace_subsystem::worktree_actions(),
                            }],
                        ),
                        mk_project(without_wt.clone(), vec![]),
                    ]),
                    actions: std::sync::Arc::from([]),
                }]),
            });
            app.domains
                .workspace
                .set_workspace_for_test(Some(Workspace::new(ws_path.clone())));
            // 两层各一会话 (直设投影缝, 同 worktree_delete 门测试)
            use agent_subsystem::contract::{SessionId, SessionInfo, SessionStatus, SessionView};
            app.domains.set_sessions_view_for_test(SessionView {
                sessions: std::sync::Arc::from(vec![
                    SessionInfo {
                        id: SessionId(1),
                        name: "feat/pi-1".into(),
                        display_name: None,
                        location: agent_subsystem::contract::SessionLocation::from_working_dir(
                            wt_path.clone(),
                        ),
                        status: SessionStatus::Running,
                        busy: false,
                    },
                    SessionInfo {
                        id: SessionId(2),
                        name: "with-wt/pi-1".into(),
                        display_name: None,
                        location: agent_subsystem::contract::SessionLocation::from_working_dir(
                            with_wt.clone(),
                        ),
                        status: SessionStatus::Running,
                        busy: false,
                    },
                ]),
                active: None,
            });
            app.workspace_overview.update(cx, |_, cx| cx.notify());
        });
        cx.run_until_parked();

        // change `agent-launch-trust-menu` 5.1: 行内创建按钮已删 ——
        // 任何位置都不得再出现该文本 (spec: no button remains anywhere)。
        let texts = render_texts(handle, cx);
        assert!(
            !texts.iter().any(|t| t == "+ agent"),
            "会话入口不再以按钮渲染: {texts:?}"
        );

        // 顺序断言走元素 id 序 (agent 行无 test_text, texts() 看不见)
        let ids = cx
            .update_window(handle, |_, window, cx| {
                use gpui::gpui_kit::test::TestQueryExt;
                window.render_frame(cx);
                window
                    .elements()
                    .iter()
                    .filter_map(|e| e.path().last().map(|id| id.to_string()))
                    .collect::<Vec<_>>()
            })
            .expect("update window");
        let pos = |pref: &str| {
            ids.iter()
                .position(|i| i.starts_with(pref))
                .unwrap_or_else(|| panic!("应有锚点 {pref}, 实际: {ids:?}"))
        };
        let w = pos(&format!("worktree-name-{}", wt_path.display()));
        let a1 = pos("agent-name-1"); // wt 会话 (id=1)
        let a2 = pos("agent-name-2"); // project 会话 (id=2)
        let first_without_wt = pos(&format!("project-name-{}", without_wt.display()));
        assert!(a2 < w, "project 会话先于 worktree 行 (冒烟定序): {ids:?}");
        assert!(w < a1, "wt 行 → wt 会话 顺序: {ids:?}");
        assert!(
            a1 < first_without_wt,
            "with-wt 全段先于 without-wt 段: {ids:?}"
        );
        assert_eq!(
            ids.iter()
                .filter(|i| i.starts_with("worktree-name-"))
                .count(),
            1,
            "空 wt 层无 wt 行: {ids:?}"
        );

        // 会话入口改由**菜单**承载: 两类节点都列出单入口, label 归服务。
        for (what, row_id) in [
            ("project", format!("project-name-{}", with_wt.display())),
            ("worktree", format!("worktree-name-{}", wt_path.display())),
        ] {
            let labels = menu_labels(handle, row_id, cx);
            assert!(
                labels.iter().any(|l| l == "+ agent"),
                "{what} 行菜单缺单会话入口, 实际: {labels:?}"
            );
            assert!(
                !labels.iter().any(|l| l.contains("trust")),
                "{what} 行菜单不应再有 trust 入口: {labels:?}"
            );
        }
    }

    /// change agent-worktree-sessions 2.1 (spec: Cwd equals worktree path
    /// + Worktree session creation 场景 First session); change
    /// `agent-launch-trust-menu` 5.1: 入口由行内按钮改为 wt 行右键菜单项 ——
    /// 点 wt 行菜单的会话入口
    /// → CreateReq{root=wt.path} → 会话 project_root=wt、成为 active、
    /// 中心 pane 切入，且 stub 真 spawn 的 pwd.txt 实证 cwd = wt 目录。
    #[gpui::gpui_kit::test]
    fn worktree_menu_entry_creates_session_with_worktree_root(cx: &mut TestAppContext) {
        // 组件归约泵跨线程唤醒 gpui 前台任务（上游 `cfg(test)` 对依赖方不
        // 生效）——官方 I/O 测试语义, 见 embed_attach_mounts_component 同注。
        cx.executor().allow_parking();
        let history = fresh_history_path();
        let (handle, app_entity) = open_app(cx, history, None);
        cx.run_until_parked();

        let full = app_entity.update(cx, |app, _cx| inject_test_workspace(app, "wt-click"));
        let proj_root = std::path::PathBuf::from(&full);
        let wt_dir = proj_root.join(".balabala.worktrees").join("feat");
        fs::create_dir_all(&wt_dir).unwrap();

        // 树加 worktree 层 (inject 的树无层 → 覆盖注入)
        app_entity.update(cx, |app, cx| {
            use workspace_subsystem::{
                ProjectDesc, ProjectNode, SolutionItem, SolutionNode, TreeSnapshot, WorktreeNode,
            };
            app.domains.set_tree_view_for_test(TreeSnapshot {
                solutions: std::sync::Arc::from(vec![SolutionItem::Simple {
                    name: (proj_root.clone())
                        .file_name()
                        .map(|s| s.to_string_lossy().into_owned())
                        .unwrap_or_default(),
                    paths: vec![proj_root.clone()],
                    register_to_asset_manager: true,
                    git_enabled: false,
                }]),
                hierarchy: std::sync::Arc::from(vec![SolutionNode {
                    item: SolutionItem::Simple {
                        name: (proj_root.clone())
                            .file_name()
                            .map(|s| s.to_string_lossy().into_owned())
                            .unwrap_or_default(),
                        paths: vec![proj_root.clone()],
                        register_to_asset_manager: true,
                        git_enabled: false,
                    },
                    projects: std::sync::Arc::from(vec![ProjectNode {
                        desc: ProjectDesc {
                            name: proj_root
                                .file_name()
                                .map(|s| s.to_string_lossy().into_owned())
                                .unwrap_or_default(),
                            root: proj_root.clone(),
                            is_git: false,
                        },
                        worktrees: std::sync::Arc::from(vec![WorktreeNode {
                            path: wt_dir.clone(),
                            branch: Some("feat".into()),
                            actions: workspace_subsystem::worktree_actions(),
                        }]),
                        actions: workspace_subsystem::project_actions(&[]),
                    }]),
                    actions: std::sync::Arc::from([]),
                }]),
            });
            app.workspace_overview.update(cx, |_, cx| cx.notify());
        });
        cx.run_until_parked();

        // 真 spawn: .rpc_bin 标记在 wt 目录 → 工厂真 spawn stub (cwd = wt)。
        // embed-gpui-agent-terminal group4: 旧 `.pi_bin` embed 后端已删,
        // 真 spawn 通路 = `.rpc_bin` (RpcSession, 同一 fake-pi 夹具)。
        let stub_dir = temp_dir("wt-click-stub");
        let stub = write_stub(&stub_dir);
        fs::write(wt_dir.join(".rpc_bin"), stub.to_str().unwrap()).unwrap();

        // 右键 wt 行 → 点会话单入口 (载荷 = 行自身裸路径 = wt)
        click_menu_item(
            handle,
            format!("worktree-name-{}", wt_dir.display()),
            "+ agent",
            cx,
        );
        // 模板选择框：确认 Default
        let picker_deadline = std::time::Instant::now() + std::time::Duration::from_secs(5);
        loop {
            cx.run_until_parked();
            app_entity.update(cx, |app, cx| app.poll_sessions(cx));
            if test_sessions::confirm_template_picker(
                cx,
                &app_entity,
                agent_subsystem::contract::TemplateId::DEFAULT,
            ) {
                break;
            }
            assert!(
                std::time::Instant::now() < picker_deadline,
                "模板选择框未出现 (wt)"
            );
            std::thread::sleep(std::time::Duration::from_millis(5));
        }

        // 等回执落投影 (同 create_session 泵法: run_until_parked + 手动 poll)
        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(5);
        let id = loop {
            cx.run_until_parked();
            app_entity.update(cx, |app, cx| app.poll_sessions(cx));
            let found = app_entity.read_with(cx, |app, _| {
                app.domains.sessions_view().and_then(|v| {
                    v.sessions
                        .iter()
                        .find(|s| s.location.working_dir == wt_dir)
                        .map(|s| s.id)
                })
            });
            if let Some(id) = found {
                break id;
            }
            assert!(
                std::time::Instant::now() < deadline,
                "菜单激活会话入口后 wt 会话应创建"
            );
            std::thread::sleep(std::time::Duration::from_millis(5));
        };
        cx.run_until_parked();

        // project_root = wt 路径 + 新建即 active + 命名 = wt 目录末段/pi-1
        let (root_ok, active_ok, name) = app_entity.read_with(cx, |app, _| {
            let v = app.domains.sessions_view().expect("投影应有");
            let s = v
                .sessions
                .iter()
                .find(|s| s.id == id)
                .expect("新会话在投影中");
            (
                s.location.working_dir == wt_dir,
                v.active == Some(id),
                s.name.clone(),
            )
        });
        assert!(root_ok, "会话 root = wt 路径 (cwd 语义)");
        assert!(active_ok, "服务新建即 active");
        assert_eq!(name, "feat/pi-1", "命名 = wt 目录末段/pi-1");

        // cwd 实证: 真 spawn 的 stub 写 pwd.txt = 其 cwd
        let pwd = fs::read_to_string(wt_dir.join("pwd.txt")).expect("stub 应在 cwd 写 pwd.txt");
        let want = std::fs::canonicalize(&wt_dir).unwrap();
        let got = std::fs::canonicalize(pwd.trim()).unwrap();
        assert_eq!(got, want, "pi 进程 cwd 应为 wt 目录: {pwd:?}");

        // 中心 pane 切入: 状态栏显示 active 会话的 root (wt 路径)
        let texts = render_texts(handle, cx);
        assert!(
            texts
                .iter()
                .any(|t| t.contains(&wt_dir.display().to_string())),
            "状态栏应显示 wt 路径, 实际: {texts:?}"
        );
        let row_found = cx
            .update_window(handle, |_, window, _cx| {
                window.try_find(format!("agent-name-{id}")).is_some()
            })
            .expect("update window");
        assert!(row_found, "wt 会话行已渲染");

        let _ = fs::remove_dir_all(&proj_root);
        let _ = fs::remove_dir_all(&stub_dir);
    }

    /// change agent-worktree-sessions 2.2 (spec 场景: Counters are
    /// independent per container + First session in a worktree 的标签):
    /// project 与 wt 各建一会话 → `<proj>/pi-1` 与 `feat/pi-1` 并存、
    /// 互不顶号 (计数按 root 分桶, agent-subsystem 零改动)。
    #[gpui::gpui_kit::test]
    fn worktree_and_project_counters_are_independent(cx: &mut TestAppContext) {
        let history = fresh_history_path();
        let (handle, app_entity) = open_app(cx, history, None);
        cx.run_until_parked();

        let full = app_entity.update(cx, |app, _cx| inject_test_workspace(app, "wt-count"));
        let proj_root = std::path::PathBuf::from(&full);
        let wt_dir = proj_root.join(".balabala.worktrees").join("feat");

        // 树加 worktree 层 (同 2.1 夹具; 计数测试不需真目录/真 spawn)
        app_entity.update(cx, |app, cx| {
            use workspace_subsystem::{
                ProjectDesc, ProjectNode, SolutionItem, SolutionNode, TreeSnapshot, WorktreeNode,
            };
            app.domains.set_tree_view_for_test(TreeSnapshot {
                solutions: std::sync::Arc::from(vec![SolutionItem::Simple {
                    name: (proj_root.clone())
                        .file_name()
                        .map(|s| s.to_string_lossy().into_owned())
                        .unwrap_or_default(),
                    paths: vec![proj_root.clone()],
                    register_to_asset_manager: true,
                    git_enabled: false,
                }]),
                hierarchy: std::sync::Arc::from(vec![SolutionNode {
                    item: SolutionItem::Simple {
                        name: (proj_root.clone())
                            .file_name()
                            .map(|s| s.to_string_lossy().into_owned())
                            .unwrap_or_default(),
                        paths: vec![proj_root.clone()],
                        register_to_asset_manager: true,
                        git_enabled: false,
                    },
                    projects: std::sync::Arc::from(vec![ProjectNode {
                        desc: ProjectDesc {
                            name: proj_root
                                .file_name()
                                .map(|s| s.to_string_lossy().into_owned())
                                .unwrap_or_default(),
                            root: proj_root.clone(),
                            is_git: false,
                        },
                        worktrees: std::sync::Arc::from(vec![WorktreeNode {
                            path: wt_dir.clone(),
                            branch: Some("feat".into()),
                            actions: workspace_subsystem::worktree_actions(),
                        }]),
                        actions: workspace_subsystem::project_actions(&[]),
                    }]),
                    actions: std::sync::Arc::from([]),
                }]),
            });
            app.workspace_overview.update(cx, |_, cx| cx.notify());
        });
        cx.run_until_parked();

        // 各建一会话 (进程内 TestSession, 零 spawn — 计数与 spawn 无关)
        let (pid_proj, _) = test_sessions::create_session(cx, &app_entity, &proj_root);
        let (pid_wt, _) = test_sessions::create_session(cx, &app_entity, &wt_dir);
        cx.run_until_parked();

        let (name_proj, name_wt) = app_entity.read_with(cx, |app, _| {
            let v = app.domains.sessions_view().expect("投影应有");
            let get = |id| {
                v.sessions
                    .iter()
                    .find(|s| s.id == id)
                    .map(|s| s.name.clone())
                    .expect("会话在投影中")
            };
            (get(pid_proj), get(pid_wt))
        });
        let proj_seg = proj_root
            .file_name()
            .map(|s| s.to_string_lossy().into_owned())
            .unwrap_or_default();
        assert_eq!(name_proj, format!("{proj_seg}/pi-1"), "project 计数从 1 起");
        assert_eq!(
            name_wt, "feat/pi-1",
            "wt 计数独立 — 共用桶会让它变 pi-2: {name_wt}"
        );

        // 两行作为独立项都渲染
        cx.update_window(handle, |_, window, cx| {
            window.render_frame(cx);
            assert!(
                window.try_find(format!("agent-name-{pid_proj}")).is_some(),
                "project 会话行渲染"
            );
            assert!(
                window.try_find(format!("agent-name-{pid_wt}")).is_some(),
                "wt 会话行渲染"
            );
        })
        .expect("update window");
    }
}
