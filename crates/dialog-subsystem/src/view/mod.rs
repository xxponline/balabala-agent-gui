//! **view 块**：dialog overlay 三型组件（change `add-dialog-module` task 5.1；
//! design D5：**同窗口 overlay** —— 不开新窗口、不走原生 `rfd`；change
//! `align-dialog-crate` 自主 crate `src/view/dialog` 迁入本 crate）。
//!
//! 构造期注入域句柄 [`DialogDomain`]（`detail-content` view 同形 —— 面板
//! 只表达语义、不触 `TerminalApp`）；效果泵（`dialog_wake`）留 bin。
//!
//! - 单槽渲染（[`DialogFrame`]）：与 `app.rs` 的 `dialog_op` 单槽纪律同形，
//!   同时至多一框；
//! - 开/关由 `app.rs` 的 `dialog_wake` 前台泵按共享效果队列驱动（asset
//!   wake 同款：**无回调跨线程**、测试 `advance_clock` 按拍）—— 服务侧零
//!   面板触碰（spec: 服务侧 SHALL NOT 触碰面板实体）；
//! - 答复通路（task 5.3）：确认/提交/取消三键 → `DialogDomain::answer`
//!   （取消送**该框型的默认反馈经同一回执**，design D6；输入框提交带
//!   `InputDecision::Confirm`）；通知框 dismiss → `DialogDomain::cancel`
//!   （无回执，spec「通知框无回执」）。
//!
//! 呈现走 `deferred(anchored(...))`（gpui-base `Dialog` 同款）—— 盖在
//! 整窗之上、不参与父级 flex 布局。

use gpui_kit::base::{TestSupportExt, TestTextExt};
use gpui_kit::component::ActiveTheme;
use gpui_kit::component::input::{Input, InputState};
use gpui_kit::{
    AppContext, Context, Entity, InteractiveElement, IntoElement, ParentElement, Render,
    StatefulInteractiveElement, Styled, Window, anchored, deferred, div, point, px,
};

use crate::{Answer, DialogDomain, DialogId, DialogSpec, InputDecision, MessageLevel};

/// 当前呈现的弹框（单槽；`DialogVM` 保证同时至多一个 `Open` 在途）。
#[derive(Clone, Debug, PartialEq)]
pub struct DialogFrame {
    /// 弹框标识（答复/关闭都按它点名）。
    pub id: DialogId,
    /// 规格（含 `Input` 预填文本；取消回执值见 [`DialogSpec::default_answer`]）。
    pub spec: DialogSpec,
}

/// dialog overlay 实体（`TerminalApp` 常驻持有；无框时渲染零尺寸占位）。
pub struct DialogView {
    /// dialog 域句柄（答复回投；构造期注入，不回访 `TerminalApp`）。
    dialog: DialogDomain,
    /// 单槽（同 `dialog_op` 纪律）。
    frame: Option<DialogFrame>,
    /// `Input` 型的输入实体（首帧惰性建 —— `InputState::new` 要 window）。
    input: Option<Entity<InputState>>,
    /// `Select` 型当前选中项的隐藏 id（`open`/`close` 清零）。
    selected: Option<String>,
}

// 注: `frame` / `is_open` / `set_input` / `input_value` 是 task 5.1/5.3 的
// 测试缝 —— 生产路径只走 `open`/`close`/三个按钮体。
#[allow(dead_code)]
impl DialogView {
    /// 构造（`TerminalApp::new` 调用；只存句柄，不读 app）。
    pub fn new(dialog: DialogDomain) -> Self {
        Self {
            dialog,
            frame: None,
            input: None,
            selected: None,
        }
    }

    /// 当前帧（测试/诊断读口）。
    pub fn frame(&self) -> Option<&DialogFrame> {
        self.frame.as_ref()
    }

    /// 是否有框在呈现。
    pub fn is_open(&self) -> bool {
        self.frame.is_some()
    }

    /// 开框（`dialog_wake` 泵调用；单槽覆盖 —— 迟到的 `Open` 直接顶掉）。
    pub fn open(&mut self, id: DialogId, spec: DialogSpec, cx: &mut Context<Self>) {
        self.frame = Some(DialogFrame { id, spec });
        // 换框重建输入 (下帧 ensure_input 按新规格预填)；选择态清零
        self.input = None;
        self.selected = None;
        cx.notify();
    }

    /// 关框（泵调用；**按 id 匹配** —— 迟到的 `Close` 不误关新框）。
    pub fn close(&mut self, id: DialogId, cx: &mut Context<Self>) {
        if self.frame.as_ref().is_some_and(|f| f.id == id) {
            self.frame = None;
            self.input = None;
            self.selected = None;
            cx.notify();
        }
    }

    // ---- 答复通路（task 5.3；按钮体与测试缝共用） ----

    /// 确认键（按框型分支）：
    /// - `Confirm` → `Answer::Confirm(true)`；
    /// - `Select` → 仅当已选中某项时发 `{Confirm, Some(id)}`；未选中不发
    ///   回执、不关框（change `iterate-handoff-forward-dialog` 2.2）。
    pub fn confirm(&mut self, _cx: &mut Context<Self>) {
        let Some(frame) = self.frame.clone() else {
            return;
        };
        match &frame.spec {
            DialogSpec::Confirm { .. } => {
                self.dialog.answer(frame.id, Answer::Confirm(true));
            }
            DialogSpec::Select { options, .. } => {
                let chosen = self
                    .selected
                    .clone()
                    .filter(|id| options.iter().any(|o| &o.id == id));
                if let Some(id) = chosen {
                    self.dialog.answer(
                        frame.id,
                        Answer::Select {
                            decision: InputDecision::Confirm,
                            id: Some(id),
                        },
                    );
                }
            }
            _ => {}
        }
    }

    /// 选中单选框某项（按隐藏 id；不在选项集内忽略）。
    pub fn select(&mut self, id: &str, cx: &mut Context<Self>) {
        let Some(frame) = self.frame.as_ref() else {
            return;
        };
        if let DialogSpec::Select { options, .. } = &frame.spec
            && options.iter().any(|o| o.id == id)
        {
            self.selected = Some(id.to_string());
            cx.notify();
        }
    }

    /// 当前选中项的隐藏 id（测试/诊断读口）。
    pub fn selected(&self) -> Option<&str> {
        self.selected.as_deref()
    }

    /// 反馈框「取消」/ 关闭键：**送该框型的默认反馈经同一回执**
    /// （design D6 —— 与超时兜底不可区分；输入框得 `{Cancel, None}`）；通知框 → dismiss（无回执）。
    pub fn cancel(&mut self, _cx: &mut Context<Self>) {
        let Some(frame) = self.frame.clone() else {
            return;
        };
        match frame.spec.default_answer() {
            Some(answer) => {
                self.dialog.answer(frame.id, answer);
            }
            None => {
                // 通知框: 无回执, dismiss 即出队
                self.dialog.cancel(frame.id);
            }
        }
    }

    /// 输入框「确定」：提交当前文本（原始文本不折空，规范化归发起方）。
    pub fn submit(&mut self, cx: &mut Context<Self>) {
        let Some(frame) = self.frame.clone() else {
            return;
        };
        let Some(input) = self.input.clone() else {
            return;
        };
        let text = input.read(cx).value().to_string();
        self.dialog.answer(
            frame.id,
            Answer::Input {
                decision: InputDecision::Confirm,
                value: Some(text),
            },
        );
    }

    /// 注入输入文本（测试缝；`set_value` 要 window —— `update_window` 驱动）。
    pub fn set_input(&mut self, text: &str, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(input) = self.input.clone() {
            input.update(cx, |state, cx| state.set_value(text, window, cx));
        }
    }

    /// 读当前输入文本（测试缝）。
    pub fn input_value(&self, cx: &gpui_kit::App) -> Option<String> {
        self.input
            .as_ref()
            .map(|i| i.read(cx).value().to_string())
    }

    /// 首帧建输入 + 按 `prefill` 预填（`InputState::new` 要 window ——
    /// `GeneralSettingsView::ensure_input` 同款）。
    fn ensure_input(&mut self, frame: &DialogFrame, window: &mut Window, cx: &mut Context<Self>) {
        if !matches!(frame.spec, DialogSpec::Input { .. }) {
            self.input = None;
            return;
        }
        if self.input.is_some() {
            return;
        }
        let input = cx.new(|cx| InputState::new(window, cx));
        if let DialogSpec::Input { prefill, .. } = &frame.spec
            && !prefill.is_empty()
        {
            input.update(cx, |state, cx| state.set_value(prefill.as_str(), window, cx));
        }
        self.input = Some(input);
    }
}

impl Render for DialogView {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let Some(frame) = self.frame.clone() else {
            // 单槽空: 零尺寸占位 —— 不占 flex 空间、不拦点击。
            return div().size_0().into_any_element();
        };
        self.ensure_input(&frame, window, cx);

        let title = frame.spec.title().to_string();
        let message = frame.spec.message().to_string();
        let theme_border = cx.theme().border;
        let theme_bg = cx.theme().background;
        let theme_fg = cx.theme().foreground;

        let on_cancel = cx.listener(|view, _ev, _window, cx| view.cancel(cx));
        let on_confirm = cx.listener(|view, _ev, _window, cx| view.confirm(cx));
        let on_submit = cx.listener(|view, _ev, _window, cx| view.submit(cx));

        let mut card = div()
            .id("dialog-card")
            .flex()
            .flex_col()
            .gap_2()
            .p_4()
            .w(px(440.))
            .border_1()
            .rounded_md()
            .border_color(theme_border)
            .bg(theme_bg)
            .child(
                div()
                    .id("dialog-title")
                    .text_lg()
                    .text_color(theme_fg)
                    .child(title.clone())
                    .test_text(title),
            )
            .child(
                div()
                    .id("dialog-message")
                    .text_color(theme_fg)
                    .child(message.clone())
                    .test_text(message),
            );
        if let Some(level) = frame.spec.level() {
            let level_color = match level {
                MessageLevel::Info => theme_fg,
                MessageLevel::Warning => cx.theme().warning,
                MessageLevel::Error => cx.theme().danger,
            };
            card = card.child(
                div()
                    .id("dialog-level")
                    .text_xs()
                    .text_color(level_color)
                    .child(level.as_str())
                    .test_text(level.as_str()),
            );
        }

        match &frame.spec {
            DialogSpec::Confirm { .. } => {
                // 反馈框只给明确的确认/取消两键 (design D6: 结构上保证必须给答案)
                card = card.child(
                    div()
                        .id("dialog-buttons")
                        .flex()
                        .gap_2()
                        .justify_end()
                        .child(
                            div()
                                .id("dialog-cancel")
                                .cursor_pointer()
                                .px_2()
                                .py_1()
                                .border_1()
                                .rounded_md()
                                .border_color(theme_border)
                                .on_click(on_cancel)
                                .child(div().child("取消").test_text("取消")),
                        )
                        .child(
                            div()
                                .id("dialog-confirm")
                                .cursor_pointer()
                                .px_2()
                                .py_1()
                                .border_1()
                                .rounded_md()
                                .border_color(theme_border)
                                .on_click(on_confirm)
                                .child(div().child("确认").test_text("确认")),
                        ),
                );
            }
            DialogSpec::Input { .. } => {
                if let Some(input) = self.input.clone() {
                    card = card.child(
                        div()
                            .id("dialog-input")
                            .w_full()
                            .child(Input::new(&input).w_full()),
                    );
                }
                card = card.child(
                    div()
                        .id("dialog-buttons")
                        .flex()
                        .gap_2()
                        .justify_end()
                        .child(
                            div()
                                .id("dialog-cancel")
                                .cursor_pointer()
                                .px_2()
                                .py_1()
                                .border_1()
                                .rounded_md()
                                .border_color(theme_border)
                                .on_click(on_cancel)
                                .child(div().child("取消").test_text("取消")),
                        )
                        .child(
                            div()
                                .id("dialog-submit")
                                .cursor_pointer()
                                .px_2()
                                .py_1()
                                .border_1()
                                .rounded_md()
                                .border_color(theme_border)
                                .on_click(on_submit)
                                .child(div().child("确定").test_text("确定")),
                        ),
                );
            }
            DialogSpec::Select { options, .. } => {
                // 一列单选项（只显示 label，id 不呈现）+ 取消/确认
                let selected = self.selected.clone();
                let mut list = div().id("dialog-options").flex().flex_col().gap_1();
                for (ix, opt) in options.iter().enumerate() {
                    let opt_id = opt.id.clone();
                    let on_select = cx.listener(move |view, _ev, _window, cx| {
                        view.select(&opt_id, cx);
                    });
                    let is_selected = selected.as_deref() == Some(opt.id.as_str());
                    list = list.child(
                        div()
                            .id(format!("dialog-option-{ix}"))
                            .test_support()
                            .cursor_pointer()
                            .px_2()
                            .py_1()
                            .flex()
                            .items_center()
                            .gap_2()
                            .on_click(on_select)
                            .child(div().child(if is_selected { "◉" } else { "○" }))
                            .child(div().child(opt.label.clone()).test_text(opt.label.clone())),
                    );
                }
                card = card
                    .child(list)
                    .child(
                        div()
                            .id("dialog-buttons")
                            .flex()
                            .gap_2()
                            .justify_end()
                            .child(
                                div()
                                    .id("dialog-cancel")
                                    .cursor_pointer()
                                    .px_2()
                                    .py_1()
                                    .border_1()
                                    .rounded_md()
                                    .border_color(theme_border)
                                    .on_click(on_cancel)
                                    .child(div().child("取消").test_text("取消")),
                            )
                            .child(
                                div()
                                    .id("dialog-confirm")
                                    .cursor_pointer()
                                    .px_2()
                                    .py_1()
                                    .border_1()
                                    .rounded_md()
                                    .border_color(theme_border)
                                    .on_click(on_confirm)
                                    .child(div().child("确认").test_text("确认")),
                            ),
                    );
            }
            DialogSpec::Notice { .. } => {
                // 通知框只有 dismiss (无回执, spec「通知框无回执」)
                card = card.child(
                    div()
                        .id("dialog-buttons")
                        .flex()
                        .gap_2()
                        .justify_end()
                        .child(
                            div()
                                .id("dialog-dismiss")
                                .cursor_pointer()
                                .px_2()
                                .py_1()
                                .border_1()
                                .rounded_md()
                                .border_color(theme_border)
                                .on_click(on_cancel)
                                .child(div().child("关闭").test_text("关闭")),
                        ),
                );
            }
        }

        let viewport = window.viewport_size();
        deferred(
            anchored()
                .position(point(px(0.), px(0.)))
                .child(
                    div()
                        .id("dialog-overlay")
                        .test_support()
                        .absolute()
                        .top_0()
                        .left_0()
                        .w(viewport.width)
                        .h(viewport.height)
                        .flex()
                        .items_center()
                        .justify_center()
                        .occlude()
                        // 模态背景: 挡住下层交互 (presses stay off the backdrop)
                        .bg(gpui_kit::rgba(0x000000).opacity(0.45))
                        .child(card),
                ),
        )
        .into_any_element()
    }
}

#[cfg(test)]
#[path = "tests.rs"]
mod tests;
