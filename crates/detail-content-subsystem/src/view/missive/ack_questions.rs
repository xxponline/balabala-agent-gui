//! `ack_questions` 分支（add-structured-ask-questions 3.1）：平铺对账文本
//! 按 markdown 渲染。与 [`super::common`] 近同构 —— 独立成文件留给将来
//! 的 Q/A 成对版式升级（design D8：每体裁一个分支文件）。

use missive_subsystem::contract::MissiveInfo;

use gpui::gpui_kit::component::text::TextView;
use gpui::gpui_kit::{
    AnyElement, App, InteractiveElement, IntoElement, ParentElement, Styled, TestSupportExt, div,
};

/// 对账正文：markdown 静态渲染（容器 id = 分支命中锚）。
pub(crate) fn body(m: &MissiveInfo, _cx: &App) -> AnyElement {
    div()
        .id(format!("missive-ack-{}", m.id))
        .test_support()
        .w_full()
        .child(
            TextView::markdown(format!("missive-ack-md-{}", m.id), m.content.clone())
                .stream_fade(false)
                .w_full(),
        )
        .into_any_element()
}
