//! `ask_questions` 分支（add-structured-ask-questions 3.1/3.2）：结构化
//! 问题的渲染分支 —— 共享 context 一次在题前，逐题 `[index] title` 题头与
//! md 正文；**解析失败落 [`super::common`] 兜底**（spec: unparsable
//! typed content falls back to the default branch）。
//!
//! 表单态（3.2，仅链内 `new` 目标成员）：suggestions 单选预设 + 多行
//! 自答框。**单一真值 = 自答框**（spec: the answer field is the single
//! source of truth）—— 点预设即用其文本覆盖自答框，再编辑以框内文本
//! 为准；没有独立的选中态。

use app_core::contract::missive_content::{QuestionItem, parse_ask};
use app_core::contract::missive::MissiveInfo;

use gpui::gpui_kit::base::TestTextExt;
use gpui::gpui_kit::component::input::Textarea;
use gpui::gpui_kit::component::text::TextView;
use gpui::gpui_kit::component::ActiveTheme;
use gpui::gpui_kit::{
    AnyElement, ClickEvent, Context, InteractiveElement, IntoElement, ParentElement,
    StatefulInteractiveElement, Styled, TestSupportExt, div,
};

use super::{AskFormRender, MissiveChainView};
use crate::vm::{AnswerFlow, ask_form};

/// ask 正文：结构渲染；content 不合 schema → default 兜底。表单目标
/// 成员追加预设与自答框（非目标成员只读结构 —— spec: answering surface
/// only while the chain holds a `new` missive）。
pub(crate) fn body(
    m: &MissiveInfo,
    cx: &Context<'_, MissiveChainView>,
    form: Option<&AskFormRender>,
) -> AnyElement {
    let Ok(payload) = parse_ask(&m.content) else {
        return super::common::body(m, cx);
    };
    let form = form.filter(|f| f.target == m.id);
    let mut container = div()
        .id(format!("missive-ask-{}", m.id))
        .test_support()
        .w_full()
        .flex()
        .flex_col()
        .gap_2()
        .children(
            payload
                .context
                .clone()
                .filter(|c| !c.trim().is_empty())
                .map(|context| {
                    div()
                        .text_sm()
                        .text_color(cx.theme().muted_foreground)
                        .child(context.clone())
                        .test_text(context)
                }),
        )
        .children(
            payload
                .questions
                .iter()
                .enumerate()
                .map(|(ix, question)| question_node(m, ix, question, form, cx)),
        );
    // 提交行（3.3）：全答校验在 vm `ask_form`（空题点名不派发），组包经
    // 既有 submit 端口单飞提交；失败点名保留已填文本（spec: keeps its
    // entered text so the answer can be retried —— Failed 也放行重试）。
    if let Some(form) = form {
        container = container.child(submit_row(m, form, payload.clone(), cx));
    }
    container.into_any_element()
}

/// 提交行：组包错误行 + 失败行 + 提交按钮（单飞门与底部答案框同口径）。
fn submit_row(
    m: &MissiveInfo,
    form: &AskFormRender,
    payload: app_core::contract::missive_content::AskPayload,
    cx: &Context<'_, MissiveChainView>,
) -> AnyElement {
    let inflight = form.flow == AnswerFlow::InFlight;
    let failed = match &form.flow {
        AnswerFlow::Failed(reason) => Some(reason.clone()),
        _ => None,
    };
    let target = form.target;
    let count = payload.questions.len();
    let detail = form.detail.clone();
    let button = div()
        .id(format!("missive-ask-submit-{}", m.id))
        .test_support()
        .px_3()
        .py_1()
        .text_sm()
        .border_1()
        .border_color(cx.theme().border)
        .text_color(if inflight {
            cx.theme().muted_foreground
        } else {
            cx.theme().foreground
        })
        .child(if inflight { "提交 (发送中)" } else { "提交" })
        .test_text(if inflight { "提交 (发送中)" } else { "提交" })
        // 单飞双保险（spec: a further activation SHALL dispatch nothing）；
        // Failed 放行重试（域侧同口径）。
        .on_click(cx.listener(
            move |this, _: &ClickEvent, _window, cx| {
                let current = this.entry().map(|(_, _, _, f)| f);
                if current == Some(AnswerFlow::InFlight) || current.is_none() {
                    return;
                }
                let answers: Vec<String> = (0..count)
                    .map(|ix| {
                        this.form_inputs
                            .get(&(target, ix))
                            .map(|input| input.read(cx).value().to_string())
                            .unwrap_or_default()
                    })
                    .collect();
                match ask_form::compose_form(&payload, &answers) {
                    Ok(text) => {
                        this.ask_form_error = None;
                        detail.answer(target, text);
                    }
                    Err(message) => {
                        // 空题点名：不派发（spec: nothing SHALL be dispatched
                        // and the form SHALL name the questions lacking an answer）。
                        this.ask_form_error = Some(message);
                    }
                }
                cx.notify();
            },
        ));
    div()
        .id(format!("missive-ask-submit-row-{}", m.id))
        .test_support()
        .w_full()
        .flex()
        .flex_col()
        .gap_1()
        .children(form.error.clone().map(|message| {
            let line = format!("无法提交: {message}");
            div()
                .text_xs()
                .text_color(cx.theme().danger)
                .child(line.clone())
                .test_text(line)
        }))
        .children(failed.map(|reason| {
            let line = format!("回答失败: {reason}");
            div()
                .text_xs()
                .text_color(cx.theme().danger)
                .child(line.clone())
                .test_text(line)
        }))
        .child(button)
        .into_any_element()
}

/// 单题：`[index] title` 题头 + md 正文（表单态追加预设与自答框）。
fn question_node(
    m: &MissiveInfo,
    ix: usize,
    question: &QuestionItem,
    form: Option<&AskFormRender>,
    cx: &Context<'_, MissiveChainView>,
) -> AnyElement {
    let label = match question.index.as_deref() {
        Some(index) => format!("[{index}] {}", question.title),
        None => question.title.clone(),
    };
    let mut node = div()
        .id(format!("missive-question-{}-{ix}", m.id))
        .test_support()
        .w_full()
        .flex()
        .flex_col()
        .gap_1()
        .child(div().text_sm().child(label.clone()).test_text(label))
        .child(
            TextView::markdown(
                format!("missive-question-md-{}-{ix}", m.id),
                question.content.clone(),
            )
            .stream_fade(false)
            .w_full(),
        );

    let Some(form) = form else {
        return node.into_any_element();
    };

    // 单选预设：点击即覆盖自答框（spec: activating a preset SHALL replace
    // the field's text with that suggestion's text）。
    if let Some(suggestions) = question
        .suggestions
        .as_ref()
        .filter(|list| !list.is_empty())
    {
        let input = form.inputs.get(&(m.id, ix)).cloned();
        node = node.child(
            div()
                .id(format!("missive-presets-{}-{ix}", m.id))
                .test_support()
                .w_full()
                .flex()
                .flex_row()
                .flex_wrap()
                .gap_1()
                .children(suggestions.iter().enumerate().map(|(sx, suggestion)| {
                    let text = suggestion.clone();
                    let fill = input.clone();
                    div()
                        .id(format!("missive-preset-{}-{ix}-{sx}", m.id))
                        .test_support()
                        .px_2()
                        .py_1()
                        .text_sm()
                        .border_1()
                        .border_color(cx.theme().border)
                        .cursor_pointer()
                        .child(text.clone())
                        .test_text(text.clone())
                        .on_click(cx.listener(
                            move |_, _: &ClickEvent, window, cx| {
                                if let Some(fill) = fill.clone() {
                                    fill.update(cx, |state, cx| {
                                        state.set_value(&text, window, cx);
                                    });
                                }
                                cx.notify();
                            },
                        ))
                })),
        );
    }

    // 多行自答框（文本住视图；实体由 render 按题数常备）。
    if let Some(input) = form.inputs.get(&(m.id, ix)) {
        node = node.child(div().w_full().child(Textarea::new(input).w_full()));
    }

    node.into_any_element()
}
