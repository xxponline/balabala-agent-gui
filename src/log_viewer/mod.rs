//! 日志查看器（change `add-core-logging`, design D7 B 方案）。
//!
//! specs 对应：
//! - `logging`：Log viewer shows current-session records live（ring 数据源、
//!   live tail、level/tag/src 过滤 + 文本搜索、release 在场）；
//! - `app-menu-bar` delta：View > Logs 项（release 常驻）；
//! - `center-tabs` delta：专用开签入口（固定 id、独立于文件后端与 debug
//!   section 注册表、可关可重开）。
//!
//! **不进 `src/debug` 门控**（B 方案连带后果）：开签/摘表复用 `open_tabs`
//! 通用 dedup 路径（solution-config 同款，全非门控），debug 注册表零参与。

use std::time::Duration;

use gpui_kit::base::TestTextExt;
use gpui_kit::base::dock::{PanelEvent, PanelId};
use gpui_kit::component::ActiveTheme;
use gpui_kit::component::dock::{
    BasePanel, DockPlacement, Panel as ComponentPanel, panel_handle,
};
use gpui_kit::component::input::{Input, InputState};
use gpui_kit::{
    App, AppContext, AsyncApp, ClickEvent, Context, Entity, EventEmitter, Focusable, FocusHandle,
    InteractiveElement, IntoElement, ParentElement, Render, StatefulInteractiveElement, Styled,
    Subscription, Task, TestSupportExt, WeakEntity, Window, div, px,
};

use logging::LogEntry;

use crate::app::TerminalApp;

type ClickListener = Box<dyn Fn(&ClickEvent, &mut Window, &mut App)>;

/// 开签 dedup 固定 id（specs/center-tabs delta: fixed viewer id——
/// 独立于文件路径身份与 section id，同字符串互不干扰）。
pub const LOG_VIEWER_TAB_KEY: &str = "log-viewer";

/// 单帧渲染行数上限（ring 保留 5000、全量历史在 JSONL 文件——viewer 定位
/// "当前会话实时"，spec 只约束有界保留）。
const RENDER_CAP: usize = 500;
/// live 轮询间隔（spec: display records as they arrive；开签才起任务，
/// 关签实体亡 → Task 亡 → 停）。
const POLL: Duration = Duration::from_millis(500);
/// 面板内存副本上限（超出裁最旧，ring 自身 5000 为真源）。
const PANEL_CAP: usize = 8_000;
const PANEL_TRIM_TO: usize = 5_000;

/// View > Logs 菜单项 action（常驻 release，机制非 debug 专属）。
#[derive(Clone, PartialEq, gpui_kit::Action)]
#[action(namespace = log_viewer, no_json)]
pub struct OpenLogViewer;

/// 严重度序（**显示**过滤用，数字越大越严重）：TRACE=1 .. ERROR=5。
/// 与契约 `LogRecordArgs::level` 的判别值（1=Error..5=Trace，数字越大越轻）
/// 方向相反——两套编码各自文档化，勿混用。
pub fn severity_rank(level: &str) -> u8 {
    match level {
        "TRACE" => 1,
        "DEBUG" => 2,
        "INFO" => 3,
        "WARN" => 4,
        "ERROR" => 5,
        _ => 0, // 未知级别: 不参与 (0 不满足任何 display_min>0)
    }
}

/// 查看过滤（spec: filtering by level, by tag, by source, and a text search）。
/// 纯数据 + 纯谓词——单测不经 UI 直测（task 4.2）。
#[derive(Clone, Debug, Default, PartialEq)]
pub struct FilterState {
    /// 显示下限（severity_rank）：0 = 全部。
    pub display_min: u8,
    /// DisplayTag 子串匹配（空 = 全部；大小写不敏感）。
    pub tag: String,
    /// 来源精确匹配（None = 全部）。
    pub src: Option<String>,
    /// 消息子串搜索（空 = 全部；大小写不敏感）。
    pub search: String,
}

impl FilterState {
    pub fn matches(&self, e: &LogEntry) -> bool {
        if self.display_min > 0 && severity_rank(&e.level) < self.display_min {
            return false;
        }
        if !self.tag.is_empty() && !e.tag.to_lowercase().contains(&self.tag.to_lowercase()) {
            return false;
        }
        if let Some(src) = &self.src
            && e.src != *src
        {
            return false;
        }
        if !self.search.is_empty() && !e.msg.to_lowercase().contains(&self.search.to_lowercase()) {
            return false;
        }
        true
    }
}

/// 过滤（保持时间序；渲染侧再取尾部倒序）。
pub fn filtered(entries: &[LogEntry], f: &FilterState) -> Vec<LogEntry> {
    entries.iter().filter(|e| f.matches(e)).cloned().collect()
}

/// 日志查看器签面板（PanelView 形态 = solution-config/debug section 同款）。
pub struct LogViewerPanel {
    /// 弱引用工作台（on_removed 摘 dedup + 清句柄）。
    app: WeakEntity<TerminalApp>,
    /// 自身面板身份（= entity_id 派生），供摘表比对。
    panel_id: PanelId,
    /// 签焦点 handle。
    focus: FocusHandle,
    /// 当前会话记录（时间序；开签 since(0) 全量，之后 since 增量）。
    entries: Vec<LogEntry>,
    /// 已拉取到的 ring 版本。
    cursor: u64,
    /// 显示级别下限（spec: Level filter narrows the display）。
    display_min: u8,
    /// 来源过滤（None = 全部）。
    src_filter: Option<String>,
    /// 标签过滤输入。
    tag_input: Entity<InputState>,
    /// 消息搜索输入。
    search_input: Entity<InputState>,
    /// 输入编辑 → 签重绘（丢弃即失联）。
    _tag_sub: Subscription,
    _search_sub: Subscription,
    /// live 轮询任务（实体亡即取消——不打开零开销）。
    _poll: Task<()>,
}

impl LogViewerPanel {
    pub fn new(app: WeakEntity<TerminalApp>, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let tag_input = cx.new(|cx| InputState::new(window, cx));
        let search_input = cx.new(|cx| InputState::new(window, cx));
        let watched = tag_input.clone();
        let _tag_sub = cx.observe(&watched, |_, _, cx| cx.notify());
        let watched = search_input.clone();
        let _search_sub = cx.observe(&watched, |_, _, cx| cx.notify());
        // 开签即全量: since(0) 语义 = 全量回退 (版本差 >= 存量) —— 先取
        // 版本后取快照的缝隙由 since 的全量回退闭合 (不丢不重)。
        let (entries, cursor) = logging::ring().since(0);
        // spawn 闭包首参即 WeakEntity<Self> (term_rate 同款)
        let _poll = cx.spawn(async move |this, cx: &mut AsyncApp| {
            loop {
                cx.background_executor().timer(POLL).await;
                let Some(panel) = this.upgrade() else {
                    break; // 实体亡 (关签) — 任务止
                };
                panel.update(cx, |this, cx| this.tick(cx));
            }
        });
        Self {
            app,
            panel_id: PanelId::from(cx.entity_id()),
            focus: cx.focus_handle(),
            entries,
            cursor,
            display_min: 0,
            src_filter: None,
            tag_input,
            search_input,
            _tag_sub,
            _search_sub,
            _poll,
        }
    }

    /// live 一拍：ring 增量 → 追加（有界裁最旧）→ 刷新。
    fn tick(&mut self, cx: &mut Context<Self>) {
        let (batch, v) = logging::ring().since(self.cursor);
        self.cursor = v;
        if batch.is_empty() {
            return;
        }
        self.entries.extend(batch);
        if self.entries.len() > PANEL_CAP {
            let excess = self.entries.len() - PANEL_TRIM_TO;
            self.entries.drain(..excess);
        }
        cx.notify();
    }

    /// 当前过滤（渲染与测试同源）。
    pub fn current_filter(&self, cx: &App) -> FilterState {
        FilterState {
            display_min: self.display_min,
            tag: self.tag_input.read(cx).value().trim().to_string(),
            src: self.src_filter.clone(),
            search: self.search_input.read(cx).value().trim().to_string(),
        }
    }

    /// 显示级别下限（spec: Level filter narrows the display 的入口缝）。
    pub fn set_display_min(&mut self, min: u8, cx: &mut Context<Self>) {
        self.display_min = min;
        cx.notify();
    }

    /// 来源过滤（None = 全部；spec: Source filter isolates plugin records）。
    pub fn set_src_filter(&mut self, src: Option<String>, cx: &mut Context<Self>) {
        self.src_filter = src;
        cx.notify();
    }

    /// 记录级别控制（task 4.5）：改**宿主权威过滤**（design D5 闸3）——
    /// 宿主与插件后续记录同样生效；显示层不受影响（历史仍在 ring）。
    pub fn set_record_level(&self, level: log::LevelFilter, cx: &mut Context<Self>) {
        logging::set_level_filter(level);
        cx.notify();
    }
}

impl BasePanel for LogViewerPanel {
    fn panel_name(&self) -> &'static str {
        "log-viewer"
    }
    fn closable(&self, _: &App) -> bool {
        true // specs/center-tabs delta: viewer 签可关
    }
    /// 关签 → 摘 `open_tabs` dedup + 清句柄（固定 id 可重开 fresh）。
    fn on_removed(&mut self, _window: &mut Window, cx: &mut Context<Self>) {
        let app = self.app.clone();
        let panel_id = self.panel_id;
        app.update(cx, |app, _| {
            app.open_tab_removed(panel_id);
            if app
                .log_viewer_panel
                .as_ref()
                .is_some_and(|p| PanelId::from(p.entity_id()) == panel_id)
            {
                app.log_viewer_panel = None;
            }
        })
        .ok();
    }
}

impl ComponentPanel for LogViewerPanel {
    fn title(&mut self, _window: &mut Window, _cx: &mut Context<Self>) -> impl IntoElement {
        div().text_sm().child("Logs")
    }
    fn title_bar(&self, _: &App) -> bool {
        false // 与 viewer/debug 同款 chrome 策略
    }
    fn inner_padding(&self, _: &App) -> bool {
        false // 面板自控布局
    }
}

impl EventEmitter<PanelEvent> for LogViewerPanel {}

impl Focusable for LogViewerPanel {
    fn focus_handle(&self, _: &App) -> FocusHandle {
        self.focus.clone()
    }
}

/// 级别/来源小按钮（纯 div + click；active 高亮）。label 双挂 test_text。
/// chip 配色快照（Copy）：helper 不持 `cx` 借用 — Rust 2024 `impl Trait`
/// 会捕获全部输入生命周期, 持 `&mut Context` 会把借用锁进元素里。
#[derive(Clone, Copy)]
struct ChipColors {
    hover: gpui_kit::Hsla,
    muted: gpui_kit::Hsla,
    accent: gpui_kit::Hsla,
    border: gpui_kit::Hsla,
}

fn chip(
    id: String,
    label: String,
    active: bool,
    colors: ChipColors,
    on_click: ClickListener,
) -> impl IntoElement {
    div()
        .id(id)
        .cursor_pointer()
        .px_2()
        .py_1()
        .rounded_md()
        .border_1()
        .border_color(if active { colors.accent } else { colors.border })
        .hover(|style| style.bg(colors.hover))
        .text_xs()
        .text_color(if active { colors.accent } else { colors.muted })
        .on_click(on_click)
        .child(div().child(label.clone()).test_text(label))
}

impl Render for LogViewerPanel {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let theme_muted = cx.theme().muted_foreground;
        let theme_bg = cx.theme().background;
        let record_level = logging::level_filter();

        let filter = self.current_filter(cx);
        let matches = filtered(&self.entries, &filter);
        let total = matches.len();
        // 新鲜在上：倒序取渲染上限（无滚动依赖，最新态恒首屏可见）
        let shown: Vec<LogEntry> = matches.iter().rev().take(RENDER_CAP).cloned().collect();

        // 来源按钮集（当前记录里出现过的 src，保序去重）
        let mut srcs: Vec<String> = Vec::new();
        for e in &self.entries {
            if !srcs.contains(&e.src) {
                srcs.push(e.src.clone());
            }
        }

        // --- 记录级别行（task 4.5: 宿主权威过滤）—— for 循环顺序重建
        // cx 借用 (map 闭包内 cx.listener 会撞 FnMut 独占 — solconfig 同款
        // let 顺序风格)
        let chips = ChipColors {
            hover: cx.theme().list_hover,
            muted: cx.theme().muted_foreground,
            accent: cx.theme().accent,
            border: cx.theme().border,
        };
        let mut rec_buttons = Vec::new();
        for lf in [
            log::LevelFilter::Trace,
            log::LevelFilter::Debug,
            log::LevelFilter::Info,
            log::LevelFilter::Warn,
            log::LevelFilter::Error,
        ] {
            let active = record_level == Some(lf);
            let label = lf.to_string();
            let id = format!("rec-level-{label}");
            let on_click: ClickListener = Box::new(cx.listener(move |this, _ev, _window, cx| {
                this.set_record_level(lf, cx);
            }));
            rec_buttons.push(chip(id, label, active, chips, on_click));
        }

        // --- 显示级别行（spec: Level filter narrows the display） ---
        let disp_defs: [(&str, u8); 6] =
            [("全部", 0), ("TRACE", 1), ("DEBUG", 2), ("INFO", 3), ("WARN", 4), ("ERROR", 5)];
        let mut disp_buttons = Vec::new();
        for (label, min) in disp_defs {
            let active = self.display_min == min;
            let id = format!("disp-level-{label}");
            let on_click: ClickListener = Box::new(cx.listener(move |this, _ev, _window, cx| {
                this.set_display_min(min, cx);
            }));
            disp_buttons.push(chip(id, label.to_string(), active, chips, on_click));
        }

        // --- 来源行（spec: Source filter isolates plugin records） ---
        let mut src_buttons: Vec<_> = Vec::new();
        {
            let active_none = self.src_filter.is_none();
            let on_click: ClickListener = Box::new(cx.listener(move |this, _ev, _window, cx| {
                this.set_src_filter(None, cx);
            }));
            src_buttons.push(chip("src-all".into(), "全部来源".into(), active_none, chips, on_click));
        }
        for s in srcs {
            let active = self.src_filter.as_deref() == Some(s.as_str());
            let id = format!("src-{}", s.replace([' ', ':'], "_"));
            let on_click: ClickListener = Box::new(cx.listener({
                let s = s.clone();
                move |this, _ev, _window, cx| {
                    this.set_src_filter(Some(s.clone()), cx);
                }
            }));
            src_buttons.push(chip(id, s, active, chips, on_click));
        }

        let ts_short = |e: &LogEntry| -> String {
            if e.ts.len() >= 23 {
                e.ts[11..23].to_string()
            } else {
                e.ts.clone()
            }
        };
        let level_color = |level: &str| -> u16 {
            match level {
                "ERROR" => 31,
                "WARN" => 33,
                "INFO" => 32,
                "DEBUG" => 36,
                _ => 90,
            }
        };

        let rows: Vec<_> = shown
            .iter()
            .map(|e| {
                let line = format!(
                    "{} {:<5} [{}] ({}) {}",
                    ts_short(e),
                    e.level,
                    e.tag,
                    e.src,
                    e.msg
                );
                div()
                    .flex()
                    .flex_row()
                    .gap_2()
                    .px_3()
                    .py_1()
                    .text_xs()
                    // 双挂: child 绘制 + test_text 记录 (texts() 观测口)
                    .child(
                        div()
                            .child(format!("\x1b[{}m{:<5}\x1b[0m", level_color(&e.level), e.level))
                            .test_text(line.clone()),
                    )
                    .child(
                        div()
                            .text_color(theme_muted)
                            .child(format!("{} [{}] ({})", ts_short(e), e.tag, e.src)),
                    )
                    .child(div().child(e.msg.clone()))
            })
            .collect();

        let status = {
            let ring_len = logging::ring().snapshot().len();
            format!("显示 {total} 条 / 当前会话 {ring_len} 条 (全量历史在日志文件)")
        };

        div()
            .id("log-viewer-pane")
            .test_support()
            .size_full()
            .bg(theme_bg)
            .child(
                div()
                    .flex()
                    .flex_col()
                    .gap_2()
                    .p_3()
                    .child(
                        div()
                            .flex()
                            .flex_row()
                            .gap_2()
                            .items_center()
                            .child(
                                div()
                                    .text_xs()
                                    .text_color(theme_muted)
                                    .child(div().child("记录级别").test_text("记录级别")),
                            )
                            .children(rec_buttons),
                    )
                    .child(
                        div()
                            .flex()
                            .flex_row()
                            .gap_2()
                            .items_center()
                            .child(
                                div()
                                    .text_xs()
                                    .text_color(theme_muted)
                                    .child(div().child("显示级别").test_text("显示级别")),
                            )
                            .children(disp_buttons),
                    )
                    .child(
                        div()
                            .flex()
                            .flex_row()
                            .gap_2()
                            .items_center()
                            .children(src_buttons),
                    )
                    .child(
                        div()
                            .flex()
                            .flex_row()
                            .gap_2()
                            .items_center()
                            .child(
                                div()
                                    .text_xs()
                                    .text_color(theme_muted)
                                    .child(div().child("标签").test_text("标签")),
                            )
                            .child(Input::new(&self.tag_input).w(px(160.)))
                            .child(
                                div()
                                    .text_xs()
                                    .text_color(theme_muted)
                                    .child(div().child("搜索").test_text("搜索")),
                            )
                            .child(Input::new(&self.search_input).w(px(240.)))
                            .child(
                                div()
                                    .text_xs()
                                    .text_color(theme_muted)
                                    .child(div().child(status.clone()).test_text(status)),
                            ),
                    ),
            )
            .child(
                div()
                    .flex()
                    .flex_col()
                    .size_full()
                    .children(rows),
            )
            .into_any_element()
    }
}

impl TerminalApp {
    /// 日志查看器开签入口（specs/center-tabs delta: Log viewer tab opens
    /// through its own entry point——固定 id、独立于文件后端与 debug 注册表、
    /// release 常驻）。dedup 命中 → select 既有签 + 交焦（单实例）；
    /// 未命中 → 建签尾插（console 恒 index 0）。
    pub fn open_log_viewer_tab(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(&panel) = self.open_tabs.get(LOG_VIEWER_TAB_KEY) {
            self.dock_area
                .update(cx, |area, cx| area.select_panel(panel, window, cx));
            self.focus_active_center_panel(window, cx);
            return;
        }
        let app = cx.weak_entity();
        let panel_entity = cx.new(|cx| LogViewerPanel::new(app, window, cx));
        let panel_id = PanelId::from(panel_entity.entity_id());
        self.dock_area.update(cx, |area, cx| {
            area.add_panel_view(
                panel_handle(panel_entity.clone()),
                DockPlacement::Center,
                None,
                window,
                cx,
            );
        });
        self.open_tabs.insert(LOG_VIEWER_TAB_KEY.to_string(), panel_id);
        self.log_viewer_panel = Some(panel_entity);
        self.focus_active_center_panel(window, cx);
    }
}

#[cfg(test)]
#[path = "panel_tests.rs"]
mod tests;
