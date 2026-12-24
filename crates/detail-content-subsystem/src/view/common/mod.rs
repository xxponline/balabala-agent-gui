//! 共用 chrome 与唤醒（spec 字面契约的渲染落点，task 3.3）：
//!
//! - [`loading_bar`] — Loading 进度（spec: shows a loading indicator with
//!   progress）
//! - [`dirty_bar`] — Dirty 顶栏（spec: persistent reload chrome —— **仅
//!   [重载]**，无忽略按钮、不自动重载、多次变更不叠）
//! - [`error_page`] — Failed 错误页（spec: error state naming the reason）
//! - [`spawn_wake`] — 版本唤醒（快照 bump → notify 面板；log_viewer
//!   `_poll` 同款前台定时器，测试 `advance_clock` 确定性驱动）

use std::time::Duration;

use gpui::gpui_kit::base::TestTextExt;
use gpui::gpui_kit::component::ActiveTheme;
use gpui::gpui_kit::component::button::Button;
use gpui::gpui_kit::{
    AnyElement, App, AsyncApp, ClickEvent, Context, InteractiveElement, IntoElement, ParentElement,
    Styled, TestSupportExt, WeakEntity, Window, div,
};

use app_core::contract::detail::DetailVm;
use std::sync::Arc;

/// 面板唤醒拍（内容落地 / Dirty chrome 的重绘延迟上界）。
pub const VIEW_WAKE_INTERVAL_MS: u64 = 50;

/// Loading 条（`pct` 0-100；快读通常无此态）。
pub fn loading_bar(pct: u8, cx: &App) -> AnyElement {
    let label = format!("加载中… {pct}%");
    div()
        .id("detail-loading")
        .test_support() // 结构查询锚点 (try_find)
        .size_full()
        .flex()
        .flex_col()
        .items_center()
        .justify_center()
        .gap_2()
        .bg(cx.theme().background)
        .child(
            div()
                .text_sm()
                .child(label.clone())
                // texts() 只收录 test_text 节点 (launcher 同款)
                .test_text(label),
        )
        .into_any_element()
}

/// Dirty 顶栏：**仅 [重载]**（决议 #7 —— 无忽略、不自动重载）。
///
/// `on_reload` 由面板以 `cx.listener` 提供（转发 `DetailDomain::reload`，
/// 本函数零域知识）。
pub fn dirty_bar(
    on_reload: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static,
    cx: &App,
) -> AnyElement {
    div()
        .id("detail-dirty-chrome")
        .test_support()
        .w_full()
        .flex()
        .items_center()
        .justify_between()
        .gap_2()
        .px_3()
        .py_1()
        .border_b_1()
        .border_color(cx.theme().border)
        .bg(cx.theme().background)
        .child(
            div()
                .text_sm()
                .child("文件已在磁盘上改变")
                // texts() 只收录 test_text 节点 (launcher 同款)
                .test_text("文件已在磁盘上改变"),
        )
        .child(
            Button::new("detail-reload")
                .child("[重载]")
                .on_click(on_reload)
                .test_text("[重载]"),
        )
        .into_any_element()
}

/// Failed 错误页（点名原因，绝不伪装空内容 —— 决议 #6）。
pub fn error_page(reason: &str, cx: &App) -> AnyElement {
    div()
        .id("detail-error")
        .test_support()
        .size_full()
        .flex()
        .flex_col()
        .items_center()
        .justify_center()
        .gap_2()
        .bg(cx.theme().background)
        .child(
            div()
                .text_sm()
                .child(format!("无法显示文件: {reason}"))
                .test_text(format!("无法显示文件: {reason}")),
        )
        .into_any_element()
}

/// 版本唤醒：快照 bump → notify 本面板（实体 drop 即任务取消）。
///
/// 首版记构造时版本 —— 首帧由构造后的直接渲染兑现（open 先发布再开签，
/// entry 必在），唤醒只管**后续**落地（内容替换 / Dirty / Failed 翻转）。
pub fn spawn_wake<P: 'static>(
    cx: &mut Context<P>,
    detail: Arc<dyn DetailVm>,
) -> gpui::gpui_kit::Task<()> {
    cx.spawn(async move |this: WeakEntity<P>, cx: &mut AsyncApp| {
        let mut painted = detail.version();
        loop {
            cx.background_executor()
                .timer(Duration::from_millis(VIEW_WAKE_INTERVAL_MS))
                .await;
            let v = detail.version();
            if v > painted {
                painted = v;
                if this.update(cx, |_, cx| cx.notify()).is_err() {
                    break; // 面板已拆
                }
            }
        }
    })
}
