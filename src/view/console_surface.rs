//! embed-gpui-agent-terminal task 2.4：console 容器面板（design D5/D10）。
//!
//! 中槽常驻首签的**容器视图**：渲染活动会话的常驻组件
//! （`components` 表）；组件未挂载或会话仍 `starting` 时按 spec
//! （agent-shell "Active session startup placeholder"）显示占位行——
//! "waiting for pi to start…"，挂载后**叠加**在组件之上（spec: in
//! addition to the rendered console surface）。
//!
//! 首次挂载时由 `TerminalApp::swap_console_to_surface` 把中槽从旧
//! `AgentTerminal`（ansi 过渡期仍服务旧工厂会话的测试）换成本面板——
//! 旧工厂会话 attach 必失败（无 rpc 三件）→ 永不换底 → 旧网格测试在
//! group4 删除前保持绿（换底=挂载成功才发生）。

use gpui::gpui_kit::base::TestTextExt;
use gpui::gpui_kit::base::dock::PanelEvent;
use gpui::gpui_kit::component::ActiveTheme;
use gpui::gpui_kit::component::dock::{BasePanel, Panel as ComponentPanel};
use gpui::gpui_kit::{
    App, Context, Entity, EventEmitter, FocusHandle, Focusable, InteractiveElement, IntoElement,
    ParentElement, Render, Styled, Subscription, TestSupportExt, WeakEntity, Window, div,
};

use agent_subsystem::contract::SessionId;
use agent_subsystem::pairing::SinkRef;
use pi_shell_rs::gpui_agent::terminal::GPUIAgentTerminal;
use std::collections::{HashMap, HashSet};

use crate::app::TerminalApp;

/// 占位文案（spec 场景字面: "waiting for pi to start…"）。
pub const STARTING_PLACEHOLDER: &str = "waiting for pi to start…";

/// console 容器面板（可关=false，恒中槽首签）。
pub struct ConsoleSurface {
    app: WeakEntity<TerminalApp>,
    focus: FocusHandle,
    /// 常驻组件表（task 2.7 迁自 `TerminalApp`, embed change design D5；
    /// D18: 被对齐读写的状态不得住窗口根）：session -> 上游组件实体；
    /// 投影掉行即摘（实体销毁 → 自订阅随亡）。
    pub components: HashMap<SessionId, Entity<GPUIAgentTerminal>>,
    /// 组件身份强引用（S2：强引用住 GUI 映射表——投影掉行脱落即 sink
    /// actor 自停；服务侧配对表 upgrade→None = 陈旧，attach 时替换）。
    pub sinks: HashMap<SessionId, SinkRef>,
    /// 挂载在途位 (task 3.6/D7): attach 回执链从 kick 到组件落位期间占位,
    /// 防对齐每拍重 kick (异步 get_state 窗口最长 15s)。
    pub mounting: HashSet<SessionId>,
    /// 组件退出意图订阅（change `activity-badge-and-quit-intent` task 4.1）：
    /// `Event::QuitIntent`（/quit、双击 ctrl+c、空 ctrl+d）随组件实体同生
    /// 共死——重挂覆盖即换订，投影掉行随 `live_ids` retain 同落。
    pub quit_subs: HashMap<SessionId, Subscription>,
    /// 诊断/测试观测（task 4.4）：最近一次 render 读到的全局 Theme mode。
    /// 主题切换后重绘落新值 —— "控制台随全局 Theme 热切换"（spec:
    /// Theme change updates live sessions）的可观测面（test kit 无
    /// 颜色快照，此位代笔"重绘读到新主题"）。
    #[cfg(test)]
    pub rendered_mode: gpui::gpui_kit::component::theme::ThemeMode,
}

impl ConsoleSurface {
    pub fn new(app: WeakEntity<TerminalApp>, cx: &mut Context<Self>) -> Self {
        Self {
            app,
            focus: cx.focus_handle(),
            components: HashMap::new(),
            sinks: HashMap::new(),
            mounting: HashSet::new(),
            quit_subs: HashMap::new(),
            #[cfg(test)]
            rendered_mode: gpui::gpui_kit::component::theme::ThemeMode::default(),
        }
    }

    /// 渲染决策（纯读 app 状态）：(活动会话, 组件, 应显占位, 状态行)。
    ///
    /// 状态行 = spec `Console status bar content`：活动会话的 project root
    /// 绝对路径 + 前缀 agent 名 + 状态（例 `/…/foo — foo/pi-1 [Running]`）。
    fn view_state(
        &self,
        cx: &App,
    ) -> (
        bool,
        Option<gpui::gpui_kit::Entity<pi_shell_rs::gpui_agent::terminal::GPUIAgentTerminal>>,
        bool,
        Option<String>,
    ) {
        let Some(app) = self.app.upgrade() else {
            return (false, None, false, None);
        };
        let app = app.read(cx);
        let Some(active) = app.active_session(cx) else {
            return (false, None, false, None);
        };
        let comp = self.components.get(&active).cloned();
        let info = app
            .domains
            .sessions_view()
            .and_then(|v| v.sessions.iter().find(|s| s.id == active).cloned());
        let starting = info.as_ref().is_some_and(|s| {
            matches!(s.status, agent_subsystem::contract::SessionStatus::Starting)
        });
        // 占位条件（spec）：组件未挂载（attach 在途）**或**会话仍 starting
        let show_placeholder = comp.is_none() || starting;
        // 状态行（spec: Console status bar content —— root — name [status]）
        let status_line = info.as_ref().map(|s| {
            format!(
                "{} — {} [{:?}]",
                s.working_dir().display(),
                s.name,
                s.status
            )
        });
        (true, comp, show_placeholder, status_line)
    }
}

impl BasePanel for ConsoleSurface {
    fn panel_name(&self) -> &'static str {
        "console-surface"
    }
    fn closable(&self, _: &App) -> bool {
        false // 中心不可关（spec: 主面板常驻 —— 与旧 terminal 同口径）
    }
    fn zoomable(&self, _: &App) -> bool {
        false
    }
}

impl ComponentPanel for ConsoleSurface {
    fn title(&mut self, _window: &mut Window, _cx: &mut Context<Self>) -> impl IntoElement {
        // 与旧 AgentTerminal 逐字同款（console 标题字面量 + 观测锚点 id）
        div()
            .id("console-title")
            .test_support()
            .text_sm()
            .child("console")
    }
    fn title_bar(&self, _: &App) -> bool {
        true // 顶栏常驻（单 console 签 simple 标题栏；多签 tab 条）
    }
    fn inner_padding(&self, _: &App) -> bool {
        false // 内容自控布局
    }
}

impl EventEmitter<PanelEvent> for ConsoleSurface {}

impl Focusable for ConsoleSurface {
    fn focus_handle(&self, _: &App) -> FocusHandle {
        self.focus.clone()
    }
}

impl Render for ConsoleSurface {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let theme_bg = cx.theme().background;
        let theme_muted = cx.theme().muted_foreground;
        #[cfg(test)]
        {
            self.rendered_mode = cx.theme().mode;
        }
        let (has_active, comp, show_placeholder, status_line) = self.view_state(cx);
        let show_empty = !has_active && comp.is_none();

        div()
            .id("console-surface-pane")
            .test_support()
            .track_focus(&self.focus)
            .size_full()
            .bg(theme_bg)
            .child(
                div()
                    .flex()
                    .flex_col()
                    .size_full()
                    // 状态行（spec: Console status bar content —— 顶栏常驻,
                    // 显示 root — 前缀 agent 名 — 状态）
                    .children(status_line.as_ref().map(|line| {
                        div()
                            .id("console-status-bar")
                            .px_3()
                            .py_1()
                            .text_xs()
                            .text_color(theme_muted)
                            .child(line.clone())
                            .test_text(line.clone())
                    }))
                    // 占位行（spec: 在场于 starting/未挂载；挂载后叠加于组件上方）
                    .children(show_placeholder.then(|| {
                        div()
                            .id("console-placeholder")
                            .px_3()
                            .py_2()
                            .text_xs()
                            .text_color(theme_muted)
                            .child(
                                div()
                                    .child(STARTING_PLACEHOLDER)
                                    .test_text(STARTING_PLACEHOLDER),
                            )
                    }))
                    // 活动会话常驻组件（gpui Entity 直挂 —— 事件/焦点链无损）
                    .children(comp)
                    // 无活动会话：空面（与旧 console 空态一致）
                    .children(show_empty.then(|| div().id("console-empty").size_full())),
            )
            .into_any_element()
    }
}
