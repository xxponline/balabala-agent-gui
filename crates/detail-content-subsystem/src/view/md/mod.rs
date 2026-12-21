//! md 只读 viewer —— 自 center md 面板迁入并改名（change
//! detail-content-file-subsystem task 3.2 / 决议 #5：`MdView`）。
//!
//! 双模式单面板（原 md-viewer-toggle design D1）：Rendered =
//! `TextView::markdown` 纯静态渲染、Source = 复用 Editor 管线（syntect
//! `markdown` 语法）。两个重量级 state 构造期一次建好（D3），切换只换
//! 渲染分支，不重建 state、不重读文件（D5）。
//!
//! **构造期零读盘**（task 3.2：IO 归 file-subsystem）：内容经
//! `DetailDomain` 快照灌入 —— Source 态 `replace_all`（cursor 归 0、
//! 焦点保留），Rendered 态重建 `TextViewState`（焦点在面板自身 handle，
//! 重建无感）。

use std::path::{Path, PathBuf};
use std::sync::Arc;

use gpui::gpui_kit::base::dock::PanelEvent;
use gpui::gpui_kit::component::ActiveTheme;
use gpui::gpui_kit::component::dock::BasePanel;
use gpui::gpui_kit::component::dock::Panel as ComponentPanel;
use gpui::gpui_kit::component::input::{Editor, EditorState};
use gpui::gpui_kit::component::text::{TextView, TextViewState};
use gpui::gpui_kit::{
    App, AppContext, ClickEvent, Context, Entity, EventEmitter, Focusable, FocusHandle,
    InteractiveElement, IntoElement, ParentElement, Render, SharedString, Styled, TestSupportExt,
    Window, div,
};

use crate::view::common;
use crate::vm::EntryState;
use app_core::contract::detail::DetailVm;

/// 查看模式（design D1; 默认 Rendered — proposal 定案, 不记忆）。
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum ViewMode {
    /// 渲染视图：markdown 排版展示（纯静态, Non-Goal 不做节点扩展）。
    Rendered,
    /// 源码视图：原始 markdown + 语法高亮的只读编辑器。
    Source,
}

/// md 只读 viewer 实体。
pub struct MdView {
    /// Rendered 态（构造期建好, 切换不重建 — design D3；内容落地时重建）。
    pub md_state: Entity<TextViewState>,
    /// Source 态（同上; readonly 双保险于状态侧 + 视图侧）。
    pub editor: Entity<EditorState>,
    /// 当前模式（默认 Rendered; 每次打开重置 — 不记忆）。
    pub view_mode: ViewMode,
    /// tab 标题 = 文件名（`title()` 直读, 测试经此断言）。
    pub title: SharedString,
    /// 文件路径（entry 键）。
    path: PathBuf,
    /// 域句柄（内容唯一来源 —— 面板零存储）。
    detail: Arc<dyn DetailVm>,
    /// 已灌入的内容（重复落地判据）。
    applied: Option<Arc<str>>,
    /// Rendered 态的焦点 handle（Source 态转发给 Editor — design D4）。
    focus: FocusHandle,
    /// 唤醒任务（实体 drop 即取消）。
    _wake: gpui::gpui_kit::Task<()>,
}

impl MdView {
    /// 以域句柄构造（**不读盘**；双态 state 构造期一次建好）。
    pub fn new(
        path: PathBuf,
        detail: Arc<dyn DetailVm>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        // Rendered 态: 构造即空文（内容随后落地 — replacement 路径,
        // 立即显示语义在落地帧兑现）。
        let md_state = cx.new(|cx| TextViewState::markdown("", cx));
        // Source 态: default_value("")（内容落地走 replace_all —— 首行
        // 在顶 + cursor 0, text viewer 同款教训的承接位）。
        let editor = cx.new(|cx| {
            let mut state = EditorState::new(window, cx)
                .language("markdown")
                .default_value("");
            state.set_readonly(true, cx);
            state
        });
        let wake = common::spawn_wake(cx, detail.clone());
        Self {
            md_state,
            editor,
            view_mode: ViewMode::Rendered,
            title: file_title(&path),
            path,
            detail,
            applied: None,
            focus: cx.focus_handle(),
            _wake: wake,
        }
    }

    /// 切换模式（design D1: 改 enum + notify; title_suffix 按钮与
    /// ToggleMdView action 共用此方法体）。
    fn toggle(&mut self, cx: &mut Context<Self>) {
        self.view_mode = match self.view_mode {
            ViewMode::Rendered => ViewMode::Source,
            ViewMode::Source => ViewMode::Rendered,
        };
        cx.notify();
    }

    /// 内容同步（render 首行；Source 态 replace_all 要 window —— render 有）。
    fn sync_content(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let snap = self.detail.snapshot();
        let Some(entry) = snap.as_ref().and_then(|s| s.file_entry(&self.path)) else {
            return;
        };
        let Some(content) = entry.file_content() else {
            return; // Loading / Failed 不动双态
        };
        if self.applied.as_ref() == Some(&content) {
            return;
        }
        // Rendered 态: 重建 markdown state（焦点在面板自身, 无感）。
        self.md_state = cx.new(|cx| TextViewState::markdown(content.as_ref(), cx));
        // Source 态: 全文替换（cursor 归 0、焦点保留）。
        self.editor.update(cx, |state, cx| {
            state.replace_all(content.as_ref(), window, cx);
        });
        self.applied = Some(content);
    }

    /// 当前 entry 状态（无 entry = 加载中兜底，防御渲染）。
    fn entry_state(&self) -> EntryState {
        self.detail
            .snapshot()
            .and_then(|s| s.file_entry(&self.path).map(|e| e.state.clone()))
            .unwrap_or(EntryState::Loading {
                handle: None,
                pct: 0,
            })
    }

    /// chrome（两分支共用；决议 #7：仅 Dirty 时 [重载]）。
    fn chrome(&mut self, cx: &mut Context<Self>) -> Option<gpui::gpui_kit::AnyElement> {
        if !matches!(self.entry_state(), EntryState::Dirty) {
            return None;
        }
        Some(common::dirty_bar(
            cx.listener(|this, _: &ClickEvent, _window, cx| {
                this.detail.reload(this.path.clone());
                let _ = cx;
            }),
            cx,
        ))
    }
}

/// tab 标题 = 文件名（无文件名时退回 lossy 全路径）。
fn file_title(path: &Path) -> SharedString {
    path.file_name()
        .map(|n| n.to_string_lossy().into_owned())
        .unwrap_or_else(|| path.to_string_lossy().into_owned())
        .into()
}

impl BasePanel for MdView {
    fn panel_name(&self) -> &'static str {
        // 沿用退役前 "md-viewer"（读口不改 —— 决议清单外零变化）。
        "md-viewer"
    }
    fn closable(&self, _: &App) -> bool {
        true // viewer 签可关（与 text viewer 同: 关签摘账本可重开）
    }
    // on_removed 走 trait 默认空钩子（task 3.4）。
}

impl ComponentPanel for MdView {
    fn title(&mut self, _window: &mut Window, _cx: &mut Context<Self>) -> impl IntoElement {
        div().text_sm().child(self.title.clone())
    }
    fn title_bar(&self, _: &App) -> bool {
        false // 与 console/viewer 同款 chrome 策略 (D8 同源)
    }
    fn inner_padding(&self, _: &App) -> bool {
        false
    }

    /// 切换按钮（spec: Markdown view toggle）。`title_suffix` 是 dock 的
    /// 单一挂点, 两种 tab 形态同路: 单签标题栏尾部与多签 tab 条尾部
    /// （仅 active panel 提供）— 条件显示天然成立: console/`.rs` viewer
    /// 返回 None, 无按钮（spec 场景: Text tabs have no toggle）。
    /// 按钮 label = 目标模式（当前渲染 → 显示"源码"）。
    fn title_suffix(
        &mut self,
        _window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Option<impl IntoElement> {
        let target = match self.view_mode {
            ViewMode::Rendered => "源码",
            ViewMode::Source => "渲染",
        };
        let button = gpui::gpui_kit::component::button::Button::new("md-toggle")
            .child(target)
            .on_click(cx.listener(
                |this, _: &ClickEvent, _window, cx| this.toggle(cx),
            ));
        Some(button)
    }
}

impl EventEmitter<PanelEvent> for MdView {}

impl Focusable for MdView {
    /// 焦点按 mode 转发（design D4）: Source → EditorState（与 text
    /// viewer 同语义）; Rendered → 面板自身 handle（只读浏览）。
    fn focus_handle(&self, cx: &App) -> FocusHandle {
        match self.view_mode {
            ViewMode::Rendered => self.focus.clone(),
            ViewMode::Source => self.editor.read(cx).focus_handle(cx),
        }
    }
}

impl Render for MdView {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        self.sync_content(window, cx);
        let state = self.entry_state();
        let chrome = self.chrome(cx);
        // Loading/Failed 换页（双态冻结不动）
        if let EntryState::Loading { pct, .. } = &state {
            return div()
                .id("md-pane")
                .test_support()
                .size_full()
                .flex()
                .flex_col()
                .bg(cx.theme().background)
                .children(chrome)
                .child(common::loading_bar(*pct, cx))
                .into_any_element();
        }
        if let EntryState::Failed { reason } = &state {
            return div()
                .id("md-pane")
                .test_support()
                .size_full()
                .flex()
                .flex_col()
                .bg(cx.theme().background)
                .children(chrome)
                .child(common::error_page(reason, cx))
                .into_any_element();
        }
        // Ready / Dirty：按 mode 渲染（chrome 常驻其上）
        match self.view_mode {
            ViewMode::Rendered => div()
                .id("md-pane")
                .test_support() // 观测锚点: scope focus 断言（两分支都要）
                // 注册面板 focus handle 参与焦点链 (press/input 的 observed
                // focus 与 key dispatch 都走它 — Editor 内部自 track, 同理)
                .track_focus(&self.focus)
                .size_full()
                .flex()
                .flex_col()
                // 左右边距 (headed 验收 1: 渲染模式完全无边距)。
                .px_4()
                .bg(cx.theme().background)
                .children(chrome)
                // action 入口: 与 title_suffix 按钮同 body。
                .on_action(cx.listener(|this, _: &ToggleMdView, _window, cx| {
                    this.toggle(cx)
                }))
                // 保险行: 静态全文走 replacement 路径本无淡入, 此行兜底
                // theme 层配置的 stream_fade 时序。
                .child(
                    TextView::new(&self.md_state)
                        .stream_fade(false)
                        .scrollable(true)
                        .flex_1(),
                )
                .into_any_element(),
            ViewMode::Source => {
                let editor = Editor::new(&self.editor)
                    .readonly(true)
                    .bordered(false)
                    .h_full(); // 超限内容走 Editor 滚动（text viewer 同款）
                div()
                    .id("md-source-pane")
                    .test_support()
                    .size_full()
                    .flex()
                    .flex_col()
                    .bg(cx.theme().background)
                    .children(chrome)
                    .on_action(cx.listener(|this, _: &ToggleMdView, _window, cx| {
                        this.toggle(cx)
                    }))
                    .child(
                        div()
                            .id("md-source-body")
                            .w_full()
                            .flex_1()
                            .child(editor)
                            .into_any_element(),
                    )
                    .into_any_element()
            }
        }
    }
}

// ToggleMdView action（只挂 MdView 元素树, console/rs 无响应）。
// `actions!` 宏生成 unit action（gpui-kit facade: 不依赖 gpui 原名）;
// doc 注释不能挂宏调用, 语义记于此。
gpui::gpui_kit::actions!(md_view, [ToggleMdView]);
