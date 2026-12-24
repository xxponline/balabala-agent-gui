//! 两面板自足冒烟（change workspace-view-crate-move 5.1/5.2；cpp 先例
//! "以面板为根开窗 — 无需 宿主根实体，视图自持窄缝"）。
//!
//! 证明缝面完整：面板离开 `宿主根实体`/`DomainHandles` 可开窗可渲染，
//! 快照/事件/预检/提交全部经桩宿主进出。
//!
//! 显式导入, 不用 glob — 防 `gpui::gpui_kit::*` 把 `#[test]` 解析到
//! `gpui::gpui_kit::test`（cpp/panel_tests 同款教训）。

use std::path::PathBuf;
use std::sync::{Arc, Mutex, MutexGuard};

use gpui::gpui_kit::component::ActiveTheme;
use gpui::gpui_kit::test::TestWindowExt;
use gpui::gpui_kit::{
    AnyWindowHandle, AppContext, Bounds, Entity, Point, TestAppContext, WindowBounds,
    WindowOptions, px, size,
};

use super::solution_config::SolutionConfigPanel;
use super::{SidebarSnapshot, WorkspaceOverviewPanel};
use crate::contract::{ACTION_AGENT_CREATE, SolutionItem, TreeSnapshot};
use crate::vm::{AgentRow, ProjectRow, SolutionRow, WorktreeRow, WsView};
use app_core::vocab::{SessionId, SessionLocation, SessionStatus};

fn lock<T>(m: &Mutex<T>) -> MutexGuard<'_, T> {
    m.lock().unwrap_or_else(|p| p.into_inner())
}

// ---------- 桩宿主: workspace-overview (5.1) ----------

/// 测试用宿主：内存快照 + 记录 dispatch/invoke 转发。
#[derive(Default)]
struct StubOverviewHost {
    /// set 一次, 多帧重放（`SidebarSnapshot: Clone` — 菜单跨帧存活）。
    snapshot: Mutex<Option<SidebarSnapshot>>,
    dispatched: Mutex<Vec<String>>,
    invoked: Mutex<Vec<(String, String, Option<bool>)>>,
}

impl StubOverviewHost {
    fn set_snapshot(&self, snap: SidebarSnapshot) {
        *lock(&self.snapshot) = Some(snap);
    }
}

impl app_core::contract::workspace::WorkspaceVm for StubOverviewHost {
    fn snapshot(&self) -> Arc<app_core::contract::workspace::WorkspaceSnapshot> {
        Arc::new(app_core::contract::workspace::WorkspaceSnapshot {
            workspace: Some(app_core::contract::workspace::Workspace::new(
                PathBuf::from("/ws"),
            )),
            ..Default::default()
        })
    }
    fn sidebar_snapshot(&self) -> Option<SidebarSnapshot> {
        lock(&self.snapshot).clone()
    }
    fn version(&self) -> u64 {
        0
    }
    fn take_effects(&self) -> Vec<app_core::contract::workspace::Effect> {
        Vec::new()
    }
    fn open(&self, _path: PathBuf) -> bool {
        false
    }
    fn op(&self, invoke: crate::contract::ActionInvoke, _label: String) -> bool {
        lock(&self.invoked).push((invoke.node.unwrap_or_default(), invoke.action_id, None));
        true
    }
    fn sessions(&self, _view: app_core::vocab::SessionView) -> bool {
        false
    }
    fn collapse_solution(&self, _id: String, _on: bool) -> bool {
        true
    }
    fn collapse_project(&self, _root: PathBuf, _on: bool) -> bool {
        true
    }
    fn form_start(&self) -> bool {
        true
    }
    fn form_fail(&self, _text: String) -> bool {
        true
    }
    fn form_ok(&self) -> bool {
        true
    }
    fn form_clear_error(&self) -> bool {
        true
    }
    fn consume_successes(&self, _ids: &[String]) -> bool {
        true
    }
}

impl app_core::contract::agent::SessionsVm for StubOverviewHost {
    fn version(&self) -> u64 {
        0
    }
    fn sessions_view(&self) -> Option<Arc<app_core::vocab::SessionView>> {
        None
    }
    fn templates_snapshot(&self) -> Option<app_core::contract::agent::TemplatesSnapshot> {
        None
    }
    fn watch(&self, _subscriber: Arc<dyn app_core::contract::agent::AgentEvents>) -> bool {
        false
    }
    fn take_effects(&self) -> Vec<app_core::contract::agent::Effect> {
        Vec::new()
    }
    fn select(&self, id: SessionId) -> bool {
        lock(&self.dispatched).push(format!("SelectAgent({id:?})"));
        true
    }
    fn begin_create(&self, location: SessionLocation) -> bool {
        lock(&self.dispatched).push(format!("NewAgent({location:?})"));
        true
    }
    fn bind_workspace(&self, _dir: PathBuf) -> bool {
        false
    }
    fn save_template(&self, _draft: app_core::contract::agent::TemplateDraft) -> bool {
        false
    }
    fn delete_template(&self, _id: app_core::contract::agent::TemplateId) -> bool {
        false
    }
    fn close(&self, _id: SessionId) -> bool {
        true
    }
    fn close_silent(&self, _id: SessionId) -> bool {
        true
    }
    fn quit(&self, _id: SessionId) -> bool {
        true
    }
    fn rename_prompt(&self, id: SessionId) -> bool {
        lock(&self.dispatched).push(format!("RenameAgent({id:?})"));
        true
    }
    fn ask_idle(&self, _id: SessionId) -> bool {
        true
    }
    fn finish_mount(&self, _id: SessionId) -> bool {
        false
    }
    fn wants_submit(&self) -> Vec<SessionId> {
        Vec::new()
    }
    fn take_successes(&self) -> Vec<app_core::contract::agent::CtrlOp> {
        Vec::new()
    }
    fn take_idle_for_close(&self) -> Option<(SessionId, Option<bool>)> {
        None
    }
    fn take_pending_select(&self) -> Option<SessionId> {
        None
    }
}

impl app_core::contract::tabs::TabsPort for StubOverviewHost {
    fn open_tab(&self, _kind: app_core::vocab::PanelKind, _key: String) -> bool {
        true
    }
    fn open_object(&self, _obj: app_core::vocab::OpenObject) -> bool {
        false
    }
    fn close_tab(&self, _key: &app_core::vocab::PanelKey) -> bool {
        false
    }
    fn open_tab_in(
        &self,
        kind: app_core::vocab::PanelKind,
        key: String,
        _call: &mut app_core::contract::host_ui::ViewCall<'_>,
    ) -> bool {
        if kind == app_core::vocab::PanelKind::SolutionForm
            && key != super::solution_config::SOLUTION_CONFIG_TAB_KEY
        {
            lock(&self.dispatched).push(format!("ConfigureSolution({key:?})"));
        }
        true
    }
}

impl app_core::contract::host_ui::HostUiPort for StubOverviewHost {
    fn is_slot_open(&self, _slot: app_core::vocab::Slot) -> bool {
        true
    }
    fn focus_active_center(&self) {}
    fn close_dock(&self, _slot: app_core::vocab::Slot) {}
}

/// 空态快照（零 solution → add-solution 动作 + 空提示）。
fn empty_ws_snap() -> SidebarSnapshot {
    SidebarSnapshot {
        save_error: None,
        ws: Some(WsView {
            solutions: Vec::new(),
            show_add_solution: true,
        }),
    }
}

/// 以 overview 面板为根开窗（无需 宿主根实体 — 视图自持窄缝）。
fn open_overview(
    cx: &mut TestAppContext,
) -> (
    AnyWindowHandle,
    Entity<WorkspaceOverviewPanel>,
    Arc<StubOverviewHost>,
) {
    cx.update(gpui::gpui_kit::init);
    let host = Arc::new(StubOverviewHost::default());
    let ws: Arc<dyn app_core::contract::workspace::WorkspaceVm> = host.clone();
    let sessions: Arc<dyn app_core::contract::agent::SessionsVm> = host.clone();
    let tabs: Arc<dyn app_core::contract::tabs::TabsPort> = host.clone();
    let ui: Arc<dyn app_core::contract::host_ui::HostUiPort> = host.clone();
    let (handle, view) = cx.update(|cx| {
        gpui::gpui_kit::open_window(
            WindowOptions {
                window_bounds: Some(WindowBounds::Windowed(Bounds {
                    origin: Point::default(),
                    size: size(px(800.), px(400.)),
                })),
                ..Default::default()
            },
            cx,
            |_window, cx| {
                cx.new(|cx| {
                    WorkspaceOverviewPanel::new(
                        Arc::clone(&ws),
                        Arc::clone(&sessions),
                        Arc::clone(&tabs),
                        Arc::clone(&ui),
                        cx,
                    )
                })
            },
        )
        .expect("open overview window")
    });
    cx.run_until_parked();
    (handle, view, host)
}

/// 渲染一帧并取全部文本。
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

/// change `agent-launch-trust-menu` 3.1: 视图执行的会话入口经**事件漏斗**
/// 派发、且不发任何 invoke（`node-actions`: View-executed actions produce
/// no message）；路由键 = action_id，未知 id 静默不响应（不留隐式默认）。
///
/// 菜单**渲染**由 2.1 的声明用例与 4.1 的右键手势用例覆盖：本桩宿主是
/// take-once 快照，右键弹出的 popup 落在独立窗口，鼠标手势在此不可靠。
#[gpui::gpui_kit::test]
fn session_entries_dispatch_events_without_invoke(cx: &mut TestAppContext) {
    let (handle, view, host) = open_overview(cx);

    let mut activate = |id: &'static str, node: &'static str| {
        let loc = SessionLocation::from_working_dir(PathBuf::from(node));
        cx.update_window(handle, |_, window, cx| {
            view.update(cx, |panel, cx| {
                panel.activate_view_action(id, std::path::Path::new(node), &loc, window, cx);
            })
        })
        .expect("activate view action");
    };
    activate(ACTION_AGENT_CREATE, "/ws/foo");
    assert_eq!(
            lock(&host.dispatched).as_slice(),
            &[r#"NewAgent(SessionLocation { solution: None, project: "project:///ws/foo", worktree: None, working_dir: "/ws/foo" })"#.to_string()],
            "单入口 → NewAgent(location) 事件"
        );
    activate(ACTION_AGENT_CREATE, "/ws/.balabala.worktrees/feat");
    assert_eq!(
            lock(&host.dispatched)[1..],
            [r#"NewAgent(SessionLocation { solution: None, project: "project:///ws/.balabala.worktrees/feat", worktree: None, working_dir: "/ws/.balabala.worktrees/feat" })"#.to_string()],
            "再次激活同一事件形态"
        );
    // 构造点（project 根 / worktree 行）归属正确：worktree 仍归 project 根。
    let proj_loc = super::session_location(
        "solution://s",
        std::path::Path::new("/ws/foo"),
        std::path::Path::new("/ws/foo"),
        None,
    );
    assert_eq!(proj_loc.solution.as_deref(), Some("solution://s"));
    assert_eq!(proj_loc.project, "project:///ws/foo");
    assert_eq!(proj_loc.worktree, None);
    assert_eq!(proj_loc.working_dir, PathBuf::from("/ws/foo"));
    let wt = PathBuf::from("/ws/.balabala.worktrees/feat");
    let wt_loc = super::session_location(
        "solution://s",
        std::path::Path::new("/ws/foo"),
        &wt,
        Some(wt.clone()),
    );
    assert_eq!(wt_loc.solution.as_deref(), Some("solution://s"));
    assert_eq!(
        wt_loc.project, "project:///ws/foo",
        "worktree 归 project 根"
    );
    assert_eq!(wt_loc.worktree.as_deref(), Some(wt.as_path()));
    assert_eq!(wt_loc.working_dir, wt);
    // 未知 id：不猜口径、不发消息、不产生事件
    activate("agent.unknown", "/ws/foo");
    assert_eq!(lock(&host.dispatched).len(), 2, "未知 id 静默不响应");
    assert!(
        lock(&host.invoked).is_empty(),
        "视图执行项一条 invoke 也不发"
    );
}

/// 5.1：overview 面板离开 宿主根实体 可活 — 空帧语义、空态动作渲染、
/// 右键动作经窄缝转发（面板零 宿主根实体 类型触碰）。
#[gpui::gpui_kit::test]
fn overview_panel_opens_without_terminal_app(cx: &mut TestAppContext) {
    let (handle, view, host) = open_overview(cx);

    // 快照 None（宿主死/未开区）→ 空帧：零 test_text 记录（与旧 upgrade
    // 早退同义 — 头部/动作全不渲染）
    let texts = render_texts(handle, cx);
    assert!(texts.is_empty(), "空快照 → 空帧: {texts:?}");

    // 空态快照 → add-solution 动作 + 空提示（均双挂 test_text —
    // texts() 只收录 test_text；头部「workspace」未双挂，不在记录面）
    host.set_snapshot(empty_ws_snap());
    let texts = render_texts(handle, cx);
    for expect in [
        "+ add solution",
        "no solutions yet — add a project directory",
    ] {
        assert!(
            texts.iter().any(|t| t.contains(expect)),
            "缺 {expect:?}: {texts:?}"
        );
    }

    // 右键动作转发经窄缝（design D2：面板不触 宿主根实体 类型）
    view.update(cx, |panel, cx| {
        panel.invoke_action(
            "solution://x".into(),
            "delete".into(),
            "Delete".into(),
            None,
            cx,
        )
    });
    assert_eq!(
        lock(&host.invoked).as_slice(),
        &[("solution://x".to_string(), "delete".to_string(), None)],
        "invoke_action → 窄缝原样转发"
    );
}

/// change `activity-badge-and-quit-intent` task 3.2 (design D3 徽章三色)：
/// **先存活后忙闲**——Exited 红优先（busy 残留不改判）、执行中黄、等待
/// 输入绿（含新建 Starting 即绿）；状态词在锚点 id 上，三态互斥。
#[gpui::gpui_kit::test]
fn agent_badge_three_colors_follow_liveness_then_activity(cx: &mut TestAppContext) {
    let (handle, _view, host) = open_overview(cx);

    let agent = |id: u64, status: SessionStatus, busy: bool| AgentRow {
        id: SessionId(id),
        name: format!("foo/pi-{id}"),
        status,
        busy,
        is_active: false,
    };
    host.set_snapshot(SidebarSnapshot {
        save_error: None,
        ws: Some(WsView {
            solutions: vec![SolutionRow {
                id: "solution://ws".into(),
                label: "ws · simple".into(),
                tooltip: "/ws".into(),
                collapsed: false,
                actions: vec![],
                projects: vec![ProjectRow {
                    root: "/ws/foo".into(),
                    name: "foo".into(),
                    collapsed: false,
                    agents: vec![
                        // 新建会话（Starting、探活闲）→ 绿
                        agent(1, SessionStatus::Starting, false),
                        // 执行中（流式/工具/压缩）→ 黄
                        agent(2, SessionStatus::Running, true),
                        // 等待输入 → 绿
                        agent(3, SessionStatus::Running, false),
                        // 已退出且忙位残留 → 红优先（上游约束）
                        agent(4, SessionStatus::Exited, true),
                    ],
                    worktrees: vec![],
                    actions: vec![],
                    badge: None,
                }],
            }],
            show_add_solution: false,
        }),
    });

    let hits = cx
        .update_window(handle, |_, window, cx| {
            window.render_frame(cx);
            let theme = cx.theme();
            [
                (
                    "agent-status-1-idle",
                    window.try_find("agent-status-1-idle").is_some(),
                ),
                (
                    "agent-status-2-busy",
                    window.try_find("agent-status-2-busy").is_some(),
                ),
                (
                    "agent-status-3-idle",
                    window.try_find("agent-status-3-idle").is_some(),
                ),
                (
                    "agent-status-4-exited",
                    window.try_find("agent-status-4-exited").is_some(),
                ),
                // 互斥与红优先两条边界
                (
                    "4 非 busy",
                    window.try_find("agent-status-4-busy").is_none(),
                ),
                (
                    "2 非 idle",
                    window.try_find("agent-status-2-idle").is_none(),
                ),
                // spec: Close button on hover —— 关闭钮随行渲染（hover 显隐
                // 是 group_hover 纯 CSS，快照面不可观测，先例同仓）
                (
                    "close-btn 在场",
                    window.try_find("agent-close-btn-1").is_some(),
                ),
                // spec: Status badges … distinguishable from the row background：
                // 三徽章 token 两两互异且不等于行底色 token（可辨性代理——
                // ElementSnapshot 无颜色 API，先例：repo-badge 同为状态词断言）
                (
                    "badge tokens 互异",
                    theme.success != theme.warning
                        && theme.success != theme.danger
                        && theme.warning != theme.danger,
                ),
                (
                    "badge tokens != 行底色",
                    [theme.success, theme.warning, theme.danger]
                        .iter()
                        .all(|c| {
                            *c != theme.background
                                && *c != theme.list_hover
                                && *c != theme.list_active
                        }),
                ),
            ]
        })
        .expect("update window");
    for (what, ok) in hits {
        assert!(ok, "徽章断言失败: {what}");
    }
}

/// change `add-agent-rename` 4.2：agent 行右键菜单 = 服务声明的
/// [`crate::contract::agent_actions`]（唯一「重命名…」, view-executed）；
/// 激活 → `RenameAgent(id)` 经窄缝到达、零 invoke、不触发选中。
#[gpui::gpui_kit::test]
fn agent_row_rename_entry_dispatches_event_without_invoke_or_select(cx: &mut TestAppContext) {
    use gpui::gpui_kit::Role;
    use gpui::gpui_kit::test::{TestQueryExt, TestWindowExt};

    let (handle, _view, host) = open_overview(cx);
    host.set_snapshot(SidebarSnapshot {
        save_error: None,
        ws: Some(WsView {
            solutions: vec![SolutionRow {
                id: "solution://ws".into(),
                label: "ws · simple".into(),
                tooltip: "/ws".into(),
                collapsed: false,
                actions: vec![],
                projects: vec![ProjectRow {
                    root: "/ws/foo".into(),
                    name: "foo".into(),
                    collapsed: false,
                    agents: vec![AgentRow {
                        id: SessionId(7),
                        name: "后端重构".into(),
                        status: SessionStatus::Running,
                        busy: false,
                        is_active: false,
                    }],
                    worktrees: vec![],
                    actions: vec![],
                    badge: None,
                }],
            }],
            show_add_solution: false,
        }),
    });
    // 渲染一帧确认行在
    let _ = render_texts(handle, cx);

    // 右键行内名字锚点
    let row_id = "agent-name-7".to_string();
    cx.update_window(handle, |_, window, cx| window.right_click(row_id, cx))
        .expect("right click agent row");
    cx.run_until_parked();
    let item_id = cx
        .update_window(handle, |_, window, cx| {
            window.render_frame(cx);
            let items = window.find_all_by_role(Role::MenuItem);
            assert_eq!(items.len(), 1, "agent 行菜单唯一项");
            assert_eq!(items[0].label(), Some("重命名…"), "label 归服务声明");
            items[0].path().last().expect("菜单项路径").clone()
        })
        .expect("menu items");
    cx.update_window(handle, |_, window, cx| {
        let mut menu = window.within("popup-menu");
        menu.click(item_id, cx);
    })
    .expect("click 重命名…");
    cx.run_until_parked();

    let dispatched = lock(&host.dispatched).clone();
    assert_eq!(
        dispatched,
        vec![format!("RenameAgent({:?})", SessionId(7))],
        "只发 RenameAgent（不触发 SelectAgent/CloseAgent）: {dispatched:?}"
    );
    assert!(
        lock(&host.invoked).is_empty(),
        "view-executed 项零 invoke: {:?}",
        lock(&host.invoked)
    );
}

// ---------- 桩宿主: solution-config (5.2) ----------
/// 测试用宿主：树镜像/行内错误内存态 + 记录提交载荷
/// （change solution-multi-project D7: create 带 name + 整表 paths,
/// configure 带整表 paths）。
#[derive(Default)]
struct StubSolutionHost {
    tree: Mutex<Option<TreeSnapshot>>,
    error: Mutex<Option<String>>,
    submitted: Mutex<Vec<(String, Vec<PathBuf>, bool, bool)>>,
    configured: Mutex<Vec<(String, bool, bool, Vec<PathBuf>)>>,
}

impl StubSolutionHost {
    fn set_tree(&self, tree: TreeSnapshot) {
        *lock(&self.tree) = Some(tree);
    }

    fn clear_tree(&self) {
        *lock(&self.tree) = None;
    }

    fn set_error(&self, err: String) {
        *lock(&self.error) = Some(err);
    }
}

impl app_core::contract::workspace::WorkspaceVm for StubSolutionHost {
    fn snapshot(&self) -> Arc<app_core::contract::workspace::WorkspaceSnapshot> {
        let tree = lock(&self.tree).clone();
        let error = lock(&self.error).clone();
        Arc::new(app_core::contract::workspace::WorkspaceSnapshot {
            workspace: Some(app_core::contract::workspace::Workspace::new(
                PathBuf::from("/ws").into(),
            )),
            tree_view_override: tree,
            sol_config_error: error,
            ..Default::default()
        })
    }
    fn version(&self) -> u64 {
        0
    }
    fn take_effects(&self) -> Vec<app_core::contract::workspace::Effect> {
        Vec::new()
    }
    fn open(&self, _path: PathBuf) -> bool {
        false
    }
    fn op(&self, invoke: crate::contract::ActionInvoke, _label: String) -> bool {
        use crate::contract::{ACTION_CONFIGURE, ACTION_CREATE, ConfigureReq, CreateReq};
        if invoke.action_id == ACTION_CREATE {
            if let Some(p) = invoke.args.as_ref().and_then(|a| a.downcast::<CreateReq>()) {
                lock(&self.submitted).push((
                    p.name.clone(),
                    p.paths.clone(),
                    p.register_to_asset_manager.unwrap_or(true),
                    p.git_enabled.unwrap_or(true),
                ));
            }
        } else if invoke.action_id == ACTION_CONFIGURE {
            if let Some(p) = invoke
                .args
                .as_ref()
                .and_then(|a| a.downcast::<ConfigureReq>())
            {
                lock(&self.configured).push((
                    invoke.node.clone().unwrap_or_default(),
                    p.register_to_asset_manager.unwrap_or(true),
                    p.git_enabled.unwrap_or(true),
                    p.paths.clone().unwrap_or_default(),
                ));
            }
        }
        true
    }
    fn sessions(&self, _view: app_core::vocab::SessionView) -> bool {
        false
    }
    fn collapse_solution(&self, _id: String, _on: bool) -> bool {
        false
    }
    fn collapse_project(&self, _root: PathBuf, _on: bool) -> bool {
        false
    }
    fn form_start(&self) -> bool {
        true
    }
    fn form_fail(&self, text: String) -> bool {
        *lock(&self.error) = Some(text);
        true
    }
    fn form_ok(&self) -> bool {
        true
    }
    fn form_clear_error(&self) -> bool {
        *lock(&self.error) = None;
        true
    }
    fn consume_successes(&self, _ids: &[String]) -> bool {
        false
    }
}

/// 临时目录（存在的目录 = 预检 `existing dir` 的通过面）。
fn temp_path(tag: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("sc-{tag}-{}", std::process::id()));
    std::fs::create_dir_all(&dir).expect("mk temp dir");
    dir
}

/// 项目根 → solution 节点 id（身份 = `name` = 根末段, 同 loader 推导）。
fn node_of(p: &std::path::Path) -> String {
    crate::contract::solution_node_id(
        p.file_name()
            .map(|s| s.to_string_lossy().into_owned())
            .as_deref()
            .unwrap_or(""),
    )
}

/// 以表单面板为根开窗（无需 宿主根实体 — 视图自持窄缝）。
fn open_solution(
    cx: &mut TestAppContext,
) -> (
    AnyWindowHandle,
    Entity<SolutionConfigPanel>,
    Arc<StubSolutionHost>,
) {
    cx.update(gpui::gpui_kit::init);
    let host = Arc::new(StubSolutionHost::default());
    let for_view: Arc<dyn app_core::contract::workspace::WorkspaceVm> = host.clone();
    let (handle, view) = cx.update(|cx| {
        gpui::gpui_kit::open_window(
            WindowOptions {
                window_bounds: Some(WindowBounds::Windowed(Bounds {
                    origin: Point::default(),
                    size: size(px(800.), px(500.)),
                })),
                ..Default::default()
            },
            cx,
            |window, cx| cx.new(|cx| SolutionConfigPanel::new(Arc::clone(&for_view), window, cx)),
        )
        .expect("open solution-config window")
    });
    cx.run_until_parked();
    (handle, view, host)
}

/// 灌 name（测试缝 set_name；需 window — update_window 内直调）。
fn set_name(
    handle: AnyWindowHandle,
    view: &Entity<SolutionConfigPanel>,
    text: &str,
    cx: &mut TestAppContext,
) {
    let text = text.to_string();
    cx.update_window(handle, |_, window, cx| {
        view.update(cx, |panel, cx| panel.set_name(&text, window, cx));
    })
    .expect("set name");
    cx.run_until_parked();
}

/// 灌第 0 行 path（测试缝 set_path；需 window — update_window 内直调）。
fn set_path(
    handle: AnyWindowHandle,
    view: &Entity<SolutionConfigPanel>,
    text: &str,
    cx: &mut TestAppContext,
) {
    let text = text.to_string();
    cx.update_window(handle, |_, window, cx| {
        view.update(cx, |panel, cx| panel.set_path(&text, window, cx));
    })
    .expect("set path");
    cx.run_until_parked();
}

/// 整表灌行（多行编辑面）。
fn set_paths(
    handle: AnyWindowHandle,
    view: &Entity<SolutionConfigPanel>,
    paths: &[&str],
    cx: &mut TestAppContext,
) {
    let paths: Vec<String> = paths.iter().map(|s| s.to_string()).collect();
    cx.update_window(handle, |_, window, cx| {
        view.update(cx, |panel, cx| panel.set_paths(&paths, window, cx));
    })
    .expect("set paths");
    cx.run_until_parked();
}

/// 加一行（task 3.1 加行面）。
fn add_row(handle: AnyWindowHandle, view: &Entity<SolutionConfigPanel>, cx: &mut TestAppContext) {
    cx.update_window(handle, |_, window, cx| {
        view.update(cx, |panel, cx| panel.add_path_row(window, cx));
    })
    .expect("add row");
    cx.run_until_parked();
}

/// 删第 ix 行（task 3.1 删行面）。
fn remove_row(
    handle: AnyWindowHandle,
    view: &Entity<SolutionConfigPanel>,
    ix: usize,
    cx: &mut TestAppContext,
) {
    cx.update_window(handle, |_, _window, cx| {
        view.update(cx, |panel, cx| panel.remove_path_row(ix, cx));
    })
    .expect("remove row");
    cx.run_until_parked();
}

/// 5.2：表单面板离开 宿主根实体 可活 — name 输入 + path 列表骨架渲染、
/// 预检经桩树镜像驱动、门控零发出、过门提交经窄缝（name + 整表 paths）、
/// 行内错误经窄缝可见。
#[gpui::gpui_kit::test]
fn solution_config_panel_opens_without_terminal_app(cx: &mut TestAppContext) {
    let (handle, view, host) = open_solution(cx);

    // 首帧：name 空 + 一行空 path → 预检全 fail + 控件在场
    let texts = render_texts(handle, cx);
    for expect in [
        "solution name",
        "project paths",
        "browse…",
        "+ add path",
        "add solution",
        "name not empty: fail",
        "unique name: fail",
        "path not empty: fail",
        "unique solution: fail",
        "existing directory: fail",
    ] {
        assert!(
            texts.iter().any(|t| t.contains(expect)),
            "缺 {expect:?}: {texts:?}"
        );
    }

    // 合法临时目录 + 空树 → 预检全过 → 门开
    let dir = temp_path("smoke");
    set_name(handle, &view, "smoke", cx);
    set_path(handle, &view, dir.to_str().expect("utf8 dir"), cx);
    let open = cx.update(|cx| view.read(cx).can_submit(cx));
    assert!(open, "合法目录 + 空树 → 预检全过");

    // 重名 name → unique_name fail → 门关 → submit 零发出
    host.set_tree(TreeSnapshot {
        solutions: Arc::from([SolutionItem::Simple {
            name: "smoke".into(),
            paths: vec![PathBuf::from("/elsewhere/smoke")],
            register_to_asset_manager: true,
            git_enabled: true,
        }]),
        ..Default::default()
    });
    let closed = cx.update(|cx| view.read(cx).can_submit(cx));
    assert!(!closed, "重名 name → 门关");
    view.update(cx, |panel, cx| panel.submit(cx));
    assert!(
        lock(&host.submitted).is_empty(),
        "预检失败 → submit 经窄缝零发出"
    );

    // 重 path（被别的 solution 占用）→ unique_path fail → 门关
    host.set_tree(TreeSnapshot {
        solutions: Arc::from([SolutionItem::Simple {
            name: "other".into(),
            paths: vec![dir.clone()],
            register_to_asset_manager: true,
            git_enabled: true,
        }]),
        ..Default::default()
    });
    set_name(handle, &view, "fresh", cx);
    assert!(
        !cx.update(|cx| view.read(cx).can_submit(cx)),
        "重 path → 门关 (spec: duplicate against existing solution root)"
    );
    let texts = render_texts(handle, cx);
    assert!(
        texts.iter().any(|t| t.contains("unique solution: fail")),
        "重 path 失败行可见: {texts:?}"
    );

    // 清树 → 过门 → submit → 窄缝收到 (name, [path], 两 flag 默认值)
    host.clear_tree();
    set_name(handle, &view, "smoke", cx);
    view.update(cx, |panel, cx| panel.submit(cx));
    let subs = lock(&host.submitted).clone();
    assert_eq!(subs.len(), 1, "预检过 → submit 经窄缝恰一条");
    assert_eq!(subs[0].0, "smoke", "name 随提交透传");
    assert_eq!(subs[0].1.len(), 1, "一行 → 一个 path");
    assert!(
        subs[0].1[0].is_dir(),
        "canonicalize 后仍是目录: {:?}",
        subs[0].1[0]
    );
    assert!(subs[0].2, "register 默认勾选原样透传");
    assert!(subs[0].3, "git 默认勾选原样透传");

    // 行内错误经窄缝渲染（观测锚点: 按文案可见性断言）
    host.set_error("boom-does-not-exist".into());
    let texts = render_texts(handle, cx);
    assert!(
        texts.iter().any(|t| t.contains("boom-does-not-exist")),
        "行内错误经窄缝可见: {texts:?}"
    );

    std::fs::remove_dir_all(&dir).ok();
}

// ---------- task 3.1: 行编辑器 — 加行 / 删行 / 每项预检翻门 ----------

#[gpui::gpui_kit::test]
fn path_rows_add_remove_and_each_precheck_gates_the_submit(cx: &mut TestAppContext) {
    let (handle, view, host) = open_solution(cx);
    let a = temp_path("rows-a");
    let b = temp_path("rows-b");
    set_name(handle, &view, "web", cx);

    // 加行 → 两行; 两行都空 → 门关
    add_row(handle, &view, cx);
    assert_eq!(
        cx.update(|cx| view.read(cx).path_rows.len()),
        2,
        "加行 → 两行"
    );
    assert!(
        !cx.update(|cx| view.read(cx).can_submit(cx)),
        "空行在场 → paths_not_empty fail → 门关"
    );

    // 一行合法、一行幽灵 → existing_dir fail → 门关（行内状态点名）
    set_paths(handle, &view, &[a.to_str().unwrap(), "/no/such/dir"], cx);
    assert!(
        !cx.update(|cx| view.read(cx).can_submit(cx)),
        "幽灵行 → existing_dir fail → 门关"
    );
    let texts = render_texts(handle, cx);
    assert!(
        texts.iter().any(|t| t.contains("existing directory: fail")),
        "聚合失败行可见: {texts:?}"
    );
    assert!(
        texts.iter().any(|t| t.contains("path 2: not a directory")),
        "行内预检点名第 2 行: {texts:?}"
    );

    // 两行都合法 → 全过 → 门开
    set_paths(
        handle,
        &view,
        &[a.to_str().unwrap(), b.to_str().unwrap()],
        cx,
    );
    assert!(cx.update(|cx| view.read(cx).can_submit(cx)), "全过 → 门开");

    // 行内重复 → unique fail → 门关（duplicate within the item）
    set_paths(
        handle,
        &view,
        &[a.to_str().unwrap(), a.to_str().unwrap()],
        cx,
    );
    assert!(
        !cx.update(|cx| view.read(cx).can_submit(cx)),
        "行内重复 → unique_path fail → 门关"
    );
    let texts = render_texts(handle, cx);
    assert!(
        texts.iter().any(|t| t.contains("unique solution: fail")),
        "重复失败行可见: {texts:?}"
    );
    assert!(
        texts.iter().any(|t| t.contains("path 2: duplicate")),
        "行内预检点名重复行: {texts:?}"
    );

    // 删行 → 单行且合法 → 门开（task 3.1 删行面）
    remove_row(handle, &view, 1, cx);
    assert_eq!(cx.update(|cx| view.read(cx).path_rows.len()), 1, "删行");
    assert!(
        cx.update(|cx| view.read(cx).can_submit(cx)),
        "删掉重复行 → 门开"
    );

    // 与既有 project 根撞（spec: against any existing solution or project root）
    host.set_tree(TreeSnapshot {
        solutions: Arc::from([SolutionItem::Simple {
            name: "taken".into(),
            paths: vec![a.clone()],
            register_to_asset_manager: true,
            git_enabled: true,
        }]),
        ..Default::default()
    });
    set_paths(handle, &view, &[a.to_str().unwrap()], cx);
    assert!(
        !cx.update(|cx| view.read(cx).can_submit(cx)),
        "撞既有 solution 根 → 门关"
    );

    std::fs::remove_dir_all(&a).ok();
    std::fs::remove_dir_all(&b).ok();
}

// ---------- task 3.2: create 一次提交带 name + 整表 paths（行序） ----------

#[gpui::gpui_kit::test]
fn create_submission_carries_name_and_all_paths_in_row_order(cx: &mut TestAppContext) {
    let (handle, view, host) = open_solution(cx);
    let ui = temp_path("order-ui");
    let kit = temp_path("order-kit");

    set_name(handle, &view, "web", cx);
    set_paths(handle, &view, &[ui.to_str().unwrap()], cx);
    add_row(handle, &view, cx);
    set_paths(
        handle,
        &view,
        &[ui.to_str().unwrap(), kit.to_str().unwrap()],
        cx,
    );

    // 两行都在 → 门开 → 一次提交
    assert!(cx.update(|cx| view.read(cx).can_submit(cx)), "两行全过");
    view.update(cx, |panel, cx| panel.submit(cx));
    cx.run_until_parked();

    let subs = lock(&host.submitted).clone();
    assert_eq!(subs.len(), 1, "一次提交一条");
    assert_eq!(subs[0].0, "web", "name 随行提交");
    assert_eq!(subs[0].1.len(), 2, "两个 path");
    assert_eq!(
        subs[0].1,
        vec![
            std::fs::canonicalize(&ui).unwrap_or_else(|_| ui.clone()),
            std::fs::canonicalize(&kit).unwrap_or_else(|_| kit.clone())
        ],
        "顺序 = 行序 (spec: in the row order entered)"
    );

    std::fs::remove_dir_all(&ui).ok();
    std::fs::remove_dir_all(&kit).ok();
}

// ---------- edit 模式 (change solution-config-panel 2.1–2.5 +
// solution-multi-project 3.3) ----------

/// 以 **edit 模式** 面板为根开窗（design D1: `new_for_solution`）。
fn open_solution_edit(
    cx: &mut TestAppContext,
    node: &str,
) -> (
    AnyWindowHandle,
    Entity<SolutionConfigPanel>,
    Arc<StubSolutionHost>,
) {
    cx.update(gpui::gpui_kit::init);
    let host = Arc::new(StubSolutionHost::default());
    let for_view: Arc<dyn app_core::contract::workspace::WorkspaceVm> = host.clone();
    let node = node.to_string();
    let (handle, view) = cx.update(|cx| {
        gpui::gpui_kit::open_window(
            WindowOptions {
                window_bounds: Some(WindowBounds::Windowed(Bounds {
                    origin: Point::default(),
                    size: size(px(800.), px(500.)),
                })),
                ..Default::default()
            },
            cx,
            |window, cx| {
                cx.new(|cx| {
                    SolutionConfigPanel::new_for_solution(
                        node.clone(),
                        Arc::clone(&for_view),
                        window,
                        cx,
                    )
                })
            },
        )
        .expect("open solution-config (edit) window")
    });
    cx.run_until_parked();
    (handle, view, host)
}

/// 单 solution 快照（mixed 值: 注册开 / git 关 — 2.2 断言源）。
fn sol_tree(path: &std::path::Path, register: bool, git: bool) -> TreeSnapshot {
    sol_tree_multi(&[path], register, git)
}

/// 多 path 单 solution 快照（D7 成员列表预填源）。
fn sol_tree_multi(paths: &[&std::path::Path], register: bool, git: bool) -> TreeSnapshot {
    let name = paths
        .first()
        .and_then(|p| p.file_name())
        .map(|s| s.to_string_lossy().into_owned())
        .unwrap_or_default();
    TreeSnapshot {
        solutions: Arc::from([SolutionItem::Simple {
            name,
            paths: paths.iter().map(|p| p.to_path_buf()).collect(),
            register_to_asset_manager: register,
            git_enabled: git,
        }]),
        ..Default::default()
    }
}

/// 2.1：edit 面板从快照解自己的 solution；节点缺席 → `None`（2.5 门关的判据）。
#[gpui::gpui_kit::test]
fn edit_panel_resolves_solution_from_snapshot(cx: &mut TestAppContext) {
    let dir = temp_path("edit-resolve");
    let node = node_of(&dir);
    let missing = crate::contract::solution_node_id("never-existed-solution");

    // 快照在场 → 解出该 solution 的镜像对
    let (_handle, view, host) = open_solution_edit(cx, &node);
    host.set_tree(sol_tree(&dir, true, false));
    let pair = cx.update(|cx| view.read(cx).mirror_pair(cx));
    assert_eq!(pair, Some((true, false)), "从快照解出镜像对");

    // 节点缺席 → None（不可用态, Save 门关）
    let (_h2, view2, _host2) = open_solution_edit(cx, &missing);
    let absent = cx.update(|cx| view2.read(cx).mirror_pair(cx));
    assert_eq!(absent, None, "节点不在快照 → None");

    std::fs::remove_dir_all(&dir).ok();
}

/// 3.3：edit 渲染 — 只读 name 行 + 两 flag 镜像预填 + path 列表预填
/// （带加/删行与行内预检）+ 聚合预检行隐藏（design D5 后果）。
#[gpui::gpui_kit::test]
fn edit_mode_renders_prefilled_flags_and_path_list(cx: &mut TestAppContext) {
    let dir = temp_path("edit-render");
    let node = node_of(&dir);

    let (handle, view, host) = open_solution_edit(cx, &node);
    host.set_tree(sol_tree(&dir, true, false));
    view.update(cx, |_, cx| cx.notify());
    cx.run_until_parked();
    let texts = render_texts(handle, cx);

    // 两 flag 按镜像预填 (mixed 值), label/test id 与 create 同词
    for expect in ["[x] 注册到资产树", "[ ] git 管理"] {
        assert!(
            texts.iter().any(|t| t.contains(expect)),
            "缺 {expect:?}: {texts:?}"
        );
    }
    // 只读 name 行（身份）+ path 列表预填（成员）
    assert!(
        texts.iter().any(|t| t.contains("solution name")),
        "name 标签在场: {texts:?}"
    );
    assert!(
        texts
            .iter()
            .any(|t| t.contains(dir.file_name().unwrap().to_str().unwrap())),
        "只读 name 行展示身份: {texts:?}"
    );
    let prefilled = cx.update(|cx| view.read(cx).row_values(cx));
    assert_eq!(
        prefilled,
        vec![dir.display().to_string()],
        "path 列表按镜像预填成员"
    );
    // 行编辑器在场（design D7: create/edit 共用）
    for present in ["browse…", "+ add path", "project paths"] {
        assert!(
            texts.iter().any(|t| t.contains(present)),
            "edit 应有 {present:?}: {texts:?}"
        );
    }
    // create 专属聚合行/提交钮不出现
    for absent in [
        "name not empty",
        "path not empty",
        "unique solution",
        "add solution",
    ] {
        assert!(
            !texts.iter().any(|t| t.contains(absent)),
            "edit 签不得出现 {absent:?}: {texts:?}"
        );
    }
    // 提交钮 = save (design D1 表)
    assert!(
        texts.iter().any(|t| t.contains("save")),
        "edit 提交钮文案: {texts:?}"
    );

    std::fs::remove_dir_all(&dir).ok();
}

/// 3.3：脏门 — 开净 Save 关 / 翻一格或改列表 Save 开 / 提交后镜像追平
/// → Save 关 且签不自关 / 未提交关闭零发出。
#[gpui::gpui_kit::test]
fn edit_mode_dirty_gate_and_no_self_close(cx: &mut TestAppContext) {
    let dir = temp_path("edit-gate");
    let extra = temp_path("edit-gate-extra");
    let node = node_of(&dir);

    let (handle, view, host) = open_solution_edit(cx, &node);
    host.set_tree(sol_tree(&dir, true, false));
    // 渲染一帧 → follow_mirror 按镜像预填 (面板构造时快照未设)
    render_texts(handle, cx);

    // 开净 → Save 关
    let clean = cx.update(|cx| view.read(cx).can_submit(cx));
    assert!(!clean, "开净 (面板 == 镜像) → Save 关");

    // 翻一格 (git 关 → 开) → Save 开
    view.update(cx, |panel, cx| {
        panel.git_enabled = !panel.git_enabled;
        cx.notify();
    });
    cx.run_until_parked();
    let dirty = cx.update(|cx| view.read(cx).can_submit(cx));
    assert!(dirty, "翻一格 → 面板 != 镜像 → Save 开");

    // 提交 → 窄缝恰一条 (node + 两面值 + 整表), 不自关 (spec: stay open)
    view.update(cx, |panel, cx| panel.submit(cx));
    cx.run_until_parked();
    let cfgs = lock(&host.configured).clone();
    assert_eq!(cfgs.len(), 1, "脏提交 → configure 恰一条");
    assert_eq!(cfgs[0].0, node, "目标 = 节点 id");
    assert!(cfgs[0].1, "register 面值透传");
    assert!(cfgs[0].2, "git 面值透传");
    assert_eq!(
        cfgs[0].3,
        vec![std::fs::canonicalize(&dir).unwrap_or_else(|_| dir.clone())],
        "整表成员随提交"
    );
    let texts = render_texts(handle, cx);
    assert!(
        texts.iter().any(|t| t.contains("save")),
        "提交后签仍在 (不自关): {texts:?}"
    );

    // 镜像追平提交值 → Save 关 (dirty 自关, design D5)。服务落盘的是
    // canonicalize 后的成员, 镜像回读同形 —— 这里按真实链路喂镜像。
    let canon_dir = std::fs::canonicalize(&dir).unwrap_or_else(|_| dir.clone());
    host.set_tree(sol_tree(&canon_dir, true, true));
    view.update(cx, |_, cx| cx.notify());
    cx.run_until_parked();
    let settled = cx.update(|cx| view.read(cx).can_submit(cx));
    assert!(!settled, "镜像追平 → Save 关");

    // 列表编辑（加一行）→ Save 开；提交携带整表两行（3.3）
    add_row(handle, &view, cx);
    set_paths(
        handle,
        &view,
        &[dir.to_str().unwrap(), extra.to_str().unwrap()],
        cx,
    );
    assert!(
        cx.update(|cx| view.read(cx).can_submit(cx)),
        "改成员列表 → 脏 → Save 开"
    );
    view.update(cx, |panel, cx| panel.submit(cx));
    cx.run_until_parked();
    let cfgs = lock(&host.configured).clone();
    assert_eq!(cfgs.len(), 2, "第二次提交");
    assert_eq!(cfgs[1].3.len(), 2, "提交携带全量列表: {:?}", cfgs[1].3);

    // 未提交关闭零发出: 拆窗 (面板亡) → configured 不再增长
    cx.update_window(handle, |_, window, _| window.remove_window())
        .expect("remove window");
    cx.run_until_parked();
    assert_eq!(
        lock(&host.configured).len(),
        2,
        "关闭 (无提交) 不发 configure"
    );

    std::fs::remove_dir_all(&dir).ok();
    std::fs::remove_dir_all(&extra).ok();
}

/// 3.3：edit 成员预检 — 预填行不算重复（自己既有成员被 exclude）,
/// 撞别的 solution 才 fail。
#[gpui::gpui_kit::test]
fn edit_prefilled_paths_are_not_duplicates(cx: &mut TestAppContext) {
    let dir = temp_path("edit-uniq");
    let other = temp_path("edit-uniq-other");
    let node = node_of(&dir);

    let (handle, view, host) = open_solution_edit(cx, &node);
    host.set_tree(TreeSnapshot {
        solutions: Arc::from([
            SolutionItem::Simple {
                name: dir.file_name().unwrap().to_string_lossy().into_owned(),
                paths: vec![dir.clone()],
                register_to_asset_manager: true,
                git_enabled: true,
            },
            SolutionItem::Simple {
                name: "other".into(),
                paths: vec![other.clone()],
                register_to_asset_manager: true,
                git_enabled: true,
            },
        ]),
        ..Default::default()
    });
    render_texts(handle, cx);

    // 预填 = 自己的既有成员 → unique_path 过, 门只看脏
    assert!(
        !cx.update(|cx| view.read(cx).can_submit(cx)),
        "预填无编辑 → 不脏 → Save 关 (预填不误判重复)"
    );
    let pre = cx.update(|cx| view.read(cx).prechecks(cx));
    assert!(pre.unique_path, "自己的既有成员被 exclude 掉");

    // 换成别的 solution 的成员 → 预检 fail → Save 关
    set_paths(handle, &view, &[other.to_str().unwrap()], cx);
    assert!(
        !cx.update(|cx| view.read(cx).can_submit(cx)),
        "撞别的 solution 成员 → 预检拦下"
    );

    std::fs::remove_dir_all(&dir).ok();
    std::fs::remove_dir_all(&other).ok();
}

/// 2.4：镜像跟随的 1s tick — 镜像在面板背后变化, 一拍后 Save 关,
/// 且用户未提交的编辑不被镜像踩掉 (design D6/D7)。
#[gpui::gpui_kit::test]
fn edit_mode_tick_follows_mirror_and_preserves_user_edit(cx: &mut TestAppContext) {
    let dir = temp_path("edit-tick");
    let node = node_of(&dir);

    let (handle, view, host) = open_solution_edit(cx, &node);
    host.set_tree(sol_tree(&dir, true, false));
    render_texts(handle, cx); // follow_mirror 按镜像预填
    assert!(
        !cx.update(|cx| view.read(cx).can_submit(cx)),
        "开净 → Save 关"
    );

    // 用户改了 git (未提交) → 面板 (true, true), Save 开
    view.update(cx, |panel, cx| {
        panel.git_enabled = !panel.git_enabled; // false → true
        cx.notify();
    });
    cx.run_until_parked();
    assert!(
        cx.update(|cx| view.read(cx).can_submit(cx)),
        "编辑后 Save 开"
    );

    // 镜像在面板背后改成与用户编辑不同的值 → 一拍后重估, 用户编辑
    // 不被镜像踩掉 (design D6: 只在面板值 == last_prefill 时跟随), Save 仍开。
    host.set_tree(sol_tree(&dir, false, false));
    cx.executor()
        .advance_clock(std::time::Duration::from_secs(1));
    cx.run_until_parked();
    let texts = render_texts(handle, cx);
    assert!(
        texts.iter().any(|t| t.contains("[x] 注册到资产树"))
            && texts.iter().any(|t| t.contains("[x] git 管理")),
        "用户编辑不被镜像踩掉: {texts:?}"
    );
    assert!(
        cx.update(|cx| view.read(cx).can_submit(cx)),
        "镜像与面板不同 → Save 仍开"
    );

    // 镜像追平用户编辑值 → 一拍后 Save 关 (脏门自关, design D5),
    // 用户的编辑值原样保留。
    host.set_tree(sol_tree(&dir, true, true));
    cx.executor()
        .advance_clock(std::time::Duration::from_secs(1));
    cx.run_until_parked();
    assert!(
        !cx.update(|cx| view.read(cx).can_submit(cx)),
        "一拍后镜像追平 → Save 关"
    );
    let texts = render_texts(handle, cx);
    assert!(
        texts.iter().any(|t| t.contains("[x] git 管理")),
        "用户编辑值保留: {texts:?}"
    );

    std::fs::remove_dir_all(&dir).ok();
}

/// 2.5：节点从快照消失 → Save 关 + 点名行 (spec: Unconfigured solution
/// disappears from the snapshot)。
#[gpui::gpui_kit::test]
fn edit_mode_unavailable_solution_disables_save(cx: &mut TestAppContext) {
    let dir = temp_path("edit-unavail");
    let node = node_of(&dir);

    let (handle, view, host) = open_solution_edit(cx, &node);
    // 快照里没有该 solution
    host.set_tree(TreeSnapshot::default());
    view.update(cx, |_, cx| cx.notify());
    cx.run_until_parked();

    let closed = cx.update(|cx| view.read(cx).can_submit(cx));
    assert!(!closed, "节点缺席 → Save 关 (不提交陈旧目标)");

    let texts = render_texts(handle, cx);
    let expect = format!("solution unavailable: {node}");
    assert!(
        texts.iter().any(|t| t.contains(&expect)),
        "缺不可用点名行 {expect:?}: {texts:?}"
    );

    std::fs::remove_dir_all(&dir).ok();
}

/// 3.1：solution 行「配置…」是 view-executed — 右键激活 →
/// `ConfigureSolution` 事件经窄缝到达, **零 invoke** (design D3)。
#[gpui::gpui_kit::test]
fn solution_row_config_entry_dispatches_event_without_invoke(cx: &mut TestAppContext) {
    use gpui::gpui_kit::Role;
    use gpui::gpui_kit::test::{TestQueryExt, TestWindowExt};

    let (handle, _view, host) = open_overview(cx);
    let sol_id = "solution://ws".to_string();
    // 服务声明的唯一一条: view-executed 「配置…」(1.2 同源)
    let desc = crate::contract::ActionDesc {
        id: crate::contract::ACTION_CONFIGURE_OPEN.to_string(),
        label: "配置…".into(),
        checked: None,
        execution: crate::contract::ExecutedBy::View,
        children: std::sync::Arc::from([]),
    };
    host.set_snapshot(SidebarSnapshot {
        save_error: None,
        ws: Some(WsView {
            solutions: vec![SolutionRow {
                id: sol_id.clone(),
                label: "ws · simple".into(),
                tooltip: "/ws".into(),
                collapsed: false,
                actions: vec![desc],
                projects: vec![],
            }],
            show_add_solution: false,
        }),
    });

    // 右键行内名字元素 (bin 侧 solution_row_context_menu 同款锚点)
    let row_id = format!("solution-name-{sol_id}");
    cx.update_window(handle, |_, window, cx| window.right_click(row_id, cx))
        .expect("right click solution row");
    cx.run_until_parked();
    let item_id = cx
        .update_window(handle, |_, window, cx| {
            window.render_frame(cx);
            let items = window.find_all_by_role(Role::MenuItem);
            assert_eq!(items.len(), 1, "唯一声明项");
            assert_eq!(items[0].label(), Some("配置…"), "label 归服务");
            items[0].path().last().expect("菜单项路径").clone()
        })
        .expect("menu items");
    cx.update_window(handle, |_, window, cx| {
        let mut menu = window.within("popup-menu");
        menu.click(item_id, cx);
    })
    .expect("click 配置…");
    cx.run_until_parked();

    // 事件到达 (载荷 = 节点 id 逐字) + 零 invoke
    let dispatched = lock(&host.dispatched).clone();
    assert_eq!(
        dispatched,
        vec![format!("ConfigureSolution({sol_id:?})")],
        "ConfigureSolution 事件到达且只此一条: {dispatched:?}"
    );
    assert!(
        lock(&host.invoked).is_empty(),
        "view-executed 项零 invoke: {:?}",
        lock(&host.invoked)
    );
}

/// change `add-node-path-actions` 3.2 (spec: Project and worktree row path
/// actions): project 行与 worktree 行右键尾部列出两个路径动作（服务声明 →
/// 视图执行）；点「复制路径」→ 该行绝对路径进剪贴板，零 invoke、零事件；
/// 「在 Finder 显示」只断言列出，**不点击**（不拉 Finder，design D5）。
#[gpui::gpui_kit::test]
fn project_and_worktree_rows_offer_path_actions(cx: &mut TestAppContext) {
    use gpui::gpui_kit::Role;
    use gpui::gpui_kit::test::{TestQueryExt, TestWindowExt};

    let (handle, _view, host) = open_overview(cx);
    let project_root = "/ws/foo".to_string();
    let wt_path = "/ws/foo/.balabala.worktrees/feat".to_string();
    host.set_snapshot(SidebarSnapshot {
        save_error: None,
        ws: Some(WsView {
            solutions: vec![SolutionRow {
                id: "solution://ws".into(),
                label: "ws · simple".into(),
                tooltip: "/ws".into(),
                collapsed: false,
                actions: vec![],
                projects: vec![ProjectRow {
                    root: project_root.clone(),
                    name: "foo".into(),
                    collapsed: false,
                    agents: vec![],
                    worktrees: vec![WorktreeRow {
                        path: wt_path.clone(),
                        name: "feat".into(),
                        actions: crate::contract::worktree_actions().to_vec(),
                        agents: vec![],
                        badge: None,
                    }],
                    actions: crate::contract::project_actions(&[]).to_vec(),
                    badge: None,
                }],
            }],
            show_add_solution: false,
        }),
    });
    let _ = render_texts(handle, cx);

    // 右键行 → 断言菜单 label 列表并点击「复制路径」
    let open_menu_and_copy = |cx: &mut TestAppContext, row_id: String| -> Vec<String> {
        cx.update_window(handle, |_, window, cx| window.right_click(row_id, cx))
            .expect("right click row");
        cx.run_until_parked();
        cx.update_window(handle, |_, window, cx| {
            window.render_frame(cx);
            let labels: Vec<String> = window
                .find_all_by_role(Role::MenuItem)
                .iter()
                .map(|i| i.label().unwrap_or_default().to_string())
                .collect();
            let copy_id = {
                let items = window.find_all_by_role(Role::MenuItem);
                let copy = items
                    .iter()
                    .find(|i| i.label() == Some("复制路径"))
                    .expect("复制路径在场");
                copy.path().last().expect("菜单项路径").clone()
            };
            let mut menu = window.within("popup-menu");
            menu.click(copy_id, cx);
            labels
        })
        .expect("menu items")
    };

    for (what, row_id, expected_labels) in [
        (
            "project",
            format!("project-name-{project_root}"),
            vec![
                "拉取",
                "推送",
                "创建 worktree",
                "+ agent",
                "复制路径",
                "在 Finder 显示",
            ],
        ),
        (
            "worktree",
            format!("worktree-name-{wt_path}"),
            vec![
                "删除 worktree",
                "同步 Project 代码",
                "+ agent",
                "复制路径",
                "在 Finder 显示",
            ],
        ),
    ] {
        let labels = open_menu_and_copy(cx, row_id);
        assert_eq!(
            labels, expected_labels,
            "{what}: 路径动作尾随既有项（label 归服务/资产树同源）"
        );

        let path = if what == "project" {
            project_root.clone()
        } else {
            wt_path.clone()
        };
        let text = cx
            .update(|cx| cx.read_from_clipboard())
            .and_then(|item| item.text());
        assert_eq!(
            text.as_deref(),
            Some(path.as_str()),
            "{what}: 复制路径应把行绝对路径写进剪贴板"
        );
        assert!(
            lock(&host.invoked).is_empty(),
            "{what}: 路径动作零 invoke: {:?}",
            lock(&host.invoked)
        );
        assert!(
            lock(&host.dispatched).is_empty(),
            "{what}: 路径动作不产生事件: {:?}",
            lock(&host.dispatched)
        );
    }
}
