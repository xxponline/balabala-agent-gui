//! `lua-index` debug section 视图 (design D1: view 住 crate, 主 crate 只接线;
//! change lua-language-subsystem-bus design D2: 数据经**窄缝 `LuaHost`**——
//! 形态对齐 asset `AssetHost` / agent `TerminalBus`, view 不触
//! `TerminalApp` 类型, 故仍可住在库 crate 里)。
//!
//! **构造无 window** (factory 签名 `fn(&str, &mut Context<TerminalApp>)`,
//! design D1 的三行 adapter) — `InputState::new` 需 window, 故输入实体在
//! **首帧渲染时惰性创建** (render 拿得到 `&mut Window`), 仅一次。
//!
//! **渲染读镜像**: 每次 render 经 host 读 `index_changed` 推来的快照与
//! 搜索回执 — 1s tick 只负责在后台状态变化时 `notify` 触发重绘,
//! 输入框 observe 变化即 notify (spec: as the user types, 无显式提交)。
//! 提交判据 = 查询变 **或** 快照新鲜度变 (对齐旧"每 render 重查"语义,
//! 频次受推送 1/s 节流约束)。实体亡 → tick Task 随之取消 (关签即停)。

use std::path::PathBuf;
use std::sync::Arc;
use std::time::Duration;

use gpui::gpui_kit::base::TestTextExt;
use gpui::gpui_kit::component::ActiveTheme;
use gpui::gpui_kit::component::input::{Input, InputState};
use gpui::gpui_kit::{
    App, AppContext, AsyncApp, Context, Entity, InteractiveElement, IntoElement, ParentElement,
    Render, StatefulInteractiveElement, Styled, Subscription, Task, Window, div,
};

use crate::contract::IndexSnapshot;
use crate::types::{IndexPhase, IndexStatus, LuaDiagnostic, SymbolHit};

/// 门控胶水 (change `no-native-dialogs-in-tests`, spec `test-hermeticity`)：
/// 本 crate 的 rfd 只住这里——生产 = 原生 picker；测试构建回 `None`
/// (= 用户取消, 不弹原生框)。
#[cfg(not(test))]
async fn native_pick_folder() -> Option<PathBuf> {
    let handle = rfd::AsyncFileDialog::new().pick_folder().await?;
    Some(handle.path().to_path_buf())
}

#[cfg(test)]
async fn native_pick_folder() -> Option<PathBuf> {
    None
}

/// 面向 GUI 宿主的**窄缝**（change lua-language-subsystem-bus design D2；
/// 形态对齐 asset `AssetHost` / agent `TerminalBus`——view 只表达语义,
/// 不触 `TerminalApp` 类型, 宿主实现由 binary 侧提供）。
pub trait LuaHost: Send + Sync + 'static {
    /// 索引快照镜像（服务经 `lua.index_changed` 推来的带内快照;
    /// `None` = 尚未推过 → 视图按空态显示）。
    fn snapshot(&self, cx: &App) -> Option<IndexSnapshot>;

    /// 搜索结果镜像:（回显 query, 命中）——视图按当前输入比对新鲜度,
    /// 不符即显空（spec: 陈旧回执不覆盖当前查询）。
    fn hits(&self, cx: &App) -> Option<(String, Vec<SymbolHit>)>;

    /// 注入 root 集（ask；空 = 清空）——失败由宿主点名进 notice
    /// （spec: failure ... naming the operation）。
    fn set_roots(&self, roots: Vec<PathBuf>, cx: &mut App);

    /// 发起符号搜索 ask（实时搜索 = 每次输入/状态变化一发）。
    fn search(&self, query: String, cx: &mut App);
}

/// 命中/诊断行渲染上限 — 调试视图防巨量结果拖垮布局 (超出显示截断行)。
const ROW_LIMIT: usize = 100;

pub struct LuaIndexView {
    /// 宿主窄缝（design D2）：镜像读取与 ask 发送全部经它。
    host: Arc<dyn LuaHost>,
    /// 上次提交的搜索串（`None` = 尚未提交——首帧即发, 保证"注入即见"）。
    last_query: Option<String>,
    /// 上次提交时的快照新鲜度 (roots, file_count, phase)——索引状态变化
    /// 即重发当前查询（对齐旧"每 render 重查"语义, 频次受 1/s 推送节流）。
    last_freshness: Option<(Vec<PathBuf>, usize, IndexPhase)>,
    /// root 注入输入 (首帧惰性建, 见文件头)。
    root_input: Option<Entity<InputState>>,
    /// 符号搜索输入 (同上; 变化即 notify → 重绘重搜)。
    query_input: Option<Entity<InputState>>,
    /// 输入变化订阅 (存活即语义 — drop 即退订)。
    _subs: Vec<Subscription>,
    /// 1s tick: 后台索引/诊断落定 → notify 重绘 (实体亡即停)。
    _task: Task<()>,
    /// browse… 对话框任务 (存续期保活, drop 即取消 — solution_config 同款)。
    _browse_task: Option<Task<()>>,
}

impl LuaIndexView {
    pub fn new(cx: &mut Context<Self>, host: Arc<dyn LuaHost>) -> Self {
        let task = cx.spawn(async move |this, cx: &mut AsyncApp| {
            loop {
                cx.background_executor()
                    .timer(Duration::from_secs(1))
                    .await;
                let Some(view) = this.upgrade() else {
                    break; // 实体亡 (关签) — 任务止
                };
                view.update(cx, |_, cx| cx.notify());
            }
        });
        Self {
            host,
            last_query: None,
            last_freshness: None,
            root_input: None,
            query_input: None,
            _subs: Vec::new(),
            _task: task,
            _browse_task: None,
        }
    }

    /// browse…: 系统默认目录选择框 → 选中即**填输入 + 注入** (调试视图
    /// 一步到位; solution_config 的"只填不交"是其 spec 决策, 此处无此约束)。
    /// 取消 picker → 早退, 输入与 workspace 均不变 (同款取消语义)。
    fn browse(&mut self, cx: &mut Context<Self>) {
        let task = cx.spawn(async move |view, cx: &mut AsyncApp| {
            // 门控外壳 (change no-native-dialogs-in-tests): 测试构建回
            // None = 取消, 不弹原生 picker。
            let Some(picked) = native_pick_folder().await else {
                return; // 取消: 不改输入不注入
            };
            let path = std::fs::canonicalize(&picked).unwrap_or(picked);
            let text = path.to_string_lossy().into_owned();
            view.update(cx, |view, cx| {
                let entity_id = cx.entity().entity_id();
                let input = view.root_input.clone();
                let inject = path.clone();
                // update_in 需 VisualContext (AsyncWindow 等专用上下文),
                // Context<T> 走 with_window 拿 window + &mut App 直改
                // (solution_config browse 同款)。
                cx.with_window(entity_id, move |window, cx| {
                    if let Some(input) = input {
                        input.update(cx, |state, cx| state.set_value(text, window, cx));
                    }
                });
                // 选完即注入 — 与 inject 按钮同一 set_roots 入口 (经窄缝)。
                view.host.set_roots(vec![inject], cx);
                cx.notify();
            })
            .ok();
        });
        self._browse_task = Some(task);
    }

    /// 首帧一次性建输入 + 订阅查询框变化 (spec: live search, 无显式提交)。
    fn ensure_inputs(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.root_input.is_some() {
            return;
        }
        let root = cx.new(|cx| InputState::new(window, cx));
        let query = cx.new(|cx| InputState::new(window, cx));
        let watched = query.clone();
        self._subs
            .push(cx.observe(&watched, |_, _, cx| cx.notify()));
        self.root_input = Some(root);
        self.query_input = Some(query);
    }

    /// 注入按钮/测试缝: 读 root 输入 → 全量替换注入 (空输入 = 清空)。
    pub fn inject(&mut self, cx: &mut Context<Self>) {
        let Some(input) = self.root_input.clone() else {
            return; // 未渲染过 (不可达: 按钮只在渲染后存在)
        };
        let text = input.read(cx).value().to_string();
        let trimmed = text.trim();
        self.host.set_roots(
            if trimmed.is_empty() {
                Vec::new()
            } else {
                vec![PathBuf::from(trimmed)]
            },
            cx,
        );
        cx.notify(); // 立即反映 InProgress/Empty
    }
}

// ---------- 行文 (渲染与测试同源 — term_rate rows() 惯例) ----------

/// 状态行: `files=N elapsed=Xms phase=Idle [error=…]`。
fn status_row(s: &IndexStatus) -> String {
    let elapsed = s
        .elapsed_ms
        .map(|m| format!("{m}ms"))
        .unwrap_or_else(|| "-".to_string());
    let err = s
        .error
        .as_ref()
        .map(|e| format!(" error={e}"))
        .unwrap_or_default();
    format!(
        "files={} elapsed={} phase={:?}{}",
        s.file_count, elapsed, s.phase, err
    )
}

/// roots 行: 当前注入集 (spec: 状态含注入 roots)。
fn roots_row(s: &IndexStatus) -> String {
    if s.roots.is_empty() {
        "roots=(none)".to_string()
    } else {
        let joined = s
            .roots
            .iter()
            .map(|p| p.display().to_string())
            .collect::<Vec<_>>()
            .join(",");
        format!("roots={joined}")
    }
}

/// 命中行: `name kind file:line:col` (spec: name, kind, file, line, column)。
fn hit_row(h: &SymbolHit) -> String {
    format!(
        "{} {} {}:{}:{}",
        h.name,
        h.kind.label(),
        h.file.display(),
        h.line,
        h.col
    )
}

/// 诊断行: `severity file:line:col message` (spec: file, position, severity, message)。
fn diag_row(d: &LuaDiagnostic) -> String {
    format!(
        "{} {}:{}:{} {}",
        d.severity.label(),
        d.file.display(),
        d.line,
        d.col,
        d.message
    )
}

/// 单行观测口 (test_text 双挂 — pane/tree 同款)。
fn row(text: String) -> gpui::gpui_kit::AnyElement {
    div().child(text.clone()).test_text(text).into_any_element()
}

impl Render for LuaIndexView {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        self.ensure_inputs(window, cx);

        // 经宿主窄缝读镜像 (design D2; 1s tick 醒来重读, 快照带内)。
        let snap = self.host.snapshot(cx);
        let status = snap.as_ref().map(|s| s.status.clone()).unwrap_or(IndexStatus {
            roots: Vec::new(),
            file_count: 0,
            elapsed_ms: None,
            phase: IndexPhase::Empty,
            error: None,
        });
        let diagnostics = snap
            .as_ref()
            .map(|s| Arc::clone(&s.diagnostics))
            .unwrap_or_default();
        let query = self
            .query_input
            .as_ref()
            .map(|q| q.read(cx).value().to_string())
            .unwrap_or_default();

        // 提交判据: 查询变 **或** 快照新鲜度变 (对齐旧"每 render 重查",
        // 上限受推送 1/s 节流)。
        let freshness = Some((
            status.roots.clone(),
            status.file_count,
            status.phase,
        ));
        if self.last_query.as_deref() != Some(query.as_str())
            || self.last_freshness != freshness
        {
            self.last_query = Some(query.clone());
            self.last_freshness = freshness;
            self.host.search(query.clone(), cx);
        }
        // 回执新鲜度: 回显 query == 当前输入才显示 (陈旧回执显空)。
        let hits: Vec<SymbolHit> = self
            .host
            .hits(cx)
            .filter(|(q, _)| q == &query)
            .map(|(_, h)| h)
            .unwrap_or_default();

        let root_input = self
            .root_input
            .clone()
            .expect("ensure_inputs 已建 root 输入");
        let query_input = self
            .query_input
            .clone()
            .expect("ensure_inputs 已建 query 输入");
        let on_inject = cx.listener(|view, _ev, _window, cx| view.inject(cx));
        let on_browse = cx.listener(|view, _ev, _window, cx| view.browse(cx));

        let status_row = status_row(&status);
        let roots_row = roots_row(&status);
        let hits_head = format!("hits={}", hits.len());
        let hit_rows: Vec<String> = hits.iter().take(ROW_LIMIT).map(hit_row).collect();
        let hits_more = hits.len().saturating_sub(ROW_LIMIT);
        let diag_head = format!("diagnostics={}", diagnostics.len());
        let diag_rows: Vec<String> = diagnostics.iter().take(ROW_LIMIT).map(diag_row).collect();
        let diags_more = diagnostics.len().saturating_sub(ROW_LIMIT);

        let theme_border = cx.theme().border;

        // 状态/roots 行 (spec: file count / elapsed / phase)。
        let head_rows = vec![row(status_row), row(roots_row)];
        // 命中 + 诊断行 (可选截断行)。
        let mut tail_rows: Vec<gpui::gpui_kit::AnyElement> = vec![row(hits_head)];
        tail_rows.extend(hit_rows.into_iter().map(row));
        if hits_more > 0 {
            tail_rows.push(row(format!("... {hits_more} more hits")));
        }
        tail_rows.push(row(diag_head));
        tail_rows.extend(diag_rows.into_iter().map(row));
        if diags_more > 0 {
            tail_rows.push(row(format!("... {diags_more} more diagnostics")));
        }

        div()
            .flex()
            .flex_col()
            .gap_1()
            .p_2()
            .children(head_rows)
            // root 注入控制 (spec: root path injection control)。
            .child(
                div()
                    .flex()
                    .gap_1()
                    .child(div().child("root").test_text("root-label"))
                    .child(Input::new(&root_input).w_full())
                    .child(
                        div()
                            .id("lua-index-inject")
                            .cursor_pointer()
                            .px_2()
                            .py_1()
                            .border_1()
                            .rounded_md()
                            .border_color(theme_border)
                            .on_click(on_inject)
                            .child(div().child("inject").test_text("inject")),
                    )
                    .child(
                        div()
                            .id("lua-index-browse")
                            .cursor_pointer()
                            .px_2()
                            .py_1()
                            .border_1()
                            .rounded_md()
                            .border_color(theme_border)
                            .on_click(on_browse)
                            .child(div().child("browse…").test_text("browse…")),
                    ),
            )
            // 搜索输入 (spec: live search as the user types)。
            .child(
                div()
                    .flex()
                    .gap_1()
                    .child(div().child("search").test_text("search-label"))
                    .child(Input::new(&query_input).w_full()),
            )
            // 命中列表 + 诊断表 (spec: hits list / workspace diagnostics)。
            .children(tail_rows)
    }
}

#[cfg(test)]
#[path = "tests.rs"]
mod tests;
