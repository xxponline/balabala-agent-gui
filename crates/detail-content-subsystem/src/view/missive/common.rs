//! `common` 分支（change add-common-missive 1.4；原 `default` 分支，
//! add-structured-ask-questions 3.1）：裸文本按 markdown 渲染 —— v1 旧
//! 数据与无体裁记录的兜底面（spec: A common member renders as markdown；
//! 未知体裁 / 解析失败也落这里）。

use app_core::contract::missive::MissiveInfo;

use gpui::gpui_kit::component::text::TextView;
use gpui::gpui_kit::{
    AnyElement, App, InteractiveElement, IntoElement, ParentElement, Styled, TestSupportExt, div,
};

/// common 正文：markdown 静态渲染（容器 id = 分支命中锚）。
pub(crate) fn body(m: &MissiveInfo, _cx: &App) -> AnyElement {
    div()
        .id(format!("missive-common-{}", m.id))
        .test_support()
        .w_full()
        .child(
            TextView::markdown(
                format!("missive-common-md-{}", m.id),
                m.content.clone(),
            )
            .stream_fade(false)
            .w_full(),
        )
        .into_any_element()
}
