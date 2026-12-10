//! 书信链只读 viewer —— change add-missive-chain-detail task 3.1：第三个
//! 只读 viewer（[`super::text::PureTextView`] / [`super::md::MdView`] 并列），
//! v1 全量渲染链（标题 / from→to / 状态 / 时间戳 / 正文）+ loading /
//! 错误态。
//!
//! **构造期零读取**（与文件 viewer 同纪律）：链数据经 `DetailDomain`
//! 快照落地 —— 视图只渲染域持有的链（spec: Views render only from
//! domain-held content）。只读 = 无输入面（无 editor、无保存口，spec:
//! All viewers are read-only）。签标题 = 链头标题（邮件线程 subject
//! 语义，design D6），链未达时占位 `书信 #<id>`。
//!
//! 显示样式细化（选中行高亮、时间格式化、排版）留下一期 —— v1 只钉
//! 字段在场与状态换页。

use missive_service::contract::MissiveInfo;

use gpui_kit::base::TestTextExt;
use gpui_kit::base::dock::PanelEvent;
use gpui_kit::component::ActiveTheme;
use gpui_kit::component::dock::BasePanel;
use gpui_kit::component::dock::Panel as ComponentPanel;
use gpui_kit::{
    AnyElement, App, Context, EventEmitter, Focusable, FocusHandle, InteractiveElement,
    IntoElement, ParentElement, Render, SharedString, Styled, TestSupportExt, Window, div,
};

use crate::view::common;
use crate::vm::{DetailDomain, EntryBody, EntryState, ObjectKey};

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
            _wake: wake,
        }
    }

    /// 链 entry（域快照读口；无 entry / 形态不符 = `None`，防御渲染）。
    fn entry(&self) -> Option<(EntryState, Vec<MissiveInfo>, i64)> {
        let snap = self.detail.snapshot()?;
        let entry = snap.entries.get(&ObjectKey::Missive(self.anchor))?;
        match &entry.body {
            EntryBody::Missive { chain, selected } => {
                Some((entry.state.clone(), chain.clone(), *selected))
            }
            EntryBody::File { .. } => None,
        }
    }

    /// 标题刷新（design D6：链头标题；未达 = 占位）。
    fn refresh_title(&mut self) {
        let head = self
            .entry()
            .and_then(|(_, chain, _)| chain.first().map(|m| m.title.clone()));
        let title = head
            .map(SharedString::from)
            .unwrap_or_else(|| SharedString::from(format!("书信 #{}", self.anchor)));
        if self.title != title {
            self.title = title;
        }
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
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        self.refresh_title();
        let loaded = self.entry();
        let state = loaded
            .as_ref()
            .map(|(s, _, _)| s.clone())
            // 无 entry = 开签先于发布的防御渲染（镜像文件 viewer）
            .unwrap_or(EntryState::Loading {
                handle: None,
                pct: 0,
            });
        let body = match &state {
            EntryState::Loading { pct, .. } => common::loading_bar(*pct, cx),
            EntryState::Failed { reason } => error_page(reason, cx),
            // Ready：链体全量渲染（Dirty 不可能落书信形态）
            _ => {
                let (_, chain, _selected) = loaded.as_ref().expect("Ready 必有链 entry");
                div()
                    .id("missive-chain-body")
                    .test_support()
                    .w_full()
                    .flex()
                    .flex_1()
                    .flex_col()
                    .children(chain.iter().map(|m| node(m, cx)))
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
