//! tooltip 里的纯文本 view（tooltip builder 需要返回 AnyView）。
//!
//! change workspace-view-crate-move 2.1 随 workspace-overview 面板自
//! `src/ui/widgets` 迁入 —— 全仓唯一用户即本面板（design D4）。

use gpui::gpui_kit::component::ActiveTheme;
use gpui::gpui_kit::{Context, IntoElement, ParentElement, Render, Styled, Window, div};

pub struct TextTooltip {
    pub text: String,
}

impl Render for TextTooltip {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        div()
            .px_2()
            .py_1()
            .rounded_md()
            .bg(cx.theme().background)
            .border_1()
            .border_color(cx.theme().border)
            // tooltip 走独立浮层, 不吃应用根 (gpui-component root.rs) 的
            // 默认文字色 → 不设则恒黑, dark 模式深底黑字不可见 (theming
            // req2: legible in only one theme 禁止)。gpui 自家 Tooltip 同位
            // 置带色 (popover_foreground) 是先例。
            .text_color(cx.theme().foreground)
            .text_xs()
            .child(self.text.clone())
    }
}
