//! 宿主开签类动词（阶段 C task 4.1 移出 app.rs，保持 app.rs 瘦身）。

// DockPlacement / App 仅 `is_section_visible` 消费 —— 该口 debug 门控。
#[cfg(debug_assertions)]
use gpui::gpui_kit::App;
#[cfg(debug_assertions)]
use gpui::gpui_kit::component::dock::DockPlacement;
use gpui::gpui_kit::{Context, Window};

use crate::app::TerminalApp;

impl TerminalApp {
    /// 左槽 add-solution 入口 / solution 行「配置…」目标动作。
    #[allow(dead_code)]
    pub fn open_solution_config_tab(
        &mut self,
        node: Option<String>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let key = node
            .clone()
            .unwrap_or_else(|| crate::view::solution_config::SOLUTION_CONFIG_TAB_KEY.to_string());
        let fresh = !self.tab_open(crate::vm::tabs::TabKind::SolutionForm, &key, cx);
        self.open_tab(crate::vm::tabs::TabKind::SolutionForm, key, window, cx);
        if fresh && node.is_none() {
            self.domains.handles.workspace.form_clear_error();
        }
    }

    /// 成功回执 → 表单签自关。
    pub(crate) fn close_solution_config_tab(&mut self, cx: &mut Context<Self>) {
        self.close_tab(
            crate::vm::tabs::TabKind::SolutionForm,
            crate::view::solution_config::SOLUTION_CONFIG_TAB_KEY,
            cx,
        );
    }

    /// 日志查看器开签入口。
    pub fn open_log_viewer_tab(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.open_tab(
            crate::vm::tabs::TabKind::LogViewer,
            crate::view::log_viewer::LOG_VIEWER_TAB_KEY.to_string(),
            window,
            cx,
        );
    }

    /// 配置面板开签入口。
    pub fn open_config_panel(&mut self, id: &str, window: &mut Window, cx: &mut Context<Self>) {
        self.open_tab(
            crate::vm::tabs::TabKind::ConfigPanel,
            id.to_string(),
            window,
            cx,
        );
    }

    /// debug section 开签入口（debug 构建）。
    #[cfg(debug_assertions)]
    pub fn open_debug_section(&mut self, id: &str, window: &mut Window, cx: &mut Context<Self>) {
        self.open_tab(
            crate::vm::tabs::TabKind::DebugSection,
            id.to_string(),
            window,
            cx,
        );
    }

    /// section 可见性（debug 采样门控）。
    #[cfg(debug_assertions)]
    pub fn is_section_visible(&self, cx: &App, id: &str) -> bool {
        let Some(panel) = self.tab_panel_id(crate::vm::tabs::TabKind::DebugSection, id, cx) else {
            return false;
        };
        let area = self.dock_area.read(cx);
        let Some(tree) = area.layout(DockPlacement::Center) else {
            return false;
        };
        let mut visible = false;
        tree.root().walk(&mut |node| {
            if let gpui::gpui_kit::base::dock::layout::PaneRef::Tabs { panels, active_ix } =
                node.kind()
                && panels.get(active_ix) == Some(&panel)
            {
                visible = true;
            }
        });
        visible
    }
}
