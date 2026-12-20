//! `missives` debug section 视图（change add-missive-subsystem design D9）。
//!
//! 结构化调用面：操作选择器（来自 [`crate::ops::op_specs`]）+ 手写 JSON
//! 文本框 + Validate & Call。JSON 先经 op-schema 形状校验，**校验失败不
//! 分发**、字段级错误就地显示；校验通过后把强类型请求交给宿主窄缝，由
//! 宿主经总线 ask 到书信服务 —— 与 GUI / 未来 agent 同一条路径，没有旁路
//! （spec: no bypass of service invariants）。
//!
//! 服务拒绝（例如前驱状态不合法）作为可见错误行显示；成功则清空错误。
//! 视图同时展示服务发布的当前视图（新建书信无需重启即出现在这里）。
//!
//! **构造无 window**（debug section 工厂签名 `fn(&str, &mut Context<TerminalApp>)`）
//! —— 文本框实体在首帧渲染时惰性创建（lua-index 同款）。

use std::sync::Arc;
use std::time::Duration;

use gpui::gpui_kit::base::TestTextExt;
use gpui::gpui_kit::component::ActiveTheme;
use gpui::gpui_kit::component::input::{Textarea, TextareaState};
use gpui::gpui_kit::{
    App, AppContext, ClickEvent, Context, Entity, InteractiveElement, IntoElement, ParentElement,
    Render, StatefulInteractiveElement, Styled, Subscription, Task, TestSupportExt, Window, div,
};
use app_core::schema::FieldError;

use crate::contract::{MissiveSnapshot, OpResult};
use crate::ops::{self, ParsedRequest};

/// 面向 GUI 宿主的窄缝（形态对齐 `LuaHost` / `CppHost`）：视图只表达语义，
/// 不触 `TerminalApp` 类型 —— 宿主实现由 binary 侧提供。
pub trait MissivesDebugHost: Send + Sync + 'static {
    /// 服务发布的当前视图镜像（展示用）。
    fn snapshot(&self, cx: &App) -> Option<MissiveSnapshot>;

    /// 分发已校验的强类型请求（宿主经总线 ask）；同步发送失败返回文案。
    fn dispatch(&self, request: ParsedRequest, cx: &mut App) -> Result<(), String>;

    /// 最近一次服务回执 `(序号, 结果)` —— 视图按序号只消费新回执。
    fn result(&self, cx: &App) -> Option<(u64, OpResult)>;
}

/// 结构化调用视图。
pub struct MissivesDebugView {
    host: Arc<dyn MissivesDebugHost>,
    /// 当前选中的操作下标（`ops::op_specs()` 顺序）。
    selected: usize,
    /// JSON 输入框（首帧惰性创建）。
    input: Option<Entity<TextareaState>>,
    /// 输入变化订阅（drop 即退订）。
    _sub: Option<Subscription>,
    /// 最近一次校验的字段级错误（空 = 无错误）。
    pub errors: Vec<FieldError>,
    /// 本地错误（JSON 解析/分发失败）。
    pub local_error: Option<String>,
    /// 最近消费的服务回执序号。
    last_result_seq: u64,
    /// 最近渲染/轮询看到的发布视图代数（外部变更也推动重绘）。
    last_snapshot_generation: Option<u64>,
    /// 最近一次服务回执（显示用）。
    pub outcome: Option<OpResult>,
    /// 回执轮询（100ms）：服务是异步回执，视图不能只靠渲染路径拉取 ——
    /// 否则点 Call 后要等外部重绘（切焦点等）才看得到结果。
    /// 实体亡（关签）即停（lua-index tick 同款）。
    _tick: Task<()>,
}

impl MissivesDebugView {
    /// 构造视图（无 window —— 输入框首帧再建）。
    pub fn new(cx: &mut Context<Self>, host: Arc<dyn MissivesDebugHost>) -> Self {
        // 服务回执经宿主异步落地（bus pump）；视图自己按短周期拉取并
        // notify，否则「点 Call → 结果可见」之间缺一次重绘触发。
        let tick = cx.spawn(async move |this, cx: &mut gpui::gpui_kit::AsyncApp| {
            loop {
                cx.background_executor()
                    .timer(Duration::from_millis(100))
                    .await;
                let Some(view) = this.upgrade() else {
                    break;
                };
                view.update(cx, |view, cx| {
                    if view.poll_changes(cx) {
                        cx.notify();
                    }
                });
            }
        });
        // 默认选中第一个操作；首次渲染时按其模板填充。
        Self {
            host,
            selected: 0,
            input: None,
            _sub: None,
            errors: Vec::new(),
            local_error: None,
            last_result_seq: 0,
            last_snapshot_generation: None,
            outcome: None,
            _tick: tick,
        }
    }

    /// 当前操作 id。
    fn op_id(&self) -> &'static str {
        ops::op_specs()
            .get(self.selected)
            .map(|spec| spec.op)
            .unwrap_or(crate::contract::KIND_CREATE)
    }

    /// 首帧一次性建输入框（模板 = 当前操作的 JSON 起点）。
    fn ensure_input(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.input.is_some() {
            return;
        }
        let template = ops::template_for(self.op_id());
        let input = cx.new(|cx| {
            let mut state = TextareaState::new(window, cx);
            state.set_auto_grow(8, 24, cx);
            state.set_value(template, window, cx);
            state
        });
        self._sub = Some(cx.observe(&input, |_, _, cx| cx.notify()));
        self.input = Some(input);
    }

    /// 选择操作：重置模板与错误（window 用于写输入框）。
    pub fn select_op(&mut self, index: usize, window: &mut Window, cx: &mut Context<Self>) {
        let specs = ops::op_specs();
        if index >= specs.len() {
            return;
        }
        self.selected = index;
        self.errors.clear();
        self.local_error = None;
        if let Some(input) = self.input.clone() {
            let template = ops::template_for(specs[index].op);
            input.update(cx, |state, cx| state.set_value(template, window, cx));
        }
        cx.notify();
    }

    /// 校验并分发当前输入（按钮与测试共用缝）。
    ///
    /// **形状校验不过 = 什么都不发**（spec: Invalid input … dispatch nothing）。
    pub fn submit(&mut self, cx: &mut Context<Self>) {
        let Some(input) = self.input.clone() else {
            return;
        };
        let raw = input.read(cx).value().to_string();
        let op = self.op_id();
        match ops::parse(op, &raw) {
            Ok(request) => {
                self.errors.clear();
                self.local_error = None;
                if let Err(message) = self.host.dispatch(request, cx) {
                    self.local_error = Some(message);
                }
            }
            Err(errors) => {
                // 校验失败：字段级错误就地显示，分发零消息。
                self.errors = errors;
                self.local_error = None;
            }
        }
        cx.notify();
    }

    /// 重设输入文本（测试缝 —— 走 `set_value`，与用户编辑同源）。
    pub fn set_input_text(&mut self, text: &str, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(input) = self.input.clone() {
            input.update(cx, |state, cx| state.set_value(text, window, cx));
        }
    }

    /// 轮询入口：新回执 **或** 新发布视图都算变化（异步到达，不依赖外部
    /// 重绘触发）。
    fn poll_changes(&mut self, cx: &App) -> bool {
        let result_changed = self.poll_result(cx);
        let generation = self.host.snapshot(cx).map(|snapshot| snapshot.generation);
        let snapshot_changed = generation != self.last_snapshot_generation;
        if snapshot_changed {
            self.last_snapshot_generation = generation;
        }
        result_changed || snapshot_changed
    }

    /// 消费宿主转来的新回执（序号前进才落地）。
    fn poll_result(&mut self, cx: &App) -> bool {
        let Some((seq, result)) = self.host.result(cx) else {
            return false;
        };
        if seq <= self.last_result_seq {
            return false;
        }
        self.last_result_seq = seq;
        if result.is_ok() {
            self.errors.clear();
            self.local_error = None;
        }
        self.outcome = Some(result);
        true
    }
}

/// 单行文本（带 test_text 观测锚点）。
fn row(id: String, text: String) -> gpui::gpui_kit::AnyElement {
    div()
        .id(id)
        .test_support()
        .text_sm()
        .child(text.clone())
        .test_text(text)
        .into_any_element()
}

impl Render for MissivesDebugView {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        self.ensure_input(window, cx);
        self.poll_result(cx);

        let specs = ops::op_specs();
        let border = cx.theme().border;
        let muted = cx.theme().muted_foreground;
        let accent = cx.theme().accent;
        let selected = self.selected;

        let pickers: Vec<gpui::gpui_kit::AnyElement> = specs
            .iter()
            .enumerate()
            .map(|(ix, spec)| {
                let active = ix == selected;
                let mut chip = div()
                    .id(format!("op-{}", spec.op))
                    .test_support()
                    .cursor_pointer()
                    .px_2()
                    .py_1()
                    .border_1()
                    .rounded_md()
                    .border_color(if active { accent } else { border })
                    .text_xs();
                if active {
                    chip = chip.text_color(accent);
                }
                chip.child(spec.op)
                    .test_text(spec.op)
                    .on_click(cx.listener(move |view, _event: &ClickEvent, window, cx| {
                        view.select_op(ix, window, cx);
                    }))
                    .into_any_element()
            })
            .collect();

        let input = self.input.clone().expect("ensure_input 已建");
        let description = specs
            .get(selected)
            .map(|spec| spec.description)
            .unwrap_or_default();

        let mut error_rows: Vec<gpui::gpui_kit::AnyElement> = self
            .errors
            .iter()
            .enumerate()
            .map(|(ix, error)| row(format!("missives-debug-error-{ix}"), format!("{error}")))
            .collect();
        if let Some(message) = &self.local_error {
            error_rows.push(row(
                "missives-debug-local-error".to_string(),
                message.clone(),
            ));
        }

        let outcome_row = match &self.outcome {
            Some(Ok(snapshot)) => row(
                "missives-debug-outcome".to_string(),
                format!("ok: {} active missive(s)", snapshot.missives.len()),
            ),
            Some(Err(error)) => row(
                "missives-debug-outcome".to_string(),
                format!("rejected: {error}"),
            ),
            None => row(
                "missives-debug-outcome".to_string(),
                "no call yet".to_string(),
            ),
        };

        // 服务发布的当前视图（新建书信无需重启即在此出现）。
        let snapshot = self.host.snapshot(cx).unwrap_or_default();
        self.last_snapshot_generation = Some(snapshot.generation);
        let mut view_rows = vec![row(
            "missives-debug-view-count".to_string(),
            format!("active={}", snapshot.missives.len()),
        )];
        view_rows.extend(snapshot.missives.iter().map(|missive| {
            row(
                format!("missives-debug-view-{}", missive.id),
                format!(
                    "{} {} {} -> {}",
                    missive.id, missive.status, missive.from.id, missive.to.id
                ),
            )
        }));

        div()
            .id("missives-debug-root")
            .test_support()
            .size_full()
            .flex()
            .flex_col()
            .gap_1()
            .p_2()
            .child(row(
                "missives-debug-description".to_string(),
                description.to_string(),
            ))
            .child(div().flex().flex_wrap().gap_1().children(pickers))
            .child(div().w_full().child(Textarea::new(&input).w_full()))
            .child(
                div()
                    .id("missives-debug-call")
                    .test_support()
                    .cursor_pointer()
                    .px_2()
                    .py_1()
                    .border_1()
                    .rounded_md()
                    .border_color(border)
                    .text_sm()
                    .child("validate & call")
                    .test_text("validate & call")
                    .on_click(cx.listener(|view, _event: &ClickEvent, _window, cx| {
                        view.submit(cx);
                    })),
            )
            .children(error_rows)
            .child(outcome_row)
            .child(div().text_xs().text_color(muted).child("published view"))
            .children(view_rows)
    }
}

#[cfg(test)]
#[path = "debug_tests.rs"]
mod tests;
