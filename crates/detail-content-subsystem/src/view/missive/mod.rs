//! 书信链 viewer —— change add-missive-chain-detail task 3.1：第三个 viewer
//! （[`super::text::PureTextView`] / [`super::md::MdView`] 并列），v1 全量
//! 渲染链（标题 / from→to / 状态 / 时间戳 / 正文）+ loading / 错误态。
//! change add-agent-ask-tool：链尾携带**回答框**（内容仍只读 —— 输入是
//! 动作面不是编辑器，spec: All viewers are read-only 已修订）。
//! change add-structured-ask-questions：成员按体裁分派渲染分支
//! （`common` / `ask_questions` / `ack_questions`；解析失败落 common
//! 兜底），成员间画分割线（spec: Chain members are visually separated）。
//!
//! **构造期零读取**（与文件 viewer 同纪律）：链数据经 `DetailDomain`
//! 快照落地 —— 视图只渲染域持有的链（spec: Views render only from
//! domain-held content）。签标题 = 链头标题（邮件线程 subject 语义，
//! design D6），链未达时占位 `书信 #<id>`。
//!
//! 显示样式细化（选中行高亮、时间格式化、排版）留下一期 —— v1 只钉
//! 字段在场与状态换页。

use std::collections::HashMap;
use std::sync::Arc;

use app_core::contract::missive::{MissiveInfo, MissiveType, Status};
use app_core::contract::missive_content::parse_ask;

mod ack_questions;
mod ask_questions;
mod common;

use gpui::gpui_kit::base::dock::PanelEvent;
use gpui::gpui_kit::base::{Scrollbar, TestTextExt};
use gpui::gpui_kit::component::ActiveTheme;
use gpui::gpui_kit::component::dock::BasePanel;
use gpui::gpui_kit::component::dock::Panel as ComponentPanel;
use gpui::gpui_kit::component::input::{Textarea, TextareaState};
use gpui::gpui_kit::{
    AnyElement, App, AppContext, Context, Entity, EventEmitter, FocusHandle, Focusable,
    InteractiveElement, IntoElement, ParentElement, Pixels, Point, Render, ScrollHandle,
    SharedString, StatefulInteractiveElement, Styled, Subscription, TestSupportExt, Window, div,
    px,
};

use crate::view::common as view_common;
use crate::vm::{AnswerFlow, EntryBody, EntryState, ObjectKey};
use app_core::contract::detail::DetailVm;

/// 书信链只读 viewer 实体（spec: missive chain viewer）。
pub struct MissiveChainView {
    /// tab 标题 = 链头标题（未达占位 `书信 #<id>`；`title()` 直读，
    /// 测试经此断言两阶段）。
    pub title: SharedString,
    /// 锚 id（entry 键；一链一签的身份）。
    anchor: i64,
    /// 域句柄（链数据唯一来源 —— 面板零存储）。
    detail: Arc<dyn DetailVm>,
    /// 焦点 handle（面板自身 —— 无 editor，键盘路由到面板即可）。
    focus: FocusHandle,
    /// 回答输入框（首帧惰性建；文本住视图 —— spec: failure keeps the
    /// box with its text）。
    answer_input: Option<Entity<TextareaState>>,
    /// 输入变化订阅（drop 即退订）。
    _answer_sub: Option<Subscription>,
    /// 当前回答目标（链内 `new` 书信 id）；变化即清空输入 —— 防跨问残留。
    last_target: Option<i64>,
    /// 表单自答框（3.2）：目标 ask 成员逐题一个 TextareaState（键 =
    /// (成员 id, 题号)；换目标即重建 —— 防跨问残留；文本住视图，spec:
    /// failure keeps the answering surface with its entered text）。
    form_inputs: HashMap<(i64, usize), Entity<TextareaState>>,
    /// 上帧表单目标（变化即重建 `form_inputs`）。
    last_form_target: Option<i64>,
    /// 表单组包错误（空题点名等；换目标即清，成功提交即清）。
    ask_form_error: Option<String>,
    /// 链体滚动句柄（design D4：滚动条 overlay 的视口/偏移来源）。
    chain_scroll: ScrollHandle,
    /// 唤醒任务（实体 drop 即取消）。
    _wake: gpui::gpui_kit::Task<()>,
}

impl MissiveChainView {
    /// 以域句柄构造（**不取链**；entry 由 VM 先开签立好，链随后落地）。
    pub fn new(
        anchor: i64,
        detail: Arc<dyn DetailVm>,
        _window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let focus = cx.focus_handle();
        let wake = view_common::spawn_wake(cx, detail.clone());
        Self {
            title: SharedString::from(format!("书信 #{anchor}")),
            anchor,
            detail,
            focus,
            answer_input: None,
            _answer_sub: None,
            last_target: None,
            form_inputs: HashMap::new(),
            last_form_target: None,
            ask_form_error: None,
            chain_scroll: ScrollHandle::new(),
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

    /// 测试缝：直写某题自答框文本（与用户编辑同源：`set_value`）。
    pub fn set_form_answer_text(
        &mut self,
        target: i64,
        ix: usize,
        text: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if let Some(input) = self.form_inputs.get(&(target, ix)) {
            input.update(cx, |state, cx| state.set_value(text, window, cx));
        }
    }

    /// 测试缝：读某题自答框文本（单一真值断言用）。
    pub fn form_answer_text(&self, target: i64, ix: usize, cx: &App) -> String {
        self.form_inputs
            .get(&(target, ix))
            .map(|input| input.read(cx).value().to_string())
            .unwrap_or_default()
    }

    /// 测试缝：链体滚动读口（offset = 当前偏移；max_offset = 滚动条
    /// 范围 —— `0` 即不超高、不显示滚动条，design D4）。
    pub fn chain_scroll_state(&self) -> (Point<Pixels>, Point<Pixels>) {
        (self.chain_scroll.offset(), self.chain_scroll.max_offset())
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
            .on_click(
                cx.listener(move |this, _: &gpui::gpui_kit::ClickEvent, _window, cx| {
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
                }),
            );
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

/// 表单渲染上下文（3.2/3.3）：目标 ask 成员 id + 逐题自答框实体 +
/// 提交所需的流程态 / 域句柄 / 组包错误（渲染期只读 —— 实体在 render
/// 常备，分支不克隆状态）。
pub(crate) struct AskFormRender {
    /// 表单目标（链内 `new` 的 ask 成员）。
    pub target: i64,
    /// 逐题自答框（键 = (成员 id, 题号)）。
    pub inputs: HashMap<(i64, usize), Entity<TextareaState>>,
    /// 回答流程态（单飞门 + 失败行；与底部答案框同源）。
    pub flow: AnswerFlow,
    /// 域句柄（提交派发经既有 submit 端口）。
    pub detail: Arc<dyn DetailVm>,
    /// 组包错误（空题点名；None = 无错）。
    pub error: Option<String>,
}

/// 单个链节点：共享 chrome（标题 / from→to / 状态时间戳）+ 按体裁分派的
/// 正文（spec: Chain members render by a per-type branch；成员间分割线
/// 在链体层画，见 render）。
fn node(
    m: &MissiveInfo,
    cx: &Context<'_, MissiveChainView>,
    form: Option<&AskFormRender>,
) -> AnyElement {
    div()
        .id(format!("missive-node-{}", m.id))
        .test_support()
        .w_full()
        .flex()
        .flex_col()
        .gap_1()
        .px_3()
        .py_2()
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
        .child(node_body(m, cx, form))
        .into_any_element()
}

/// 正文分派（design D8：每体裁一个分支文件，common 兜底）。
///
/// change add-handoff-to-implement D9：`handoff_to_implement` 无专属渲染
/// 分支 —— 平铺 md 正文自动落 `common` 分支（raw text as markdown）。
fn node_body(
    m: &MissiveInfo,
    cx: &Context<'_, MissiveChainView>,
    form: Option<&AskFormRender>,
) -> AnyElement {
    match m.missive_type {
        MissiveType::AskQuestions => ask_questions::body(m, cx, form),
        MissiveType::AckQuestions => ack_questions::body(m, cx),
        MissiveType::Common | MissiveType::HandoffToImplement => common::body(m, cx),
    }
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
            EntryState::Loading { pct, .. } => view_common::loading_bar(*pct, cx),
            EntryState::Failed { reason } => error_page(reason, cx),
            // Ready：链体全量渲染（Dirty 不可能落书信形态）+ 回答框
            _ => {
                let (_, chain, _selected, answer) = loaded.as_ref().expect("Ready 必有链 entry");
                // 目标 = 链内待答（`new`）书信；换问/清链即清空输入
                // （防跨问残留；成功后框自行消失）。
                let target = chain.iter().find(|m| m.status == Status::New).map(|m| m.id);
                if target != self.last_target {
                    self.last_target = target;
                    if let Some(input) = self.answer_input.clone() {
                        input.update(cx, |state, cx| state.set_value("", window, cx));
                    }
                }
                // ask 目标 → 表单进成员分支，底部答案框不再渲染
                // （spec: An unanswered ask_questions missive gets the
                // question form ... no bottom answer box is rendered）。
                let form_target = target.and_then(|id| {
                    chain
                        .iter()
                        .find(|m| m.id == id && m.missive_type == MissiveType::AskQuestions)
                        .map(|_| id)
                });
                // change add-handoff-to-implement D9 (spec: An unanswered
                // handoff gets no answer box)：`handoff_to_implement` 待答
                // 成员**不渲染回答面** —— 它的动作面是书信面板的 `转发`；
                // 无回答面即连底部答案框一并不出。
                let handoff_target = target.and_then(|id| {
                    chain
                        .iter()
                        .find(|m| m.id == id && m.missive_type == MissiveType::HandoffToImplement)
                        .map(|_| id)
                });
                if form_target != self.last_form_target {
                    self.last_form_target = form_target;
                    self.form_inputs.clear(); // 换目标即重建（防跨问残留）
                    self.ask_form_error = None;
                }
                if let Some(id) = form_target {
                    // 按题数常备自答框（文本住视图；解析失败 = body 落
                    // default 兜底，不建表单）。
                    let payload = chain
                        .iter()
                        .find(|m| m.id == id)
                        .and_then(|m| parse_ask(&m.content).ok());
                    for ix in 0..payload.map(|p| p.questions.len()).unwrap_or(0) {
                        self.form_inputs.entry((id, ix)).or_insert_with(|| {
                            cx.new(|cx| {
                                let mut state = TextareaState::new(window, cx);
                                state.set_auto_grow(2, 8, cx);
                                state
                            })
                        });
                    }
                }
                let form = form_target.map(|id| AskFormRender {
                    target: id,
                    inputs: self.form_inputs.clone(),
                    flow: answer.clone(),
                    detail: self.detail.clone(),
                    error: self.ask_form_error.clone(),
                });
                // design D2：`missives-list` 同款滚动模式 —— 链体超 pane
                // 高度时可垂直滚到链尾（spec: Chain content beyond the pane
                // height is scrollable）；loading / error 是 pane 直接子元素，
                // 不落此滚动区（spec: Loading and error pages stay fixed）。
                div()
                    .id("missive-chain-body")
                    .test_support()
                    .w_full()
                    .flex()
                    .flex_1()
                    .min_h(px(0.)) // flex 子项 min-height auto 会撑开父级
                    .flex_col()
                    .overflow_y_scroll()
                    // design D4：滚动条的偏移/范围来源（句柄住视图）
                    .track_scroll(&self.chain_scroll)
                    .children(chain.iter().enumerate().flat_map(|(ix, m)| {
                        // 成员间分割线（spec: Chain members are visually
                        // separated；首个成员前不画）。
                        (ix > 0)
                            .then(|| {
                                div()
                                    .id(format!("missive-divider-{}", m.id))
                                    .test_support()
                                    .w_full()
                                    .h(px(1.))
                                    .bg(cx.theme().border)
                                    .into_any_element()
                            })
                            .into_iter()
                            .chain(std::iter::once(node(m, cx, form.as_ref())))
                    }))
                    .children(
                        target
                            .filter(|id| form_target != Some(*id) && handoff_target != Some(*id))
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
            // 滚动条 overlay 的定位上下文（design D4）
            .relative()
            .flex()
            .flex_col()
            .bg(cx.theme().background)
            .child(body)
            // 可见滚动条：仅 Ready 链体叠（loading / error 不落滚动区 ——
            // spec: Loading and error pages stay fixed）；内容不超高时
            // `Scrollbar` 自身跳过绘制，短链自然无滚动条。
            .children(
                (!matches!(
                    &state,
                    EntryState::Loading { .. } | EntryState::Failed { .. }
                ))
                .then(|| {
                    div()
                        .id("missive-chain-scrollbar")
                        .test_support()
                        .absolute()
                        .inset_0()
                        .child(Scrollbar::vertical(&self.chain_scroll).viewport_from_layout())
                        .into_any_element()
                }),
            )
            .into_any_element()
    }
}
