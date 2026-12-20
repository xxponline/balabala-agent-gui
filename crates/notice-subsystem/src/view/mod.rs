//! **view 块**：右下角提示条堆叠 overlay（change `add-notice-module`
//! task 4.1；design D5：**同窗口 overlay** —— 常驻节点、不开新窗口）。
//!
//! 构造期注入域句柄 [`NoticeDomain`]（`dialog_subsystem::view` 同形 —— 面板只表达
//! 语义、不触 `TerminalApp`）；效果泵（`notice_wake`）留 bin。
//!
//! - **右下角堆叠**：`anchored(BottomRight)` 贴窗口右下，同通道多条纵向
//!   堆叠；与居中的 dialog overlay **分层不遮挡**（render 挂载在 dialog
//!   之后，spec「与弹框同屏并存」）；
//! - **三级别可区分、单段文案无标题**：级别只进配色（[`accent_of`]，render
//!   与测试共用同一读口），文案只渲染 `message`，**无标题区**（spec
//!   「无标题单段文案」）；
//! - 开/关由 `notice_wake` 前台泵按共享效果队列驱动（dialog 同款：无回调
//!   跨线程、测试 `advance_clock` 按拍）；
//! - 点击（task 4.2）：本条**立即**出槽（本地移除 + 回投
//!   [`NoticeDomain::click`]）—— VM 走与超时同一出队口出槽补位并回投
//!   `Clicked`，迟到的 `Close` 效果按 id 匹配、不误关新条。

use gpui::gpui_kit::base::{TestSupportExt, TestTextExt};
use gpui::gpui_kit::component::{ActiveTheme, Theme};
use gpui::gpui_kit::{
    Anchor, Context, Hsla, InteractiveElement, IntoElement, ParentElement, Render,
    StatefulInteractiveElement, Styled, Window, anchored, deferred, div, point, px,
};

use crate::contract::{NoticeId, NoticeLevel, NoticeSpec};
use crate::vm::NoticeDomain;

/// 提示条与窗口边缘的留白。
const NOTICE_MARGIN: f32 = 12.;

/// 提示条固定宽度（右下角堆叠的单条宽度）。
const NOTICE_WIDTH: f32 = 360.;

/// 屏上的一条提示条（上屏顺序 = 堆叠顺序）。
#[derive(Clone, Debug, PartialEq)]
pub struct NoticeRow {
    /// 提示条标识（出槽按 id 点名）。
    pub id: NoticeId,
    /// 规格（级别 + 单段文案）。
    pub spec: NoticeSpec,
}

/// 级别 → 提示条强调色（**render 与测试共用同一读口** —— spec「三级别
/// 可区分」的判据面：三色两两互异）。
///
/// 级别只决定配色与通道/时限，不改变点击消亡与反馈语义（spec「消息级别
/// 呈现」）。
pub fn accent_of(level: NoticeLevel, theme: &Theme) -> Hsla {
    match level {
        NoticeLevel::Info => theme.foreground,
        NoticeLevel::Warning => theme.warning,
        NoticeLevel::Error => theme.danger,
    }
}

/// dialog overlay 实体同形的常驻 overlay（`TerminalApp` 持有；无条时渲染
/// 零尺寸占位）。
pub struct NoticeView {
    /// 提示条域句柄（点击回投；构造期注入，不回访 `TerminalApp`）。
    notice: NoticeDomain,
    /// 屏上条目（泵按效果增删）。
    rows: Vec<NoticeRow>,
}

// 注: `rows` / `is_empty` 是 task 4.1/4.2 的测试缝 —— 生产路径只走
// `show`/`close`/`click`。
impl NoticeView {
    /// 构造（`TerminalApp::new` 调用；只存句柄，不读 app）。
    pub fn new(notice: NoticeDomain) -> Self {
        Self {
            notice,
            rows: Vec::new(),
        }
    }

    /// 屏上条目（测试/诊断读口）。
    pub fn rows(&self) -> &[NoticeRow] {
        &self.rows
    }

    /// 是否有条在屏。
    pub fn is_empty(&self) -> bool {
        self.rows.is_empty()
    }

    /// 上屏（`notice_wake` 泵调用；同 id 幂等 —— 重复 `Show` 不叠行）。
    pub fn show(&mut self, id: NoticeId, spec: NoticeSpec, cx: &mut Context<Self>) {
        self.rows.retain(|r| r.id != id);
        self.rows.push(NoticeRow { id, spec });
        cx.notify();
    }

    /// 出槽（泵调用；**按 id 匹配** —— 迟到的 `Close` 不误关新条）。
    pub fn close(&mut self, id: NoticeId, cx: &mut Context<Self>) {
        let before = self.rows.len();
        self.rows.retain(|r| r.id != id);
        if self.rows.len() != before {
            cx.notify();
        }
    }

    /// 点击（spec「点击立即出槽」）：本条**立即**从屏上消失（不等泵拍），
    /// 并回投域 —— VM 与超时同一出队口出槽、补位、回投 `Clicked`。
    pub fn click(&mut self, id: NoticeId, cx: &mut Context<Self>) {
        let before = self.rows.len();
        self.rows.retain(|r| r.id != id);
        if self.rows.len() != before {
            cx.notify();
        }
        self.notice.click(id);
    }
}

impl Render for NoticeView {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        if self.rows.is_empty() {
            // 无条: 零尺寸占位 —— 不占 flex 空间、不拦点击。
            return div().size_0().into_any_element();
        }
        let viewport = window.viewport_size();
        let theme_bg = cx.theme().background;
        let theme_fg = cx.theme().foreground;
        // 先算配色再开监听器 (同 cx 的可变借用错开)
        let pending: Vec<(NoticeId, NoticeLevel, String, Hsla)> = self
            .rows
            .clone()
            .into_iter()
            .map(|row| {
                let accent = accent_of(row.spec.level, cx.theme());
                (row.id, row.spec.level, row.spec.message, accent)
            })
            .collect();

        let mut stack = div()
            .id("notice-stack")
            .test_support()
            .flex()
            .flex_col()
            .items_end()
            .gap_2();

        for (id, level, message, accent) in pending {
            let on_click = cx.listener(move |view, _ev, _window, cx| view.click(id, cx));
            stack = stack.child(
                div()
                    .id(format!("notice-row-{}-{}", level.as_str(), id.0))
                    .test_support()
                    .flex()
                    .items_start()
                    .gap_2()
                    .w(px(NOTICE_WIDTH))
                    .px_3()
                    .py_2()
                    .border_1()
                    .rounded_md()
                    .border_color(accent)
                    .bg(theme_bg)
                    .cursor_pointer()
                    .on_click(on_click)
                    .child(
                        div()
                            .id("notice-message")
                            .test_support()
                            .text_color(theme_fg)
                            .child(message.clone())
                            .test_text(message),
                    ),
            );
        }

        // 右下角贴边: 锚点 = 窗口右下角, 负 offset 内缩留白 (design D5)。
        deferred(
            anchored()
                .anchor(Anchor::BottomRight)
                .position(point(viewport.width, viewport.height))
                .offset(point(px(-NOTICE_MARGIN), px(-NOTICE_MARGIN)))
                .child(stack),
        )
        .into_any_element()
    }
}

#[cfg(test)]
#[path = "tests.rs"]
mod tests;
