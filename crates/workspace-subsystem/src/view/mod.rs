//! workspace-overview 面板：单工作区的左槽 — Solution/Project/Agent 树。
//!
//! **change workspace-view-crate-move 2.1 迁入本 crate**（design D2 窄缝
//! 形态对齐 `asset_subsystem::AssetHost`）：面板只表达语义，**不触
//! `宿主根实体` 类型** —— 快照读取/事件漏斗/右键动作全部经
//! `WorkspaceOverviewHost` 窄缝，宿主实现由 `src/shell` 提供（持宿主
//! 弱引用 + `DomainHandles`）。
//!
//! 原 change workspace-overview (design D2) 三段式骨架不变:
//! `[solution 行 (▾ + 右键配置…)] → [project 行 (▾ + 右键 git/会话入口)] →
//! [零 solution 动作]`。事件仍经 **WorkspaceOverviewEvent 漏斗**进
//! `宿主根实体::on_workspace_overview_event` 单一入口 (design D3); 载荷只带
//! 稳定身份 (solution = `solution://` 节点 id、project = root PathBuf、
//! session = SessionId — 服务分配, change agent-subsystem 3.2)。行数据每帧
//! 快照成拥有值, listener 在调用点预构建后以值传入 (design D7 — RPIT
//! 生命周期纪律不变)。
//!
//! change `agent-launch-trust-menu` 5.1: 行内会话创建按钮已删 —— 创建入口
//! 改由 project / worktree 节点右键的两项声明承载 (`+ agent` /
//! `+ agent (trust)`, 均为视图执行)。
//!
//! **改名自 `sidebar`** (change solution-overview 5.1): 模块/类型/锚点
//! 全量跟进, spec 层同步 (design D8)。
//!
//! 词汇单源（design D3）：行类型 = `crate::vm`，节点 id/徽标键/
//! RepoState = `crate::contract`，会话身份 = `app_core::vocab`。

mod tooltip;

/// 门控胶水 (change `no-native-dialogs-in-tests`, spec `test-hermeticity`)：
/// 本 crate 的 rfd 只住这里——生产 = 原生 picker；测试构建回 `None`
/// (= 用户取消, 复用"取消 = 什么都不发生"语义, 不弹原生框)。
#[cfg(not(test))]
pub(crate) async fn native_pick_folder() -> Option<PathBuf> {
    let handle = rfd::AsyncFileDialog::new().pick_folder().await?;
    Some(handle.path().to_path_buf())
}

#[cfg(test)]
pub(crate) async fn native_pick_folder() -> Option<PathBuf> {
    None
}

pub mod solution_config;

use gpui::gpui_kit::{
    AnyElement, App, AppContext, ClickEvent, Context, Div,
    EventEmitter, FocusHandle, Focusable, FontWeight, InteractiveElement, IntoElement,
    ParentElement, Render, Stateful, StatefulInteractiveElement, Styled,
    Window, div, px,
};
use gpui::gpui_kit::base::{TestSupportExt, TestTextExt};
use gpui::gpui_kit::component::ActiveTheme;
use gpui::gpui_kit::component::dock::{BasePanel, Panel, PanelEvent};
use gpui::gpui_kit::component::menu::{ContextMenu, ContextMenuExt, PopupMenuItem};
use std::path::{Path, PathBuf};
use std::sync::Arc;

use crate::contract::{
    ACTION_AGENT_CREATE, ACTION_AGENT_RENAME, ExecutedBy, RepoState, agent_actions, badge_key,
    project_node_id,
};
use app_core::contract::asset::{ACTION_COPY_PATH, ACTION_REVEAL};
use crate::vm::{AgentRow, ProjectRow, SolutionRow, WorktreeRow};
use app_core::vocab::{PanelKind, SessionId, SessionLocation, SessionStatus};

pub use app_core::contract::workspace::SidebarSnapshot;
pub use tooltip::TextTooltip;

#[cfg(test)]
#[path = "panel_tests.rs"]
mod tests;

/// 点击回调的统一类型 (拥有; 可存进元素树)。
type ClickListener = Box<dyn Fn(&ClickEvent, &mut Window, &mut App)>;

/// workspace-overview → 宿主根实体 事件漏斗（design D3）。
/// 载荷只携带稳定身份：project = root PathBuf，session = SessionId。
///
/// 5 变体 (launcher-startup 4.3): 工作区打开/切换两个事件变体已随切换口
/// 删除 — 工作区选择只剩启动期的 Launcher。
///
/// +1 = `ToggleSolutionCollapse` (change solution-overview 4.2) → 6 变体。
/// +1 = `ConfigureSolution` (change solution-config-panel 3.1) → 7 变体：
/// solution 行「配置…」是 `ExecutedBy::View` 的菜单项 — 点击开 tab、
/// **零 invoke**（不走 `invoke_solution_action`）。
#[derive(Debug)]
pub enum WorkspaceOverviewEvent {
    /// 空工作区的 add-solution (spec: Solution creation via path picker)。
    AddSolution,
    /// solution 行「配置…」(change solution-config-panel D3)：载荷 = 节点
    /// id（取自 `SolutionRow.id` 逐字, 不再 canonicalize）→ 开该 solution
    /// 的 SolutionConfig edit 签。
    ConfigureSolution(String),
    /// 点 Solution 行: 只切该行折叠 (change solution-overview D2)。
    ToggleSolutionCollapse(String),
    /// 点 project 行: 只切该行折叠 (spec: Project row collapse toggle)。
    ToggleProjectCollapse(PathBuf),
    /// 激活容器行的会话入口 (载荷 = 会话归属位置；change
    /// `add-agent-templates` D4：单入口 → 打开模板选择器，信任由模板决定)。
    NewAgent(SessionLocation),
    SelectAgent(SessionId),
    CloseAgent(SessionId),
    /// agent 行右键「重命名…」（change `add-agent-rename` D4）：翻译成
    /// `SessionsDomain::rename_prompt` 的活留在 app 胶水层。
    RenameAgent(SessionId),
}

/// 左 dock 面板。
pub struct WorkspaceOverviewPanel {
    workspace: Arc<dyn app_core::contract::workspace::WorkspaceVm>,
    sessions: Arc<dyn app_core::contract::agent::SessionsVm>,
    tabs: Arc<dyn app_core::contract::tabs::TabsPort>,
    ui: Arc<dyn app_core::contract::host_ui::HostUiPort>,
    /// `Focusable` trait 要求；spec: solution-overview 不抢焦点，此 handle 不被
    /// track_focus 挂载，仅满足面板契约（一步切焦点目标是 terminal pane）。
    focus: FocusHandle,
}

impl WorkspaceOverviewPanel {
    pub fn new(
        workspace: Arc<dyn app_core::contract::workspace::WorkspaceVm>,
        sessions: Arc<dyn app_core::contract::agent::SessionsVm>,
        tabs: Arc<dyn app_core::contract::tabs::TabsPort>,
        ui: Arc<dyn app_core::contract::host_ui::HostUiPort>,
        cx: &mut Context<Self>,
    ) -> Self {
        Self {
            workspace,
            sessions,
            tabs,
            ui,
            focus: cx.focus_handle(),
        }
    }

    /// 侧栏快照（端口直供；save_error / ws 两读合一）。
    fn sidebar_snapshot(&self) -> Option<SidebarSnapshot> {
        self.workspace.sidebar_snapshot()
    }

    /// 事件漏斗（面板本地落地：域命令/开签交端口）。
    fn dispatch_event(
        &mut self,
        ev: WorkspaceOverviewEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let mut call = app_core::contract::host_ui::ViewCall::new(window, &mut **cx);
        self.ui.focus_active_center_in(&mut call);
        match ev {
            WorkspaceOverviewEvent::AddSolution => {
                self.tabs.open_tab_in(
                    PanelKind::SolutionForm,
                    solution_config::SOLUTION_CONFIG_TAB_KEY.to_string(),
                    &mut call,
                );
                self.workspace.form_clear_error();
            }
            WorkspaceOverviewEvent::ConfigureSolution(node) => {
                self.tabs
                    .open_tab_in(PanelKind::SolutionForm, node, &mut call);
            }
            WorkspaceOverviewEvent::ToggleSolutionCollapse(id) => {
                let on = self
                    .workspace
                    .snapshot()
                    .workspace
                    .as_ref()
                    .is_some_and(|ws| !ws.collapsed_solutions.contains(&id));
                self.workspace.collapse_solution(id, on);
            }
            WorkspaceOverviewEvent::ToggleProjectCollapse(root) => {
                let on = self
                    .workspace
                    .snapshot()
                    .workspace
                    .as_ref()
                    .is_some_and(|ws| !ws.collapsed_projects.contains(&root));
                self.workspace.collapse_project(root, on);
            }
            WorkspaceOverviewEvent::NewAgent(location) => {
                if self.workspace.snapshot().workspace.is_some() {
                    self.sessions.begin_create(location);
                }
            }
            WorkspaceOverviewEvent::SelectAgent(id) => {
                self.sessions.select(id);
            }
            WorkspaceOverviewEvent::CloseAgent(id) => {
                self.sessions.ask_idle(id);
            }
            WorkspaceOverviewEvent::RenameAgent(id) => {
                self.sessions.rename_prompt(id);
            }
        }
        cx.notify();
    }

    /// 右键菜单动作 → 域 VM 命令。
    pub(crate) fn invoke_action(
        &mut self,
        node: String,
        action_id: String,
        label: String,
        checked: Option<bool>,
        cx: &mut Context<Self>,
    ) {
        let _ = cx;
        let args = crate::action_args(&action_id, &node, checked);
        let invoke = crate::contract::ActionInvoke {
            node: Some(node),
            action_id,
            args,
        };
        self.workspace.op(invoke, label);
    }

    /// view-executed 菜单项：折成事件本地落地，或就地执行视图能力。
    ///
    /// change `add-node-path-actions` D2/D4: 路径动作收**行路径**（不借
    /// `SessionLocation.working_dir`），剪贴板 / reveal 就地落地，零 invoke。
    pub(crate) fn activate_view_action(
        &mut self,
        action_id: &str,
        row_path: &Path,
        location: &SessionLocation,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        match action_id {
            ACTION_AGENT_CREATE => {
                self.dispatch_event(
                    WorkspaceOverviewEvent::NewAgent(location.clone()),
                    window,
                    cx,
                );
            }
            ACTION_COPY_PATH => {
                cx.write_to_clipboard(gpui::gpui_kit::ClipboardItem::new_string(
                    row_path.to_string_lossy().into_owned(),
                ));
            }
            ACTION_REVEAL => {
                gpui::os::reveal_in_finder(row_path);
            }
            other => {
                app_core::log::debug!("视图执行动作未实现: {other}");
            }
        }
    }
}

/// 行内仓库状态徽标 (change solution-git-sync D4): 灰未知 / 绿干净 /
/// 黄脏 / 红冲突。id 带状态 → 测试按 (仓, 状态) 精确断言; 键经
/// `badge_key` 归一 (反斜杠/正斜杠同键)。
fn badge_dot(
    badge: Option<RepoState>,
    path: &str,
    cx: &mut Context<WorkspaceOverviewPanel>,
) -> impl IntoElement {
    let (color, state) = match badge {
        None => (cx.theme().muted_foreground, "unknown"),
        Some(RepoState::Clean) => (cx.theme().success, "clean"),
        Some(RepoState::Dirty) => (cx.theme().warning, "dirty"),
        Some(RepoState::Conflict) => (cx.theme().danger, "conflict"),
    };
    div()
        .id(format!("repo-badge-{}-{state}", badge_key(path)))
        .test_support()
        .size(px(7.))
        .rounded_full()
        .bg(color)
}

impl BasePanel for WorkspaceOverviewPanel {
    fn panel_name(&self) -> &'static str {
        "workspace-overview"
    }
    fn closable(&self, _: &App) -> bool {
        false
    }
    fn zoomable(&self, _: &App) -> bool {
        false
    }
}

impl Panel for WorkspaceOverviewPanel {
    fn title_bar(&self, _: &App) -> bool {
        false
    }
    fn inner_padding(&self, _: &App) -> bool {
        false
    }
}

impl EventEmitter<PanelEvent> for WorkspaceOverviewPanel {}

impl Focusable for WorkspaceOverviewPanel {
    fn focus_handle(&self, _: &App) -> FocusHandle {
        self.focus.clone()
    }
}

impl Render for WorkspaceOverviewPanel {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        // 快照先行 (拥有值, 宿主死 → None 空帧), 之后再建 listener (借用 cx)
        let Some(snap) = self.sidebar_snapshot() else {
            return div().into_any_element();
        };
        // 语义 token 快照 (Hsla: Copy) — 闭包捕获值而非 &cx (design D3)
        let theme_danger = cx.theme().danger;
        let theme_muted = cx.theme().muted_foreground;

        // 统一装进 AnyElement: `.context_menu()` 会把 solution/project 行的
        // 返回类型从 `Stateful<Div>` 变成 `ContextMenu<..>`, 同一 Vec 必须同型。
        let mut rows: Vec<AnyElement> = Vec::new();
        if let Some(ws) = &snap.ws {
            for sol in &ws.solutions {
                rows.push(build_solution_row(sol, cx).into_any_element());
                if sol.collapsed {
                    continue; // 分组头折叠 → 隐藏其下全部 (D2)
                }
                for project in &sol.projects {
                    rows.push(build_project_row(&sol.id, project, cx).into_any_element());
                    if !project.collapsed {
                        // project 级 agent 行紧随 project 行, 整段先于 worktree
                        // 块 —— 冒烟定序: "Project 的 Agent 放在 Worktree 前面"
                        for agent in &project.agents {
                            rows.push(build_agent_row(agent, cx).into_any_element());
                        }
                        // hierarchy 第三层 (change solution-git-worktree 5.3):
                        // change agent-worktree-sessions: wt 行成父行, 其 agent
                        // 行紧随其后 —— change `agent-launch-trust-menu` 5.1:
                        // 行内创建按钮已删, 入口移入节点右键菜单
                        for wt in &project.worktrees {
                            rows.push(
                                build_worktree_row(&sol.id, &project.root, wt, cx)
                                    .into_any_element(),
                            );
                            for agent in &wt.agents {
                                rows.push(build_agent_row(agent, cx).into_any_element());
                            }
                        }
                    }
                }
            }
            if ws.show_add_solution {
                rows.push(build_add_solution_button(cx).into_any_element());
            }
        }

        div()
            .id("workspace-overview-root")
            .test_support() // 观测锚点 (无 test-support 特性时为 no-op)
            .flex()
            .flex_col()
            .gap_1()
            .p_3()
            .child(
                div()
                    .text_lg()
                    .font_weight(FontWeight::BOLD)
                    .child("workspace"),
            )
            .children(snap.save_error.map(|err| {
                div()
                    .text_xs()
                    .text_color(theme_danger)
                    .child(format!("save error: {err}"))
            }))
            // 零 project: add-solution 动作 (spec: Solution creation path picker)
            .children(snap.ws.as_ref().and_then(|ws| {
                ws.show_add_solution.then(|| {
                    div()
                        .id("solution-empty-hint")
                        .text_xs()
                        .text_color(theme_muted)
                        .child("no solutions yet — add a project directory")
                        .test_text("no solutions yet — add a project directory")
                })
            }))
            .children(rows)
            .into_any_element()
    }
}

/// 构建一行 Solution (分组头 + 配置挂载点, change solution-overview D2)。
///
/// - **元素 id 嵌节点 id** (`solution://<path>`) — 与 project 行的裸路径
///   不同命名空间, 观测锚点与节点身份都能断言到前缀 (D2)。
/// - 左键 = 纯折叠, **无打开语义** (对齐 asset 树 `project://` 分组头)。
/// - 右键菜单由服务声明的 `actions` 构建 (4.3)。
fn build_solution_row(
    sol: &SolutionRow,
    cx: &mut Context<WorkspaceOverviewPanel>,
) -> ContextMenu<Stateful<Div>> {
    let element_id = format!("solution-row-{}", sol.id);
    let group = format!("solution-{}", sol.id);
    let toggle_id = sol.id.clone();
    let on_toggle: ClickListener = Box::new(cx.listener(
        move |this, _event: &ClickEvent, _window, cx| {
            this.dispatch_event(
                WorkspaceOverviewEvent::ToggleSolutionCollapse(toggle_id.clone()),
                _window,
                cx,
            );
        },
    ));
    // 语义 token 快照 (Hsla: Copy) — 闭包捕获值 (design D3)
    let theme_hover = cx.theme().list_hover;
    let tooltip = sol.tooltip.clone();
    let collapsed = sol.collapsed;
    let label = sol.label.clone();

    div()
        .id(element_id)
        .group(group)
        .flex()
        .items_center()
        .gap_1()
        .px_2()
        .py_1()
        .rounded_md()
        .cursor_pointer()
        .hover(|style| style.bg(theme_hover))
        .tooltip(move |_window, cx: &mut App| {
            let text = tooltip.clone();
            cx.new(move |_| TextTooltip { text }).into()
        })
        .on_click(on_toggle)
        .child(
            div()
                .w(px(14.))
                .text_sm()
                .child(if collapsed { "▶" } else { "▼" }),
        )
        .child(
            div()
                // 观测/点击锚点 (no-op): 挂在内层子元素上, 点击冒泡
                .id(format!("solution-name-{}", sol.id))
                .test_support()
                .flex_1()
                .text_sm()
                .child(label.clone())
                .test_text(label),
        )
        // 右键菜单 (4.3): **从节点携带的 actions 构建** — 同步读快照,
        // 零往返 (design D3)。label/勾选态都来自服务声明。
        //
        // change solution-config-panel 3.1: `ExecutedBy::View` 的项
        // （「配置…」）点击走**事件漏斗**（零 invoke）; 服务执行项仍走
        // `invoke_action`（project/worktree 行不受影响）。
        .context_menu({
            let weak = cx.entity().downgrade();
            let actions = sol.actions.clone();
            let node = sol.id.clone();
            move |menu, _window, _cx| {
                let mut menu = menu;
                for desc in actions.iter() {
                    let mut item = PopupMenuItem::new(desc.label.clone());
                    if let Some(v) = desc.checked {
                        item = item.checked(v);
                    }
                    // 点击闭包拿**自己的 clone** — 直接 move `for` 绑定会撞
                    // "move out of a captured variable in an Fn closure"。
                    let act_id = desc.id.clone();
                    let act_label = desc.label.clone();
                    let act_checked = desc.checked;
                    let execution = desc.execution;
                    let weak = weak.clone();
                    let node = node.clone();
                    item = item.on_click(move |_, window, cx| {
                        if execution == ExecutedBy::View {
                            // view-executed (D3): 零 invoke, 只发事件 —
                            // 节点 id 逐字取自 SolutionRow.id。
                            weak.update(cx, |panel, cx| {
                                panel.dispatch_event(
                                    WorkspaceOverviewEvent::ConfigureSolution(node.clone()),
                                    window,
                                    cx,
                                )
                            })
                            .ok();
                        } else {
                            weak.update(cx, |panel, cx| {
                                panel.invoke_action(
                                    node.clone(),
                                    act_id.clone(),
                                    act_label.clone(),
                                    act_checked,
                                    cx,
                                )
                            })
                            .ok();
                        }
                    });
                    menu = menu.item(item);
                }
                menu
            }
        })
}

/// 组装会话归属位置（change `iterate-handoff-forward-dialog` D1）：视图在
/// project / worktree 行触发会话创建时唯一构造点 —— solution 节点 id、
/// 属主 project 节点 id、可选 worktree 路径与工作目录（= 行 root）。
fn session_location(
    sol_id: &str,
    project_root: &Path,
    working_dir: &Path,
    worktree: Option<PathBuf>,
) -> SessionLocation {
    SessionLocation {
        solution: Some(sol_id.to_string()),
        project: project_node_id(project_root),
        worktree,
        working_dir: working_dir.to_path_buf(),
    }
}

/// 构建一行 project。listener 在这里用 cx 预构建 (值捕获 root),
/// 返回**具体类型** `ContextMenu<Stateful<Div>>` 而非 opaque: Rust 2024 的
/// RPIT 会捕获 cx 的借用生命周期, 导致循环里无法多次调用。
fn build_project_row(
    sol_id: &str,
    p: &ProjectRow,
    cx: &mut Context<WorkspaceOverviewPanel>,
) -> ContextMenu<Stateful<Div>> {
    // 载荷用 root PathBuf 稳定身份 (D3): 闭包捕获不随删除错位
    let root = PathBuf::from(&p.root);
    let group = format!("project-{}", p.root);
    let toggle_root = root.clone();
    let on_toggle: ClickListener = Box::new(cx.listener(
        move |this, _event: &ClickEvent, _window, cx| {
            this.dispatch_event(
                WorkspaceOverviewEvent::ToggleProjectCollapse(toggle_root.clone()),
                _window,
                cx,
            );
        },
    ));
    // 语义 token 快照 (Hsla: Copy) — 闭包捕获值 (design D3)
    let theme_hover = cx.theme().list_hover;
    let full_path = p.root.clone();
    let collapsed = p.collapsed;
    let name = p.name.clone();

    div()
        .id(format!("project-row-{}", p.root))
        .group(group)
        .flex()
        .items_center()
        .gap_1()
        .px_2()
        .py_1()
        .rounded_md()
        .cursor_pointer()
        .hover(|style| style.bg(theme_hover))
        .tooltip(move |_window, cx: &mut App| {
            let text = full_path.clone();
            cx.new(move |_| TextTooltip { text }).into()
        })
        .on_click(on_toggle)
        .child(
            div()
                .w(px(14.))
                .text_sm()
                .child(if collapsed { "▶" } else { "▼" }),
        )
        .child(
            div()
                // 观测/点击锚点 (no-op): 挂在内层子元素上, 点击冒泡
                .id(format!("project-name-{}", p.root))
                .test_support()
                .flex_1()
                .text_sm()
                .child(name.clone())
                .test_text(name),
        )
        // 仓库状态徽标 (solution-git-sync D4): 未知灰/干净绿/脏黄/冲突红
        .child(badge_dot(p.badge, &p.root, cx))
        // 右键菜单: 从节点携带的 actions 构建 (同 solution 行形态, D3) ——
        // 恒含 拉取/推送/创建 worktree (design D5), 门控在服务端; 节点 id
        // 必须带 `project://` 前缀 (服务端 parse_project_node)。
        // children 非空 → 子菜单 (solution-git-sync D3): 子项点击
        // invoke(node=child.node, action_id=父 id)。
        .context_menu({
            let weak = cx.entity().downgrade();
            let actions = p.actions.clone();
            let node = project_node_id(&root);
            let launch_location = session_location(sol_id, &root, &root, None);
            move |menu, window, cx| {
                let mut menu = menu;
                for desc in actions.iter() {
                    if desc.children.is_empty() {
                        // 平铺项 (既有路径): 点击 → invoke(node=本行)
                        let mut item = PopupMenuItem::new(desc.label.clone());
                        if let Some(v) = desc.checked {
                            item = item.checked(v);
                        }
                        let act_id = desc.id.clone();
                        let act_label = desc.label.clone();
                        let act_checked = desc.checked;
                        // change `agent-launch-trust-menu` 3.1: 按声明的执行层
                        // 分流 —— View 项折成事件, Service 项走既有窄缝。
                        let act_exec = desc.execution;
                        let weak = weak.clone();
                        let node = node.clone();
                        // 视图执行项的载荷 = 会话归属位置（solution +
                        // project + worktree/working_dir；change
                        // `iterate-handoff-forward-dialog` D1）；路径动作的
                        // 载荷 = 行本身目录（D2）。
                        let launch_location = launch_location.clone();
                        let row_path = root.clone();
                        item = item.on_click(move |_, window, cx| {
                            weak.update(cx, |panel, cx| {
                                match act_exec {
                                    ExecutedBy::View => panel.activate_view_action(
                                        &act_id,
                                        &row_path,
                                        &launch_location,
                                        window,
                                        cx,
                                    ),
                                    ExecutedBy::Service => panel.invoke_action(
                                        node.clone(),
                                        act_id.clone(),
                                        act_label.clone(),
                                        act_checked,
                                        cx,
                                    ),
                                }
                            })
                            .ok();
                        });
                        menu = menu.item(item);
                    } else {
                        let act_id = desc.id.clone();
                        let act_label = desc.label.clone();
                        let children = desc.children.clone();
                        let weak = weak.clone();
                        menu = menu.submenu(
                            desc.label.clone(),
                            window,
                            cx,
                            move |sub, _window, _cx| {
                                let mut sub = sub;
                                for child in children.iter() {
                                    let cnode = child.node.clone();
                                    let cid = act_id.clone();
                                    let clabel = act_label.clone();
                                    let weak = weak.clone();
                                    let citem = PopupMenuItem::new(child.label.clone()).on_click(
                                        move |_, _window, cx| {
                                            weak.update(cx, |panel, cx| {
                                                panel.invoke_action(
                                                    cnode.clone(),
                                                    cid.clone(),
                                                    clabel.clone(),
                                                    None,
                                                    cx,
                                                )
                                            })
                                            .ok();
                                        },
                                    );
                                    sub = sub.item(citem);
                                }
                                sub
                            },
                        );
                    }
                }
                menu
            }
        })
}

/// 构建一行 worktree (hierarchy 第三层, change solution-git-worktree 5.3)。
///
/// - 身份 = 裸路径 (solution-overview D2: worktree 行用裸路径)。
/// - 右键菜单由服务声明的 `actions` 构建 (同 solution 行形态, D3) ——
///   恒含 delete；无打开语义 (开终端归 agent-subsystem, 本 change 边界外)。
fn build_worktree_row(
    sol_id: &str,
    project_root: &str,
    w: &WorktreeRow,
    cx: &mut Context<WorkspaceOverviewPanel>,
) -> ContextMenu<Stateful<Div>> {
    let element_id = format!("worktree-row-{}", w.path);
    let group = format!("worktree-{}", w.path);
    // 语义 token 快照 (Hsla: Copy) — 闭包捕获值 (design D3)
    let theme_hover = cx.theme().list_hover;
    let theme_muted = cx.theme().muted_foreground;
    let tooltip = w.path.clone();
    let name = w.name.clone();

    div()
        .id(element_id)
        .group(group)
        .ml(px(16.)) // 缩进 (project 行内, 与 agent 行同级)
        .flex()
        .items_center()
        .gap_1()
        .px_2()
        .py_1()
        .rounded_md()
        .hover(|style| style.bg(theme_hover))
        .tooltip(move |_window, cx: &mut App| {
            let text = tooltip.clone();
            cx.new(move |_| TextTooltip { text }).into()
        })
        .child(div().text_sm().text_color(theme_muted).child("⑂"))
        .child(
            div()
                // 观测锚点 (no-op): 挂在内层子元素上
                .id(format!("worktree-name-{}", w.path))
                .test_support()
                .flex_1()
                .text_sm()
                .child(name.clone())
                .test_text(name),
        )
        // 仓库状态徽标 (solution-git-sync D4)
        .child(badge_dot(w.badge, &w.path, cx))
        // 右键菜单: 从节点携带的 actions 构建 (同 solution 行, D3)
        .context_menu({
            let weak = cx.entity().downgrade();
            let actions = w.actions.clone();
            let node = w.path.clone();
            let launch_location = session_location(
                sol_id,
                Path::new(project_root),
                &PathBuf::from(&w.path),
                Some(PathBuf::from(&w.path)),
            );
            move |menu, _window, _cx| {
                let mut menu = menu;
                for desc in actions.iter() {
                    let mut item = PopupMenuItem::new(desc.label.clone());
                    if let Some(v) = desc.checked {
                        item = item.checked(v);
                    }
                    let act_id = desc.id.clone();
                    let act_label = desc.label.clone();
                    let act_checked = desc.checked;
                    // change `agent-launch-trust-menu` 3.1: 同 project 行分流。
                    let act_exec = desc.execution;
                    let weak = weak.clone();
                    let node = node.clone();
                    let launch_location = launch_location.clone();
                    // 路径动作的载荷 = 行本身路径（worktree 行 node 即裸路径, D2）
                    let row_path = node.clone();
                    item = item.on_click(move |_, window, cx| {
                        weak
                            .update(cx, |panel, cx| {
                                match act_exec {
                                    ExecutedBy::View => panel.activate_view_action(
                                        &act_id,
                                        Path::new(&row_path),
                                        &launch_location,
                                        window,
                                        cx,
                                    ),
                                    ExecutedBy::Service => panel.invoke_action(
                                        node.clone(),
                                        act_id.clone(),
                                        act_label.clone(),
                                        act_checked,
                                        cx,
                                    ),
                                }
                            })
                            .ok();
                    });
                    menu = menu.item(item);
                }
                menu
            }
        })
}

/// 构建一个 agent 行: 状态点 + 名字 (active 高亮) + hover 显隐 ×；
/// 右键菜单 = 服务声明的 [`agent_actions`]（change `add-agent-rename` D4，
/// 「重命名…」→ `RenameAgent(id)`，不触发选中）。
fn build_agent_row(
    agent: &AgentRow,
    cx: &mut Context<WorkspaceOverviewPanel>,
) -> ContextMenu<Stateful<Div>> {
    let id = agent.id;
    let group = format!("agent-{id}");

    let on_select: ClickListener = Box::new(cx.listener(
        move |this, _event: &ClickEvent, window, cx| {
            this.dispatch_event(WorkspaceOverviewEvent::SelectAgent(id), window, cx);
        },
    ));
    let on_close: ClickListener = Box::new(cx.listener(
        move |this, _event: &ClickEvent, window, cx| {
            this.dispatch_event(WorkspaceOverviewEvent::CloseAgent(id), window, cx);
            cx.stop_propagation(); // 别连带触发选中
        },
    ));

    // 语义 token 快照 (Hsla: Copy) — 闭包捕获值 (design D3)
    let theme_danger = cx.theme().danger;
    let theme_warning = cx.theme().warning;
    let theme_success = cx.theme().success;
    let theme_hover = cx.theme().list_hover;
    let theme_active = cx.theme().list_active;
    // 徽章三色 (change activity-badge-and-quit-intent design D3): **先存活
    // 后忙闲**——Exited 红优先 (上游活动位关闭后不复位, 反判会把死会话刷
    // 黄); 其余 busy 黄 (执行中: 流式/工具/压缩) / 闲绿 (等待输入, 含新建
    // 会话——探活种子即闲)。状态词进锚点 (repo-badge 同款) 供观测断言。
    let (dot_color, status_state) = match agent.status {
        SessionStatus::Exited => (theme_danger, "exited"),
        _ if agent.busy => (theme_warning, "busy"),
        _ => (theme_success, "idle"),
    };
    let name = agent.name.clone();
    let is_active = agent.is_active;

    let close = div()
        .id(format!("agent-close-{id}"))
        .px_1()
        .opacity(0.)
        .group_hover(group.clone(), |style| style.opacity(1.))
        .child(
            div()
                .id(format!("agent-close-btn-{id}"))
                .test_support() // 观测锚点 (spec: Close button on hover)
                .cursor_pointer()
                .hover(|style| style.text_color(theme_danger))
                .on_click(on_close)
                .child("×"),
        );

    let row = div()
        .id(format!("agent-{id}"))
        .group(group)
        .ml(px(16.)) // 缩进 (project 行内二级)
        .flex()
        .items_center()
        .gap_1()
        .px_2()
        .py_1()
        .rounded_md()
        .cursor_pointer()
        .hover(|style| style.bg(theme_hover))
        .on_click(on_select);
    // active 高亮: 底色 + 粗体
    let row = if is_active {
        row.bg(theme_active).font_weight(FontWeight::BOLD)
    } else {
        row
    };

    row.child(
        div()
            .id(format!("agent-status-{id}-{status_state}"))
            .test_support()
            .text_color(dot_color)
            .child("●"),
    )
        .child(
            div()
                // 观测/点击锚点 (no-op): 内层子元素, 点击冒泡到行 on_select
                .id(format!("agent-name-{id}"))
                .test_support()
                .text_sm()
                .child(name),
        )
        .child(close)
        // 右键菜单: 从服务声明的 agent_actions 构建（同 worktree 行形态）
        .context_menu({
            let weak = cx.entity().downgrade();
            let actions = agent_actions();
            move |menu, _window, _cx| {
                let mut menu = menu;
                for desc in actions.iter() {
                    assert!(
                        matches!(desc.execution, ExecutedBy::View),
                        "agent 行动作必须视图执行: {}",
                        desc.id
                    );
                    let act_id = desc.id.clone();
                    let weak = weak.clone();
                    let item = PopupMenuItem::new(desc.label.clone()).on_click(
                        move |_, window, cx| {
                            weak.update(cx, |panel, cx| {
                                if act_id == ACTION_AGENT_RENAME {
                                    panel.dispatch_event(
                                        WorkspaceOverviewEvent::RenameAgent(id),
                                        window,
                                        cx,
                                    );
                                } else {
                                    app_core::log::debug!("agent 行动作未实现: {act_id}");
                                }
                            })
                            .ok();
                        },
                    );
                    menu = menu.item(item);
                }
                menu
            }
        })
}

/// 零 project 工作区的 "+ add solution" 动作 (spec: Solution creation
/// via path picker — 目录选择器 → simple item → project 行出现)。
fn build_add_solution_button(cx: &mut Context<WorkspaceOverviewPanel>) -> Stateful<Div> {
    let theme_hover = cx.theme().list_hover;
    let theme_muted = cx.theme().muted_foreground;
    let on_add: ClickListener = Box::new(cx.listener(
        move |this, _event: &ClickEvent, _window, cx| {
            this.dispatch_event(WorkspaceOverviewEvent::AddSolution, _window, cx);
        },
    ));

    div()
        .id("add-solution")
        .cursor_pointer()
        .px_2()
        .py_1()
        .rounded_md()
        .border_1()
        .border_color(cx.theme().border)
        .hover(|style| style.bg(theme_hover))
        .text_xs()
        .text_color(theme_muted)
        .on_click(on_add)
        .child(
            div()
                // 存在性检查锚点 (no-op)
                .id("add-solution-label")
                .test_support()
                .child("+ add solution")
                .test_text("+ add solution"),
        )
}
