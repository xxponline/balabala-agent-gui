//! 只读文本 viewer —— 自 center 只读文本面板迁入并改名（change
//! detail-content-file-subsystem task 3.1 / 决议 #5：
//! `TextView` 与 `gpui::gpui_kit::component::text::TextView` 撞名，改名就地
//! 消灭冲突）。
//!
//! gpui-component 内建 `Editor` 只读展示 + syntect 高亮（`gpui-kit/
//! syntect` feature）。**不自研**只读渲染：白得选区/复制/滚动/行号；
//! 保存系统明确 Non-Goal（spec: Both viewers are read-only）。
//!
//! **构造期零读盘**（IO 归 file-subsystem，三层纪律）：内容经
//! `DetailDomain` 快照灌入 —— [`EditorState::replace_all`] 全文替换 +
//! 选择区清零（cursor 归 0）+ 滚到顶 + 焦点不动，"打开即停在文件开头"
//! 的 headed 验收语义由它兑现（不再依赖构造期 `default_value`）。

use std::path::{Path, PathBuf};
use std::sync::Arc;

use gpui::gpui_kit::base::dock::PanelEvent;
use gpui::gpui_kit::component::ActiveTheme;
use gpui::gpui_kit::component::dock::BasePanel;
use gpui::gpui_kit::component::dock::Panel as ComponentPanel;
use gpui::gpui_kit::component::input::{Editor, EditorState};
use gpui::gpui_kit::{
    App, AppContext, ClickEvent, Context, Entity, EventEmitter, FocusHandle, Focusable,
    InteractiveElement, IntoElement, ParentElement, Render, SharedString, Styled, TestSupportExt,
    Window, div,
};

use crate::view::common;
use crate::vm::EntryState;
use app_core::contract::detail::DetailVm;

/// 只读文本 viewer 实体（`.rs` / `.lua`；spec: text viewer）。
pub struct PureTextView {
    /// 编辑器状态（readonly 置于状态侧 + 视图侧双保险，design D4 同源）。
    /// 内容落地走 `replace_all` **不重建实体**（焦点/语言/滚动语义保持）。
    pub state: Entity<EditorState>,
    /// tab 标题 = 文件名（`title()` 直读，测试经此断言）。
    pub title: SharedString,
    /// 文件路径（entry 键）。
    path: PathBuf,
    /// 域句柄（内容唯一来源 —— 面板零存储，spec: view renders only from
    /// domain-held content）。
    detail: Arc<dyn DetailVm>,
    /// 已灌入 editor 的内容（重复落地判据；内容比对按字节）。
    applied: Option<Arc<str>>,
    /// 唤醒任务（实体 drop 即取消）。
    _wake: gpui::gpui_kit::Task<()>,
}

impl PureTextView {
    /// 以域句柄构造（**不读盘**；entry 由 VM 先开签立好，内容随后落地）。
    pub fn new(
        path: PathBuf,
        detail: Arc<dyn DetailVm>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let title = file_title(&path);
        let language = language_for(&path);
        let state = cx.new(|cx| {
            // 构造期空 buffer（内容未达）；default_value 语义在内容落地时
            // 由 replace_all 承接（cursor 归 0）。
            let mut state = EditorState::new(window, cx)
                .language(language)
                .default_value("");
            state.set_readonly(true, cx);
            state
        });
        let wake = common::spawn_wake(cx, detail.clone());
        Self {
            state,
            title,
            path,
            detail,
            applied: None,
            _wake: wake,
        }
    }

    /// 内容同步（render 首行调用；`replace_all` 要 window —— render 有）。
    /// Loading/Failed 不动 editor（渲染层按 entry 状态换页）。
    fn sync_content(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let snap = self.detail.snapshot();
        let Some(entry) = snap.as_ref().and_then(|s| s.file_entry(&self.path)) else {
            return;
        };
        let Some(content) = entry.file_content() else {
            return; // Loading / Failed：内容位空，不动 editor
        };
        if self.applied.as_ref() == Some(&content) {
            return; // 同内容零动作（Dirty 翻转不重灌）
        }
        self.state.update(cx, |state, cx| {
            // readonly 不拦程序化替换（with_edits_allowed 兜底）；选择区
            // 清零 + 滚到顶 = cursor 0（headed 验收钉住的读口断言）。
            state.replace_all(content.as_ref(), window, cx);
        });
        self.applied = Some(content);
    }

    /// 当前 entry 状态（无 entry = 加载中兜底 —— 开签先于发布不存在，
    /// 理论不可达；防御渲染）。
    fn entry_state(&self) -> EntryState {
        self.detail
            .snapshot()
            .and_then(|s| s.file_entry(&self.path).map(|e| e.state.clone()))
            .unwrap_or(EntryState::Loading {
                handle: None,
                pct: 0,
            })
    }
}

/// Editor 语言名（与认领表同步扩展: rust + lua; syntect 默认语法集内置
/// Lua — `gpui-component` highlighter 自测断言 `find_syntax("lua")` 在场）。
fn language_for(path: &Path) -> &'static str {
    match path.extension().and_then(|e| e.to_str()) {
        Some("rs") => "rust",
        Some("lua") => "lua",
        _ => "plaintext",
    }
}

/// tab 标题 = 文件名（无文件名时退回 lossy 全路径）。
fn file_title(path: &Path) -> SharedString {
    path.file_name()
        .map(|n| n.to_string_lossy().into_owned())
        .unwrap_or_else(|| path.to_string_lossy().into_owned())
        .into()
}

impl BasePanel for PureTextView {
    fn panel_name(&self) -> &'static str {
        // 名字沿用退役前 "viewer"（tab bar/诊断读口不改 —— 决议清单外
        // 零变化）。
        "viewer"
    }
    fn closable(&self, _: &App) -> bool {
        true // viewer 签可关（specs/center-tabs: 签关闭与去重表生命周期）
    }
    // on_removed 走 trait 默认空钩子（task 3.4: 摘表通道随 D20 退役，
    // 关签回写只有 TabSurface::note_layout 一条边）。
}

impl ComponentPanel for PureTextView {
    fn title(&mut self, _window: &mut Window, _cx: &mut Context<Self>) -> impl IntoElement {
        div().text_sm().child(self.title.clone())
    }
    fn title_bar(&self, _: &App) -> bool {
        false // 与 console 同款 chrome 策略 (design D8 同源)
    }
    fn inner_padding(&self, _: &App) -> bool {
        false
    }
}

impl EventEmitter<PanelEvent> for PureTextView {}

impl Focusable for PureTextView {
    /// 焦点 = EditorState 的焦点 handle — tab 切换的 `focus_active_panel`
    /// 与点击都落到这里, 键盘/IME 随之跟到 viewer（spec: Keystrokes follow
    /// the active tab）。
    fn focus_handle(&self, cx: &App) -> FocusHandle {
        self.state.read(cx).focus_handle(cx)
    }
}

impl Render for PureTextView {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        self.sync_content(window, cx);
        let state = self.entry_state();
        // chrome（决议 #7：仅 Dirty 时 [重载]；Loading/Failed 换页）
        let chrome = match &state {
            EntryState::Dirty => Some(common::dirty_bar(
                cx.listener(|this, _: &ClickEvent, _window, cx| {
                    this.detail.reload(this.path.clone());
                    let _ = cx;
                }),
                cx,
            )),
            _ => None,
        };
        let body = match &state {
            EntryState::Loading { pct, .. } => common::loading_bar(*pct, cx),
            EntryState::Failed { reason } => common::error_page(reason, cx),
            // Ready / Dirty：内容页（editor 本体）
            _ => {
                let editor = Editor::new(&self.state)
                    .readonly(true)
                    .bordered(false)
                    // 拉满面板高度 (headed 验收: 默认按内容行数拥抱 →
                    // 无滚动视口; h_full 后超限内容走 Editor 滚动)
                    .h_full();
                div()
                    .id("viewer-body")
                    .w_full()
                    .flex_1()
                    .child(editor)
                    .into_any_element()
            }
        };
        div()
            .id("viewer-pane")
            .test_support() // 观测锚点: press/input 的 scope focus 断言
            .size_full()
            .flex()
            .flex_col()
            .bg(cx.theme().background)
            .children(chrome)
            .child(body)
            .into_any_element()
    }
}
