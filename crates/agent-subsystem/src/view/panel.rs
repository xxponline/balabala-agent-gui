//! Agent Templates 配置面板（change `add-agent-templates` D6）。
//!
//! 数据经窄缝 [`AgentTemplatesHost`]（宿主实现由 bin 提供）：面板自身无
//! 文件写路径，保存/删除只发服务 ask；Default 只读呈现（无 edit/delete）。

use std::sync::Arc;

use gpui::gpui_kit::base::TestTextExt;
use gpui::gpui_kit::component::ActiveTheme;
use gpui::gpui_kit::component::input::{Input, InputState, Textarea, TextareaState};
use gpui::gpui_kit::{
    App, AppContext, Context, Entity, InteractiveElement, IntoElement, ParentElement, Render,
    StatefulInteractiveElement, Styled, Window, div,
};

use crate::contract::{
    TemplateDraft, TemplateId, TemplateKind, TemplateView, TemplatesSnapshot, ToolSwitches,
};
use crate::template::default_template;

/// 当前编辑表单状态。
#[derive(Debug, Clone)]
struct FormState {
    /// `None` = 新建；`Some(id)` = 编辑该自定义模板（保留 id）。
    id: Option<TemplateId>,
    kind: TemplateKind,
    tools: ToolSwitches,
    trusted: bool,
}

/// Agent Templates 配置面板视图。
pub struct AgentTemplatesView {
    vm: Arc<dyn app_core::contract::agent::SessionsVm>,
    name_input: Option<Entity<InputState>>,
    prompt_input: Option<Entity<TextareaState>>,
    form: Option<FormState>,
    /// 下一次渲染要灌进输入的文本（切表单/开始编辑时设置）。
    pending_load: Option<(String, String)>,
    _task: gpui::gpui_kit::Task<()>,
}

impl AgentTemplatesView {
    pub fn new(cx: &mut Context<Self>, vm: Arc<dyn app_core::contract::agent::SessionsVm>) -> Self {
        let task = cx.spawn(async move |this, cx: &mut gpui::gpui_kit::AsyncApp| {
            loop {
                cx.background_executor()
                    .timer(std::time::Duration::from_secs(1))
                    .await;
                let Some(view) = this.upgrade() else {
                    break;
                };
                view.update(cx, |_, cx| cx.notify());
            }
        });
        Self {
            vm,
            name_input: None,
            prompt_input: None,
            form: None,
            pending_load: None,
            _task: task,
        }
    }

    fn ensure_inputs(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.name_input.is_none() {
            self.name_input = Some(cx.new(|cx| InputState::new(window, cx)));
        }
        if self.prompt_input.is_none() {
            self.prompt_input = Some(cx.new(|cx| TextareaState::new(window, cx)));
        }
        if let Some((name, prompt)) = self.pending_load.take() {
            if let Some(input) = &self.name_input {
                input.update(cx, |state, cx| state.set_value(name, window, cx));
            }
            if let Some(input) = &self.prompt_input {
                input.update(cx, |state, cx| state.set_value(prompt, window, cx));
            }
        }
    }

    /// 当前快照（`None` 时回落 Default 单条，保证面板始终可见 Default）。
    fn current_snapshot(&self, _cx: &App) -> TemplatesSnapshot {
        self.vm
            .templates_snapshot()
            .unwrap_or_else(|| TemplatesSnapshot {
                templates: Arc::from(vec![TemplateView::from_template(&default_template(), true)]),
            })
    }

    /// 开始新建表单。
    pub fn start_create(&mut self, cx: &mut Context<Self>) {
        self.form = Some(FormState {
            id: None,
            kind: TemplateKind::Customization,
            tools: ToolSwitches::default(),
            trusted: false,
        });
        self.pending_load = Some((String::new(), String::new()));
        cx.notify();
    }

    /// 打开某自定义模板的编辑表单（Default 不可编辑）。
    pub fn start_edit(&mut self, id: TemplateId, cx: &mut Context<Self>) {
        let snap = self.current_snapshot(cx);
        let Some(t) = snap.templates.iter().find(|t| t.id == id && !t.read_only) else {
            return;
        };
        self.form = Some(FormState {
            id: Some(t.id),
            kind: t.kind,
            tools: t.tools,
            trusted: t.trusted,
        });
        self.pending_load = Some((t.name.clone(), t.system_prompt.clone()));
        cx.notify();
    }

    pub fn form_id(&self) -> Option<Option<TemplateId>> {
        self.form.as_ref().map(|f| f.id)
    }

    pub fn set_kind(&mut self, kind: TemplateKind, cx: &mut Context<Self>) {
        if let Some(form) = self.form.as_mut() {
            form.kind = kind;
            cx.notify();
        }
    }

    pub fn toggle_trusted(&mut self, cx: &mut Context<Self>) {
        if let Some(form) = self.form.as_mut() {
            form.trusted = !form.trusted;
            cx.notify();
        }
    }

    /// 切换某个工具开关（按稳定名字）。
    pub fn toggle_tool(&mut self, name: &str, cx: &mut Context<Self>) {
        let Some(form) = self.form.as_mut() else {
            return;
        };
        let t = &mut form.tools;
        match name {
            "read" => t.read = !t.read,
            "bash" => t.bash = !t.bash,
            "powershell" => t.powershell = !t.powershell,
            "edit" => t.edit = !t.edit,
            "write" => t.write = !t.write,
            "grep" => t.grep = !t.grep,
            "find" => t.find = !t.find,
            "ls" => t.ls = !t.ls,
            "codemode" => t.codemode = !t.codemode,
            "ask_user" => t.ask_user = !t.ask_user,
            "handoff_to_implement" => t.handoff_to_implement = !t.handoff_to_implement,
            "common_missive" => t.common_missive = !t.common_missive,
            _ => return,
        }
        cx.notify();
    }

    /// 提交表单（读输入 → 经窄缝发保存 ask）。
    pub fn submit(&mut self, cx: &mut Context<Self>) {
        let Some(form) = self.form.clone() else {
            return;
        };
        let name = self
            .name_input
            .as_ref()
            .map(|i| i.read(cx).value().to_string())
            .unwrap_or_default();
        let system_prompt = self
            .prompt_input
            .as_ref()
            .map(|i| i.read(cx).value().to_string())
            .unwrap_or_default();
        let draft = TemplateDraft {
            id: form.id,
            name,
            kind: form.kind,
            system_prompt,
            tools: form.tools,
            trusted: form.trusted,
        };
        self.vm.save_template(draft);
        cx.notify();
    }

    /// 删除自定义模板（Default 忽略）。
    pub fn request_delete(&mut self, id: TemplateId, cx: &mut Context<Self>) {
        if id.is_default() {
            return;
        }
        self.vm.delete_template(id);
        cx.notify();
    }

    /// 供测试注入输入值（需 window）。
    pub fn set_inputs(
        &mut self,
        name: &str,
        prompt: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.ensure_inputs(window, cx);
        if let Some(input) = &self.name_input {
            input.update(cx, |state, cx| state.set_value(name, window, cx));
        }
        if let Some(input) = &self.prompt_input {
            input.update(cx, |state, cx| state.set_value(prompt, window, cx));
        }
    }
}

const TOOL_LABELS: [(&str, &str); 12] = [
    ("read", "read"),
    ("bash", "bash"),
    ("powershell", "powershell"),
    ("edit", "edit"),
    ("write", "write"),
    ("grep", "grep"),
    ("find", "find"),
    ("ls", "ls"),
    ("codemode", "codemode"),
    ("ask_user", "ask_user"),
    ("handoff_to_implement", "handoff_to_implement"),
    ("common_missive", "common_missive"),
];

fn tool_on(tools: &ToolSwitches, name: &str) -> bool {
    match name {
        "read" => tools.read,
        "bash" => tools.bash,
        "powershell" => tools.powershell,
        "edit" => tools.edit,
        "write" => tools.write,
        "grep" => tools.grep,
        "find" => tools.find,
        "ls" => tools.ls,
        "codemode" => tools.codemode,
        "ask_user" => tools.ask_user,
        "handoff_to_implement" => tools.handoff_to_implement,
        "common_missive" => tools.common_missive,
        _ => false,
    }
}

fn text_row(text: String) -> gpui::gpui_kit::AnyElement {
    div().child(text.clone()).test_text(text).into_any_element()
}

fn button(
    id: String,
    label: &'static str,
    on_click: impl Fn(&gpui::gpui_kit::ClickEvent, &mut Window, &mut App) + 'static,
    border: gpui::gpui_kit::Hsla,
) -> gpui::gpui_kit::AnyElement {
    div()
        .id(id)
        .cursor_pointer()
        .px_2()
        .py_1()
        .border_1()
        .rounded_md()
        .border_color(border)
        .on_click(on_click)
        .child(div().child(label).test_text(label))
        .into_any_element()
}

impl Render for AgentTemplatesView {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let snap = self.current_snapshot(cx);
        let border = cx.theme().border;
        let mut root = div().flex().flex_col().gap_1().p_2();
        root = root.child(text_row("Agent Templates".to_string()));

        for t in snap.templates.iter() {
            let id = t.id;
            let mut row = div().flex().gap_1().items_center().child(text_row(format!(
                "{} [{}]",
                t.name,
                t.kind.as_str()
            )));
            if t.read_only {
                row = row.child(text_row("read-only".to_string()));
            } else {
                let on_edit = cx.listener(move |view, _ev, _w, cx| view.start_edit(id, cx));
                row = row.child(button(
                    format!("agent-template-edit-{}", id.0),
                    "edit",
                    on_edit,
                    border,
                ));
                let on_delete = cx.listener(move |view, _ev, _w, cx| view.request_delete(id, cx));
                row = row.child(button(
                    format!("agent-template-delete-{}", id.0),
                    "delete",
                    on_delete,
                    border,
                ));
            }
            root = root.child(row);
        }

        let on_new = cx.listener(|view, _ev, _w, cx| view.start_create(cx));
        root = root.child(button(
            "agent-template-new".to_string(),
            "new template",
            on_new,
            border,
        ));

        if let Some(form) = self.form.clone() {
            self.ensure_inputs(window, cx);
            let name_input = self.name_input.clone().expect("inputs ensured");
            let prompt_input = self.prompt_input.clone().expect("inputs ensured");
            root = root
                .child(text_row("name".to_string()))
                .child(div().child(Input::new(&name_input).w_full()))
                .child(text_row("type".to_string()));
            let mut kinds = div().flex().gap_1();
            for kind in TemplateKind::ALL {
                let selected = form.kind == kind;
                let on_kind = cx.listener(move |view, _ev, _w, cx| view.set_kind(kind, cx));
                let label = if selected {
                    format!("type:{}*", kind.as_str())
                } else {
                    format!("type:{}", kind.as_str())
                };
                kinds = kinds.child(
                    div()
                        .id(format!("agent-template-kind-{}", kind.as_str()))
                        .cursor_pointer()
                        .on_click(on_kind)
                        .child(text_row(label)),
                );
            }
            root = root.child(kinds);
            root = root.child(text_row("system prompt".to_string()));
            root = root.child(
                div()
                    .h(gpui::gpui_kit::px(80.))
                    .child(Textarea::new(&prompt_input).w_full()),
            );
            root = root.child(text_row("tools".to_string()));
            let mut tools_row = div().flex().flex_wrap().gap_1();
            for (name, _label) in TOOL_LABELS {
                let on = tool_on(&form.tools, name);
                let marker = if on { "on" } else { "off" };
                let text = format!("{name}={marker}");
                let name_owned = name.to_string();
                let on_toggle =
                    cx.listener(move |view, _ev, _w, cx| view.toggle_tool(&name_owned, cx));
                tools_row = tools_row.child(
                    div()
                        .id(format!("agent-template-tool-{name}"))
                        .cursor_pointer()
                        .on_click(on_toggle)
                        .child(text_row(text)),
                );
            }
            root = root.child(tools_row);
            let trusted_text = if form.trusted {
                "trust=on"
            } else {
                "trust=off"
            };
            let on_trust = cx.listener(|view, _ev, _w, cx| view.toggle_trusted(cx));
            root = root.child(
                div()
                    .id("agent-template-trust")
                    .cursor_pointer()
                    .on_click(on_trust)
                    .child(text_row(trusted_text.to_string())),
            );
            let on_save = cx.listener(|view, _ev, _w, cx| view.submit(cx));
            root = root.child(button(
                "agent-template-save".to_string(),
                "save",
                on_save,
                border,
            ));
        }

        root
    }
}
