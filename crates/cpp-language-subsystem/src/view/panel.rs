//! clangd 配置面板 (task 5.1; design D8) — **release 级** (经
//! service-config 注册表从 View > Settings… 开签, 不随 debug_assertions
//! 门控)。数据经窄缝 [`ClangdConfigHost`] (宿主实现由 binary 提供,
//! 注入 `CppVm` + `WorkspaceVm` 端口), 面板自身**无写路径** — 提交只发
//! `cpp.set_clangd_path` ask, 校验/落盘全在服务 (service-config D5 纪律)。
//!
//! **它是状态镜像** (design D8): 渲染读 `cpp.index_changed` 快照 (开面板
//! 时经 [`ClangdConfigHost::bind`] 带 workspace 补发 watch → 服务重载
//! 配置即推 → 预填), 不是第二状态拥有者。
//!
//! **状态行** (spec: resolution outcome visible): Configured / PATH 回落
//! (带 hint, 回落不静默) / not found / unresolved 四态 + 配置目录。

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
use crate::types::IndexStatus;

pub struct ClangdConfigView {
    vm: Arc<dyn app_core::contract::cpp::CppVm>,
    workspace: Arc<dyn app_core::contract::workspace::WorkspaceVm>,
    /// 目录输入 (首帧惰性建)。
    dir_input: Option<Entity<InputState>>,
    /// 上次预填的配置目录 (只在输入未被手改时跟随镜像, 见 [`Self::prefill`])。
    last_prefill: Option<PathBuf>,
    /// 输入变化订阅 (drop 即退订)。
    _subs: Vec<Subscription>,
    /// 1s tick: 镜像变化 → notify 重绘 (面板亡即停)。
    _task: Task<()>,
    /// browse… 对话框任务 (存续期保活)。
    _browse_task: Option<Task<()>>,
}

impl ClangdConfigView {
    pub fn new(
        cx: &mut Context<Self>,
        vm: Arc<dyn app_core::contract::cpp::CppVm>,
        workspace: Arc<dyn app_core::contract::workspace::WorkspaceVm>,
    ) -> Self {
        // 开面板即绑定 (design D10: 服务此刻才知道 workspace → 重载配置
        // 并即推 → 下面的 tick 拿到预填)。**defer**: 工厂在 宿主根实体
        // 的 update 内被调 (menu action → open_config_panel), 立即
        // read 宿主根实体 会重入 panic — 推迟到当前 update 之后
        // (menu 监听的 `cx.defer` 同款时序)。
        {
            let bind_vm = Arc::clone(&vm);
            let bind_ws = Arc::clone(&workspace);
            cx.defer(move |_cx| {
                let ws = bind_ws
                    .snapshot()
                    .workspace
                    .as_ref()
                    .map(|w| w.path.clone());
                bind_vm.watch(ws);
            });
        }
        let task = cx.spawn(async move |this, cx: &mut AsyncApp| {
            loop {
                cx.background_executor()
                    .timer(Duration::from_secs(1))
                    .await;
                let Some(view) = this.upgrade() else {
                    break; // 面板亡 (关签) — 任务止
                };
                view.update(cx, |_, cx| cx.notify());
            }
        });
        Self {
            vm,
            workspace,
            dir_input: None,
            last_prefill: None,
            _subs: Vec::new(),
            _task: task,
            _browse_task: None,
        }
    }

    /// browse…: 系统目录选择框 → 选中即填输入 (取消 → 零改动,
    /// debug-console browse 同款取消语义)。
    fn browse(&mut self, cx: &mut Context<Self>) {
        let task = cx.spawn(async move |view, cx: &mut AsyncApp| {
            // 门控外壳 (change no-native-dialogs-in-tests): 测试构建回
            // None = 取消, 不弹原生 picker。
            let Some(picked) = super::native_pick_folder().await else {
                return; // 取消: 不改输入
            };
            let path = std::fs::canonicalize(&picked).unwrap_or(picked);
            let text = path.to_string_lossy().into_owned();
            view.update(cx, |view, cx| {
                let entity_id = cx.entity().entity_id();
                let input = view.dir_input.clone();
                cx.with_window(entity_id, move |window, cx| {
                    if let Some(input) = input {
                        input.update(cx, |state, cx| state.set_value(text, window, cx));
                    }
                });
                cx.notify();
            })
            .ok();
        });
        self._browse_task = Some(task);
    }

    /// 首帧一次性建输入 + 订阅变化 (提交前可手改)。
    fn ensure_input(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.dir_input.is_some() {
            return;
        }
        let input = cx.new(|cx| InputState::new(window, cx));
        let watched = input.clone();
        self._subs
            .push(cx.observe(&watched, |_, _, cx| cx.notify()));
        self.dir_input = Some(input);
    }

    /// 预填: 镜像的配置目录变化且**输入未被手改** (空 或 仍等于上次
    /// 预填) → 跟随 — 手输的值不被镜像踩掉。
    fn prefill(
        &mut self,
        configured: Option<&PathBuf>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(dir) = configured else {
            return; // 镜像无配置 (未绑定/无文件) — 保留手输
        };
        if self.last_prefill.as_ref() == Some(dir) {
            return; // 未变
        }
        let Some(input) = self.dir_input.clone() else {
            return; // 未渲染 — 下一帧再试
        };
        let current = input.read(cx).value().to_string();
        let owned_by_mirror = current.trim().is_empty()
            || self.last_prefill.as_ref().is_some_and(|p| p.to_string_lossy() == current);
        if owned_by_mirror {
            let text = dir.to_string_lossy().into_owned();
            input.update(cx, |state, cx| state.set_value(text, window, cx));
            self.last_prefill = Some(dir.clone());
        }
    }

    /// 提交 (Save 缝): 读输入 → 经窄缝发 ask (面板零写路径)。
    pub fn submit(&mut self, cx: &mut Context<Self>) {
        let Some(input) = self.dir_input.clone() else {
            return;
        };
        let text = input.read(cx).value().to_string();
        let trimmed = text.trim();
        if trimmed.is_empty() {
            return; // 空输入 = 无操作 (不发无效 ask)
        }
        let ws = self
            .workspace
            .snapshot()
            .workspace
            .as_ref()
            .map(|w| w.path.clone())
            .unwrap_or_default();
        self.vm.set_clangd_path(ws, PathBuf::from(trimmed));
        cx.notify();
    }
}

// ---------- 行文 (渲染与测试同源) ----------

/// 解析状态行 (spec: Resolution outcome is visible; design D8 四态):
/// `clangd=<source> [configured=<dir>] [hint=…] [error=…]`。
fn status_row(s: &IndexStatus) -> String {
    let mut row = format!("clangd={}", s.clangd_source.label());
    if let Some(dir) = &s.configured_dir {
        row.push_str(&format!(" configured={}", dir.display()));
    }
    if let Some(hint) = &s.resolution_hint {
        row.push_str(&format!(" hint={hint}"));
    }
    if let Some(err) = &s.error {
        row.push_str(&format!(" error={err}"));
    }
    row
}

/// 单行观测口 (test_text 双挂)。
fn row(text: String) -> gpui::gpui_kit::AnyElement {
    div().child(text.clone()).test_text(text).into_any_element()
}

impl Render for ClangdConfigView {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        self.ensure_input(window, cx);

        let snap = self.vm.view();
        let status = snap.as_ref().map(|s| s.status.clone());
        if let Some(s) = &status {
            self.prefill(s.configured_dir.as_ref(), window, cx);
        }
        let status_text = status
            .as_ref()
            .map(status_row)
            .unwrap_or_else(|| "clangd=unresolved".to_string());

        let dir_input = self
            .dir_input
            .clone()
            .expect("ensure_input 已建目录输入");
        let on_save = cx.listener(|view, _ev, _window, cx| view.submit(cx));
        let on_browse = cx.listener(|view, _ev, _window, cx| view.browse(cx));
        let theme_border = cx.theme().border;

        div()
            .flex()
            .flex_col()
            .gap_1()
            .p_2()
            // 状态行 (spec: configured / PATH 回落提示 / not found 可见)。
            .child(row(status_text))
            // 目录输入 + browse + Save (提交 = ask, 面板零写路径)。
            .child(
                div()
                    .flex()
                    .gap_1()
                    .child(div().child("clangd dir").test_text("dir-label"))
                    .child(Input::new(&dir_input).w_full())
                    .child(
                        div()
                            .id("clangd-config-browse")
                            .cursor_pointer()
                            .px_2()
                            .py_1()
                            .border_1()
                            .rounded_md()
                            .border_color(theme_border)
                            .on_click(on_browse)
                            .child(div().child("browse…").test_text("browse…")),
                    )
                    .child(
                        div()
                            .id("clangd-config-save")
                            .cursor_pointer()
                            .px_2()
                            .py_1()
                            .border_1()
                            .rounded_md()
                            .border_color(theme_border)
                            .on_click(on_save)
                            .child(div().child("save").test_text("save")),
                    ),
            )
    }
}

#[cfg(test)]
#[path = "panel_tests.rs"]
mod tests;
