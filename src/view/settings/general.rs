//! General 设置面板 (change add-global-settings): pi agent 路径的行内编辑 +
//! 原生文件选择 + 保存时校验 (specs/global-settings: General settings panel)。
//!
//! **注入纪律 (spec R2)**: 构造期从 [`crate::vm::handles::DomainHandles`]
//! 克隆共享句柄
//! (`Arc<RwLock<AppSettings>>`) —— 与会话工厂/启动回灌**同一份** (design
//! D4 晚绑定: 保存 → 下一个会话即用)。构造不读 TerminalApp (工厂跑在其
//! update 租约内, 读根即 panic —— D18 同款教训); 保存经弱 app 调
//! [`TerminalApp::save_pi_agent_path`] (校验/落盘/句柄更新的单写者)。
//!
//! **行文**: 标签 + 路径输入 + Browse/Save 两键 + 行内错误行 (spec:
//! error naming the invalid path)。Browse 走 `host::dialogs::pick_file`
//! 门控 —— 测试构建回 `None` = 取消, 字段不动 (spec: Canceling the picker
//! changes nothing)。

use gpui::gpui_kit::base::TestTextExt;
use gpui::gpui_kit::component::ActiveTheme;
use gpui::gpui_kit::component::input::{Input, InputState};
use gpui::gpui_kit::{
    AnyElement, AppContext, AsyncApp, Context, Entity, InteractiveElement, IntoElement,
    ParentElement, Render, StatefulInteractiveElement, Styled, Task, WeakEntity, Window, div,
};

use crate::app::TerminalApp;
use crate::vm::settings::SettingsHandle;

/// General 面板视图 (release 级, 经 service-config 注册表从
/// View > Settings… 开签)。
pub struct GeneralSettingsView {
    /// 弱 app — 保存经 `TerminalApp::save_pi_agent_path` (settings_path 在那头)。
    app: WeakEntity<TerminalApp>,
    /// 共享设置句柄 (构造期克隆 — 与工厂/回灌同一 Arc, D4 晚绑定)。
    settings: SettingsHandle,
    /// 路径输入 (首帧惰性建 — `InputState::new` 需 window, clangd 同款)。
    path_input: Option<Entity<InputState>>,
    /// 最近一次保存失败 (行内错误行; spec: reported in the panel)。
    error: Option<String>,
    /// browse… 对话框任务 (存续期保活, clangd 同款)。
    _browse_task: Option<Task<()>>,
}

impl GeneralSettingsView {
    /// 构造 (面板工厂调用): **不读 app** —— 只存弱引用与注入句柄。
    pub fn new(app: WeakEntity<TerminalApp>, settings: SettingsHandle) -> Self {
        Self {
            app,
            settings,
            path_input: None,
            error: None,
            _browse_task: None,
        }
    }

    /// 首帧一次性建输入 + 预填当前值 (读共享句柄, 不碰 TerminalApp lease)。
    fn ensure_input(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.path_input.is_some() {
            return;
        }
        let input = cx.new(|cx| InputState::new(window, cx));
        let current = self
            .settings
            .read()
            .expect("settings handle poisoned")
            .pi_agent_path
            .clone();
        if !current.is_empty() {
            input.update(cx, |state, cx| {
                state.set_value(current.as_str(), window, cx)
            });
        }
        self.path_input = Some(input);
    }

    /// browse…: 门控原生 picker → 选中填字段; 取消 (= 测试构建恒 None)
    /// 字段不动 (spec: Canceling the picker changes nothing)。
    fn browse(&mut self, cx: &mut Context<Self>) {
        let task = cx.spawn(async move |view, cx: &mut AsyncApp| {
            let Some(picked) = crate::host::dialogs::pick_file().await else {
                return; // 取消: 零改动
            };
            let text = picked.to_string_lossy().into_owned();
            view.update(cx, |view, cx| {
                let entity_id = cx.entity().entity_id();
                let input = view.path_input.clone();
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

    /// 保存: 校验 (须指名已存在文件) → 落盘 → 更新共享句柄。失败 = 行内
    /// 错误点名, **存储值不动** (spec: An invalid value SHALL NOT be
    /// persisted); 成功清错误。
    pub fn save(&mut self, cx: &mut Context<Self>) {
        let Some(input) = self.path_input.clone() else {
            return; // 首帧前无输入可存
        };
        let value = input.read(cx).value().to_string();
        let result = self.app.update(cx, |app, _| app.save_pi_agent_path(&value));
        self.error = match result {
            Ok(Ok(())) => None,
            Ok(Err(e)) => Some(e),
            Err(_) => Some("应用不可用 (窗口已关闭)".to_string()), // weak 升级失败
        };
        cx.notify();
    }
}

/// 单行观测口 (test_text 双挂, clangd 同款)。
fn row(text: String) -> AnyElement {
    div().child(text.clone()).test_text(text).into_any_element()
}

impl Render for GeneralSettingsView {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        self.ensure_input(window, cx);
        let input = self.path_input.clone().expect("ensure_input 已建路径输入");
        let on_save = cx.listener(|view, _ev, _window, cx| view.save(cx));
        let on_browse = cx.listener(|view, _ev, _window, cx| view.browse(cx));
        let theme_border = cx.theme().border;

        let mut root = div()
            .flex()
            .flex_col()
            .gap_1()
            .p_2()
            .child(row("pi agent path".to_string()))
            .child(
                div()
                    .flex()
                    .gap_1()
                    .child(Input::new(&input).w_full())
                    .child(
                        div()
                            .flex()
                            .gap_1()
                            .child(
                                div()
                                    .id("general-browse")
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
                                    .id("general-save")
                                    .cursor_pointer()
                                    .px_2()
                                    .py_1()
                                    .border_1()
                                    .rounded_md()
                                    .border_color(theme_border)
                                    .on_click(on_save)
                                    .child(div().child("save").test_text("save")),
                            ),
                    ),
            );
        if let Some(err) = &self.error {
            root = root.child(row(format!("error: {err}")));
        }
        root
    }
}

#[cfg(test)]
#[path = "general_tests.rs"]
mod tests;
