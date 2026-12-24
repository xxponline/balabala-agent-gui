//! service-config change: 配置面板的签包装 (design D4)。
//!
//! 注册表工厂产出面板视图 Entity, 本 Panel 把它包成中槽签:
//! `closable=true`, 关签回写走 LayoutChanged 回边 (D20 唯一边), `title()` 直读登记
//! 标题。与 `src/debug/panel.rs` 的 `DebugSectionPanel` 同构 — 但**不随
//! `debug_assertions` 门控** (release 也要开签, design D3)。
//! 视图经 [`AnyView`] 类型擦除持有 — 反应性 (notify → 重绘) 无损。

use gpui::gpui_kit::base::dock::{PanelEvent, PanelId};
use gpui::gpui_kit::component::ActiveTheme;
use gpui::gpui_kit::component::dock::{BasePanel, Panel as ComponentPanel};
use gpui::gpui_kit::{
    AnyView, App, Context, EventEmitter, FocusHandle, Focusable, InteractiveElement, IntoElement,
    ParentElement, Render, SharedString, Styled, WeakEntity, Window, div,
};

use crate::app::TerminalApp;

/// 配置面板签: 持类型擦除的面板视图。
// task 3.5 (D20): 摘表通道退役 —— on_removed 走空钩 (关签回写 =
// TabSurface::note_layout 的 LayoutChanged 回边一条)。
#[allow(dead_code)]
pub struct SettingsPanel {
    /// 面板视图 (类型擦除的 Entity; 反应图无损)。
    view: AnyView,
    /// tab 标题 = 登记的 `title` (`title()` 直读, 测试经此断言)。
    pub(crate) title: SharedString,
    /// 弱引用 app（遗留位; D20 摘表通道退役后无读者）。
    app: WeakEntity<TerminalApp>,
    /// 自身面板身份 (= entity_id 派生), 供身份比对（遗留位）。
    panel_id: PanelId,
    /// 面板焦点 handle (签切换交焦目标)。
    focus: FocusHandle,
}

impl SettingsPanel {
    pub fn new(
        title: &str,
        view: AnyView,
        app: WeakEntity<TerminalApp>,
        cx: &mut Context<Self>,
    ) -> Self {
        Self {
            view,
            title: title.into(),
            app,
            panel_id: PanelId::from(cx.entity_id()),
            focus: cx.focus_handle(),
        }
    }

    /// 内层面板视图 (类型擦除; 测试经此下钻到具体视图, General 面板
    /// save/browse 缝断言用 —— 面板签本身无行为可断)。
    #[cfg(test)]
    pub(crate) fn inner_view(&self) -> AnyView {
        self.view.clone()
    }
}

impl BasePanel for SettingsPanel {
    fn panel_name(&self) -> &'static str {
        "settings-panel"
    }
    fn closable(&self, _: &App) -> bool {
        true // specs/app-menu-bar: 配置面板签可关
    }
    /// 签被关闭 (或被整体置换) → 空钩 (D20: 摘表退役, 关签回写 =
    /// TabSurface::note_layout 的 LayoutChanged 回边)。
    fn on_removed(&mut self, _window: &mut Window, _cx: &mut Context<Self>) {
        // task 3.5 (D20): dedup 表退役 —— 关签回写只有 LayoutChanged
        // 对差一条边 (TabSurface::note_layout), 此处不再重入 TerminalApp。
    }
}

impl ComponentPanel for SettingsPanel {
    fn title(&mut self, _window: &mut Window, _cx: &mut Context<Self>) -> impl IntoElement {
        div().text_sm().child(self.title.clone())
    }
    fn title_bar(&self, _: &App) -> bool {
        false // 与 viewer 同款: 面板自带 chrome; 多签时 tab bar 画全部签
    }
    fn inner_padding(&self, _: &App) -> bool {
        false // 面板视图自控布局
    }
}

impl EventEmitter<PanelEvent> for SettingsPanel {}

impl Focusable for SettingsPanel {
    fn focus_handle(&self, _: &App) -> FocusHandle {
        self.focus.clone()
    }
}

impl Render for SettingsPanel {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        div()
            .id("settings-panel-pane")
            // 注册面板焦点 handle 参与焦点链 (MdView 同款 — 签切换交焦
            // 后 key dispatch 走它; 面板视图内部焦点自理)
            .track_focus(&self.focus)
            .size_full()
            .bg(cx.theme().background)
            .child(self.view.clone())
            .into_any_element()
    }
}
