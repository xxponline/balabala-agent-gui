//! 书信链 viewer —— change add-missive-chain-detail task 3.1：第三个 viewer
//! （[`super::text::PureTextView`] / [`super::md::MdView`] 并列），v1 全量
//! 渲染链（标题 / from→to / 状态 / 时间戳 / 正文）+ loading / 错误态。
//! change add-agent-ask-tool：链尾携带**回答框**（内容仍只读 —— 输入是
//! 动作面不是编辑器，spec: All viewers are read-only 已修订）。
//!
//! **构造期零读取**（与文件 viewer 同纪律）：链数据经 `DetailDomain`
//! 快照落地 —— 视图只渲染域持有的链（spec: Views render only from
//! domain-held content）。签标题 = 链头标题（邮件线程 subject 语义，
//! design D6），链未达时占位 `书信 #<id>`。
//!
//! 显示样式细化（选中行高亮、时间格式化、排版）留下一期 —— v1 只钉
//! 字段在场与状态换页。

use missive_service::contract::{MissiveInfo, Status};

use gpui_kit::base::TestTextExt;
use gpui_kit::base::dock::PanelEvent;
use gpui_kit::component::ActiveTheme;
use gpui_kit::component::dock::BasePanel;
use gpui_kit::component::dock::Panel as ComponentPanel;
use gpui_kit::component::input::{Textarea, TextareaState};
use gpui_kit::{
    AnyElement, App, AppContext, Context, Entity, EventEmitter, Focusable, FocusHandle,
    InteractiveElement, IntoElement, ParentElement, Render, SharedString, StatefulInteractiveElement,
    Styled, Subscription, TestSupportExt, Window, div,
};

use crate::view::common;
use crate::vm::{AnswerFlow, DetailDomain, EntryBody, EntryState, ObjectKey};

/// 书信链只读 viewer 实体（spec: missive chain viewer）。
pub struct MissiveChainView {
    /// tab 标题 = 链头标题（未达占位 `书信 #<id>`；`title()` 直读，
    /// 测试经此断言两阶段）。
    pub title: SharedString,
    /// 锚 id（entry 键；一链一签的身份）。
    anchor: i64,
    /// 域句柄（链数据唯一来源 —— 面板零存储）。
    detail: DetailDomain,
    /// 焦点 handle（面板自身 —— 无 editor，键盘路由到面板即可）。
    focus: FocusHandle,
    /// 回答输入框（首帧惰性建；文本住视图 —— spec: failure keeps the
    /// box with its text）。
    answer_input: Option<Entity<TextareaState>>,
    /// 输入变化订阅（drop 即退订）。
    _answer_sub: Option<Subscription>,
    /// 当前回答目标（链内 `new` 书信 id）；变化即清空输入 —— 防跨问残留。
    last_target: Option<i64>,
    /// 唤醒任务（实体 drop 即取消）。
    _wake: gpui_kit::Task<()>,
}

impl MissiveChainView {
    /// 以域句柄构造（**不取链**；entry 由 VM 先开签立好，链随后落地）。
    pub fn new(
        anchor: i64,
        detail: DetailDomain,
        _window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let focus = cx.focus_handle();
        let wake = common::spawn_wake(cx, detail.clone());
        Self {
            title: SharedString::from(format!("书信 #{anchor}")),
            anchor,
            detail,
            focus,
            answer_input: None,
            _answer_sub: None,
            last_target: None,
            _wake: wake,
        }
    }

    /// 链 entry（域快照读口；无 entry / 形态不符 = `None`，防御渲染）。
    fn entry(&self) -> Option<(EntryState, Vec<MissiveInfo>, i64, AnswerFlow)> {
        let snap = self.detail.snapshot()?;
        let entry = snap.entries.get(&ObjectKey::Missive(self.anchor))?;
        match &entry.body {
            EntryBody::Missive {
                chain,
                selected,
                answer,
                ..
            } => Some((
                entry.state.clone(),
                chain.clone(),
                *selected,
                answer.clone(),
            )),
            EntryBody::File { .. } => None,
        }
    }

    /// 标题刷新（design D6：链头标题；未达 = 占位）。
    fn refresh_title(&mut self) {
        let head = self
            .entry()
            .and_then(|(_, chain, _, _)| chain.first().map(|m| m.title.clone()));
        let title = head
            .map(SharedString::from)
            .unwrap_or_else(|| SharedString::from(format!("书信 #{}", self.anchor)));
        if self.title != title {
            self.title = title;
        }
    }

    /// 测试缝：直写回答框文本（与用户编辑同源：`set_value`）。
    pub fn set_answer_text(&mut self, text: &str, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(input) = self.answer_input.clone() {
            input.update(cx, |state, cx| state.set_value(text, window, cx));
        }
    }

    /// 测试缝：读回答框文本（失败保文断言用）。
    pub fn answer_text(&self, cx: &App) -> String {
        self.answer_input
            .as_ref()
            .map(|input| input.read(cx).value().to_string())
            .unwrap_or_default()
    }

    /// 回答框（spec: The chain viewer offers an answer box / single-flight）：
    /// 目标 = 链内 `new` 书信；`InFlight` 无提交 handler（单飞）；
    /// `Failed` 点名原因且**不清文本**（spec: keeps the answer for retry）。
    fn answer_box(
        &mut self,
        target: i64,
        flow: &AnswerFlow,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        if self.answer_input.is_none() {
            let input = cx.new(|cx| {
                let mut state = TextareaState::new(window, cx);
                state.set_auto_grow(2, 8, cx);
                state
            });
            self._answer_sub = Some(cx.observe(&input, |_, _, cx| cx.notify()));
            self.answer_input = Some(input);
        }
        let input = self.answer_input.clone().expect("answer input 已建");
        let inflight = *flow == AnswerFlow::InFlight;
        let failed = match flow {
            AnswerFlow::Failed(reason) => Some(reason.clone()),
            _ => None,
        };
        let detail = self.detail.clone();
        let button = div()
            .id("answer-submit")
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
            .child(if inflight {
                "回答 (发送中)"
            } else {
                "回答"
            })
            .test_text(if inflight {
                "回答 (发送中)"
            } else {
                "回答"
            })
            // 单飞双保险（spec: a further activation SHALL dispatch
            // nothing）：在途时 handler 自检拒发；空文不发。
            .on_click(cx.listener(move |this, _: &gpui_kit::ClickEvent, _window, cx| {
                let current = this.entry().map(|(_, _, _, f)| f);
                if current != Some(AnswerFlow::Idle) {
                    return; // 在途 / 无 entry：拒发
                }
                let Some(input) = this.answer_input.clone() else {
                    return;
                };
                let text = input.read(cx).value().to_string();
                if text.trim().is_empty() {
                    return;
                }
                // 只分发，不清文本（失败保留由 Failed 态兑现）。
                detail.answer(target, text);
                cx.notify();
            }));
        div()
            .id("answer-box")
            .test_support()
            .w_full()
            .flex()
            .flex_col()
            .gap_1()
            .px_3()
            .py_2()
            .border_t_1()
            .border_color(cx.theme().border)
            .child(
                div()
                    .text_xs()
                    .text_color(cx.theme().muted_foreground)
                    .child("回答此问")
                    .test_text("回答此问"),
            )
            .child(div().w_full().child(Textarea::new(&input).w_full()))
            .children(failed.map(|reason| {
                div()
                    .text_xs()
                    .text_color(cx.theme().danger)
                    .child(format!("回答失败: {reason}"))
                    .test_text(format!("回答失败: {reason}"))
            }))
            .child(button)
            .into_any_element()
    }
}

/// Failed 错误页（点名原因，绝不伪装内容 —— 书信链措辞；结构与
/// `common::error_page` 同构）。
fn error_page(reason: &str, cx: &App) -> AnyElement {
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
                .child(format!("无法显示书信链: {reason}"))
                .test_text(format!("无法显示书信链: {reason}")),
        )
        .into_any_element()
}

/// 单个链节点（v1 全字段；选中高亮留下一期）。
fn node(m: &MissiveInfo, cx: &App) -> AnyElement {
    div()
        .id(format!("missive-node-{}", m.id))
        .test_support()
        .w_full()
        .flex()
        .flex_col()
        .gap_1()
        .px_3()
        .py_2()
        .border_b_1()
        .border_color(cx.theme().border)
        .child(
            div()
                .text_sm()
                .child(m.title.clone())
                .test_text(m.title.clone()),
        )
        .child(
            div()
                .text_xs()
                .child(format!("{} → {}", m.from, m.to))
                .test_text(format!("{} → {}", m.from, m.to)),
        )
        .child(
            div()
                .text_xs()
                .child(format!(
                    "{} · 创建 {} · 更新 {}",
                    m.status, m.created_at, m.updated_at
                ))
                .test_text(format!(
                    "{} · 创建 {} · 更新 {}",
                    m.status, m.created_at, m.updated_at
                )),
        )
        .child(
            div()
                .text_sm()
                .child(m.content.clone())
                .test_text(m.content.clone()),
        )
        .into_any_element()
}

impl BasePanel for MissiveChainView {
    fn panel_name(&self) -> &'static str {
        "missive-chain-viewer"
    }
    fn closable(&self, _: &App) -> bool {
        true // 链签可关（specs/center-tabs: 签关闭与去重表生命周期）
    }
}

impl ComponentPanel for MissiveChainView {
    fn title(&mut self, _window: &mut Window, _cx: &mut Context<Self>) -> impl IntoElement {
        self.refresh_title();
        div().text_sm().child(self.title.clone())
    }
    fn title_bar(&self, _: &App) -> bool {
        false // 与 text viewer 同款 chrome 策略
    }
    fn inner_padding(&self, _: &App) -> bool {
        false
    }
}

impl EventEmitter<PanelEvent> for MissiveChainView {}

impl Focusable for MissiveChainView {
    fn focus_handle(&self, _: &App) -> FocusHandle {
        self.focus.clone()
    }
}

impl Render for MissiveChainView {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        self.refresh_title();
        let loaded = self.entry();
        let state = loaded
            .as_ref()
            .map(|(s, _, _, _)| s.clone())
            // 无 entry = 开签先于发布的防御渲染（镜像文件 viewer）
            .unwrap_or(EntryState::Loading {
                handle: None,
                pct: 0,
            });
        let body = match &state {
            EntryState::Loading { pct, .. } => common::loading_bar(*pct, cx),
            EntryState::Failed { reason } => error_page(reason, cx),
            // Ready：链体全量渲染（Dirty 不可能落书信形态）+ 回答框
            _ => {
                let (_, chain, _selected, answer) =
                    loaded.as_ref().expect("Ready 必有链 entry");
                // 目标 = 链内待答（`new`）书信；换问/清链即清空输入
                // （防跨问残留；成功后框自行消失）。
                let target = chain
                    .iter()
                    .find(|m| m.status == Status::New)
                    .map(|m| m.id);
                if target != self.last_target {
                    self.last_target = target;
                    if let Some(input) = self.answer_input.clone() {
                        input.update(cx, |state, cx| state.set_value("", window, cx));
                    }
                }
                div()
                    .id("missive-chain-body")
                    .test_support()
                    .w_full()
                    .flex()
                    .flex_1()
                    .flex_col()
                    .children(chain.iter().map(|m| node(m, cx)))
                    .children(
                        target
                            .map(|id| self.answer_box(id, answer, window, cx)),
                    )
                    .into_any_element()
            }
        };
        div()
            .id("missive-chain-pane")
            .test_support()
            // 注册面板 focus handle 参与焦点链（press/input 的 observed
            // focus 走它 —— md 同款；无 editor 时键盘路由到面板）
            .track_focus(&self.focus)
            .size_full()
            .flex()
            .flex_col()
            .bg(cx.theme().background)
            .child(body)
            .into_any_element()
    }
}
