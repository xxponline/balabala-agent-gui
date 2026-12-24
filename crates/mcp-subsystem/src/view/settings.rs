//! MCP 设置面板（change `add-mcp-settings-panel` D1）：中槽配置面板，
//! 编辑整个服务器列表（增/删/改名/mode/enabled/传输与协议适配器字段/
//! 模板反向勾选），并提供不落盘的 Connect Check。
//!
//! 数据只经 `McpVm`：读快照、发 `save_server`/`remove_server`/
//! `probe_transport`（ask 形，结果回表单行内槽）；无文件写路径。

use std::collections::BTreeMap;
use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::Arc;
use std::time::Duration;

use gpui::gpui_kit::base::{TestSupportExt, TestTextExt};
use gpui::gpui_kit::component::ActiveTheme;
use gpui::gpui_kit::component::input::{Input, InputState, Textarea, TextareaState};
use gpui::gpui_kit::{
    AnyElement, App, AppContext, Context, Entity, InteractiveElement, IntoElement, ParentElement,
    Render, StatefulInteractiveElement, Styled, Task, Window, div,
};

use app_core::contract::mcp::{
    McpMode, McpServerDraft, McpServerView, McpSnapshot, McpTransportConfig, McpTransportKind,
    McpVm, ServerId,
};

/// 面板版本轮询间隔（同 Agent Templates 先例：面板自持通知，不跨线程碰实体）。
pub const POLL_INTERVAL: Duration = Duration::from_secs(1);

/// 表单文本字段键（每键一个 `InputState`，随传输切换保留各自文本）。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Field {
    Id,
    Name,
    Command,
    Args,
    Env,
    Cwd,
    Url,
    Headers,
    Host,
    Port,
    ConnectTimeoutS,
    TimeoutS,
}

impl Field {
    pub fn label(self) -> &'static str {
        match self {
            Field::Id => "id",
            Field::Name => "name",
            Field::Command => "command",
            Field::Args => "args (one per line)",
            Field::Env => "env (KEY=VALUE per line)",
            Field::Cwd => "cwd (optional)",
            Field::Url => "url",
            Field::Headers => "headers (KEY=VALUE per line)",
            Field::Host => "host",
            Field::Port => "port",
            Field::ConnectTimeoutS => "connect_timeout_s",
            Field::TimeoutS => "timeout_s",
        }
    }

    fn key(self) -> &'static str {
        match self {
            Field::Id => "id",
            Field::Name => "name",
            Field::Command => "command",
            Field::Args => "args",
            Field::Env => "env",
            Field::Cwd => "cwd",
            Field::Url => "url",
            Field::Headers => "headers",
            Field::Host => "host",
            Field::Port => "port",
            Field::ConnectTimeoutS => "connect_timeout_s",
            Field::TimeoutS => "timeout_s",
        }
    }

    /// 首次切到某传输时该字段的缺省文本（空 = 空串）。
    fn default_value(self) -> &'static str {
        match self {
            Field::Host => "127.0.0.1",
            Field::Port => "9876",
            Field::ConnectTimeoutS => "10",
            Field::TimeoutS => "600",
            _ => "",
        }
    }
}

/// 某传输的字段组（界面顺序）。
fn fields_for(kind: McpTransportKind) -> &'static [Field] {
    match kind {
        McpTransportKind::Stdio => &[Field::Command, Field::Args, Field::Env, Field::Cwd],
        McpTransportKind::StreamableHttp => &[Field::Url, Field::Headers],
        McpTransportKind::BlenderLab => &[
            Field::Host,
            Field::Port,
            Field::ConnectTimeoutS,
            Field::TimeoutS,
        ],
    }
}

/// 字段文本控件：单行 `Input`；`args`/`env`/`headers` 用多行 `Textarea`
/// （按行解析，单行控件会吞掉换行）。
enum TextInput {
    Line(Entity<InputState>),
    Area(Entity<TextareaState>),
}

impl TextInput {
    fn value(&self, cx: &App) -> String {
        match self {
            TextInput::Line(e) => e.read(cx).value().to_string(),
            TextInput::Area(e) => e.read(cx).value().to_string(),
        }
    }
    fn set_value(&self, value: &str, window: &mut Window, cx: &mut App) {
        match self {
            TextInput::Line(e) => e.update(cx, |s, cx| s.set_value(value, window, cx)),
            TextInput::Area(e) => e.update(cx, |s, cx| s.set_value(value, window, cx)),
        }
    }
}

/// 多行字段（按行解析）。
fn is_multiline(field: Field) -> bool {
    matches!(field, Field::Args | Field::Env | Field::Headers)
}

/// 当前表单的非文本状态（文本在 `inputs`）。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FormState {
    /// `None` = 新建（id 可填）；`Some(id)` = 编辑（id 不可变）。
    pub editing: Option<ServerId>,
    /// 当前选中的协议适配器 = 传输种类。
    pub kind: McpTransportKind,
    pub mcp_mode: McpMode,
    pub enabled: bool,
    pub templates: Vec<u64>,
}

/// MCP 设置面板视图（中槽）。
pub struct McpSettingsView {
    vm: Arc<dyn McpVm>,
    form: Option<FormState>,
    inputs: HashMap<Field, TextInput>,
    /// 下一次进入渲染/建输入时要灌入的文本（加载表单/首建某传输字段）。
    pending_load: Vec<(Field, String)>,
    /// 行内错误（预检/服务回执/probe 失败），与表单同屏。
    error: Option<String>,
    probe_result: Option<String>,
    probe_in_flight: bool,
    probe_seq: u64,
    save_in_flight: bool,
    /// 删除二段确认：待确认的服务器。
    pending_delete: Option<ServerId>,
    save_task: Option<Task<()>>,
    probe_task: Option<Task<()>>,
    delete_task: Option<Task<()>>,
    _poll: Task<()>,
}

impl McpSettingsView {
    pub fn new(cx: &mut Context<Self>, vm: Arc<dyn McpVm>) -> Self {
        let poll = cx.spawn(async move |this, cx: &mut gpui::gpui_kit::AsyncApp| {
            loop {
                cx.background_executor().timer(POLL_INTERVAL).await;
                let Some(view) = this.upgrade() else {
                    break;
                };
                view.update(cx, |_, cx| cx.notify());
            }
        });
        Self {
            vm,
            form: None,
            inputs: HashMap::new(),
            pending_load: Vec::new(),
            error: None,
            probe_result: None,
            probe_in_flight: false,
            probe_seq: 0,
            save_in_flight: false,
            pending_delete: None,
            save_task: None,
            probe_task: None,
            delete_task: None,
            _poll: poll,
        }
    }

    // ---------- 读口（测试/渲染共用） ----------

    pub fn form(&self) -> Option<&FormState> {
        self.form.as_ref()
    }

    pub fn error(&self) -> Option<&str> {
        self.error.as_deref()
    }

    pub fn probe_result(&self) -> Option<&str> {
        self.probe_result.as_deref()
    }

    pub fn probe_in_flight(&self) -> bool {
        self.probe_in_flight
    }

    pub fn save_in_flight(&self) -> bool {
        self.save_in_flight
    }

    pub fn pending_delete(&self) -> Option<&ServerId> {
        self.pending_delete.as_ref()
    }

    fn current_snapshot(&self) -> McpSnapshot {
        self.vm.snapshot().map(|s| (*s).clone()).unwrap_or_default()
    }

    fn read_field(&self, field: Field, cx: &App) -> String {
        self.inputs
            .get(&field)
            .map(|e| e.value(cx))
            .unwrap_or_default()
    }

    // ---------- 表单装载 ----------

    fn clear_transient(&mut self) {
        self.error = None;
        self.probe_result = None;
        self.probe_in_flight = false;
        self.probe_seq = self.probe_seq.wrapping_add(1);
        self.pending_delete = None;
    }

    /// 开始新建表单。
    pub fn start_create(&mut self, cx: &mut Context<Self>) {
        self.form = Some(FormState {
            editing: None,
            kind: McpTransportKind::Stdio,
            mcp_mode: McpMode::Shared,
            enabled: true,
            templates: Vec::new(),
        });
        self.clear_transient();
        self.pending_load.clear();
        self.pending_load.push((Field::Id, String::new()));
        self.pending_load.push((Field::Name, String::new()));
        for f in fields_for(McpTransportKind::Stdio) {
            let v = f.default_value().to_string();
            self.pending_load.push((*f, v));
        }
        cx.notify();
    }

    /// 选中某服务器进入编辑表单（预填快照里的完整传输配置）。
    pub fn start_edit(&mut self, id: &ServerId, cx: &mut Context<Self>) {
        let Some(server) = self
            .current_snapshot()
            .servers
            .iter()
            .find(|s| &s.id == id)
            .cloned()
        else {
            return;
        };
        let config = &server.transport_config;
        self.form = Some(FormState {
            editing: Some(server.id.clone()),
            kind: config.kind(),
            mcp_mode: server.mode,
            enabled: server.enabled,
            templates: server.templates.to_vec(),
        });
        self.clear_transient();
        self.pending_load.clear();
        self.pending_load.push((Field::Id, server.id.0.clone()));
        self.pending_load.push((Field::Name, server.name.clone()));
        match config {
            McpTransportConfig::Stdio {
                command,
                args,
                env,
                cwd,
            } => {
                self.pending_load.push((Field::Command, command.clone()));
                self.pending_load.push((Field::Args, args.join("\n")));
                self.pending_load.push((Field::Env, kv_lines(env)));
                self.pending_load.push((
                    Field::Cwd,
                    cwd.as_ref()
                        .map(|p| p.display().to_string())
                        .unwrap_or_default(),
                ));
            }
            McpTransportConfig::StreamableHttp { url, headers } => {
                self.pending_load.push((Field::Url, url.clone()));
                self.pending_load.push((Field::Headers, kv_lines(headers)));
            }
            McpTransportConfig::BlenderLab {
                host,
                port,
                connect_timeout_s,
                timeout_s,
            } => {
                self.pending_load.push((Field::Host, host.clone()));
                self.pending_load.push((Field::Port, port.to_string()));
                self.pending_load
                    .push((Field::ConnectTimeoutS, connect_timeout_s.to_string()));
                self.pending_load
                    .push((Field::TimeoutS, timeout_s.to_string()));
            }
        }
        cx.notify();
    }

    /// 切换协议适配器（传输种类）：字段组随选择换，已有的字段文本保留。
    pub fn set_transport(&mut self, kind: McpTransportKind, cx: &mut Context<Self>) {
        let Some(form) = self.form.as_mut() else {
            return;
        };
        if form.kind == kind {
            return;
        }
        form.kind = kind;
        for f in fields_for(kind) {
            if !self.inputs.contains_key(f) && !self.pending_load.iter().any(|(pf, _)| pf == f) {
                self.pending_load.push((*f, f.default_value().to_string()));
            }
        }
        cx.notify();
    }

    pub fn set_mode(&mut self, mode: McpMode, cx: &mut Context<Self>) {
        if let Some(form) = self.form.as_mut() {
            form.mcp_mode = mode;
            cx.notify();
        }
    }

    pub fn toggle_enabled(&mut self, cx: &mut Context<Self>) {
        if let Some(form) = self.form.as_mut() {
            form.enabled = !form.enabled;
            cx.notify();
        }
    }

    /// 模板反向勾选：编辑态同步发 `set_templates`（新建态随草稿带上）。
    pub fn toggle_template(&mut self, template: u64, cx: &mut Context<Self>) {
        let Some(form) = self.form.as_mut() else {
            return;
        };
        if let Some(pos) = form.templates.iter().position(|t| *t == template) {
            form.templates.remove(pos);
        } else {
            form.templates.push(template);
            form.templates.sort_unstable();
        }
        let next = form.templates.clone();
        let editing = form.editing.clone();
        if let Some(id) = editing {
            self.vm.set_templates(id, next);
        }
        cx.notify();
    }

    /// 供测试/程序注入某字段文本（需 window）。
    pub fn set_field(
        &mut self,
        field: Field,
        value: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.ensure_input(field, window, cx);
        if let Some(input) = self.inputs.get(&field) {
            input.set_value(value, window, cx);
        }
        cx.notify();
    }

    /// 读当前字段文本（测试断言用）。
    pub fn field_value(&self, field: Field, cx: &App) -> String {
        self.read_field(field, cx)
    }

    fn ensure_input(&mut self, field: Field, window: &mut Window, cx: &mut Context<Self>) {
        if !self.inputs.contains_key(&field) {
            let state = if is_multiline(field) {
                TextInput::Area(cx.new(|cx| TextareaState::new(window, cx)))
            } else {
                TextInput::Line(cx.new(|cx| InputState::new(window, cx)))
            };
            self.inputs.insert(field, state);
        }
        if let Some(pos) = self.pending_load.iter().position(|(f, _)| *f == field) {
            let (_, value) = self.pending_load.remove(pos);
            if let Some(input) = self.inputs.get(&field) {
                input.set_value(&value, window, cx);
            }
        }
    }

    fn ensure_inputs(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(form) = self.form.clone() else {
            return;
        };
        if form.editing.is_none() {
            self.ensure_input(Field::Id, window, cx);
        }
        self.ensure_input(Field::Name, window, cx);
        for f in fields_for(form.kind) {
            self.ensure_input(*f, window, cx);
        }
    }

    // ---------- 草稿构建（面板预检，D7） ----------

    fn build_transport(
        &self,
        kind: McpTransportKind,
        cx: &App,
    ) -> Result<McpTransportConfig, String> {
        match kind {
            McpTransportKind::Stdio => {
                let command = self.read_field(Field::Command, cx).trim().to_string();
                if command.is_empty() {
                    return Err("empty stdio command".into());
                }
                let args: Vec<String> = self
                    .read_field(Field::Args, cx)
                    .lines()
                    .map(str::trim)
                    .filter(|l| !l.is_empty())
                    .map(str::to_string)
                    .collect();
                let env = parse_kv(&self.read_field(Field::Env, cx), "env")?;
                let cwd_text = self.read_field(Field::Cwd, cx).trim().to_string();
                let cwd = if cwd_text.is_empty() {
                    None
                } else {
                    Some(PathBuf::from(cwd_text))
                };
                Ok(McpTransportConfig::Stdio {
                    command,
                    args,
                    env,
                    cwd,
                })
            }
            McpTransportKind::StreamableHttp => {
                let url = self.read_field(Field::Url, cx).trim().to_string();
                if url.is_empty() {
                    return Err("empty streamable-http url".into());
                }
                let headers = parse_kv(&self.read_field(Field::Headers, cx), "headers")?;
                Ok(McpTransportConfig::StreamableHttp { url, headers })
            }
            McpTransportKind::BlenderLab => {
                let host = self.read_field(Field::Host, cx).trim().to_string();
                let host = if host.is_empty() {
                    "127.0.0.1".to_string()
                } else {
                    host
                };
                let port = parse_or(&self.read_field(Field::Port, cx), 9876u16, "port")?;
                let connect_timeout_s = parse_or(
                    &self.read_field(Field::ConnectTimeoutS, cx),
                    10u64,
                    "connect_timeout_s",
                )?;
                let timeout_s =
                    parse_or(&self.read_field(Field::TimeoutS, cx), 600u64, "timeout_s")?;
                Ok(McpTransportConfig::BlenderLab {
                    host,
                    port,
                    connect_timeout_s,
                    timeout_s,
                })
            }
        }
    }

    fn build_draft(&self, form: &FormState, cx: &App) -> Result<McpServerDraft, String> {
        let id = match &form.editing {
            Some(id) => id.clone(),
            None => ServerId::new(self.read_field(Field::Id, cx).trim().to_string()),
        };
        if !id.is_valid() {
            return Err(format!("invalid server id: {}", id.0));
        }
        if form.editing.is_none() && self.current_snapshot().servers.iter().any(|s| s.id == id) {
            return Err(format!("duplicate server id: {}", id.0));
        }
        let name = self.read_field(Field::Name, cx).trim().to_string();
        if name.is_empty() {
            return Err(format!("empty server name: {}", id.0));
        }
        let transport = self.build_transport(form.kind, cx)?;
        Ok(McpServerDraft {
            id,
            name,
            mode: form.mcp_mode,
            enabled: form.enabled,
            transport,
            templates: form.templates.clone(),
        })
    }

    // ---------- 动作 ----------

    /// 提交表单（预检 → `save_server` ask，结果回行内槽）。
    pub fn submit(&mut self, cx: &mut Context<Self>) {
        let Some(form) = self.form.clone() else {
            return;
        };
        let draft = match self.build_draft(&form, cx) {
            Ok(d) => d,
            Err(e) => {
                self.error = Some(e);
                cx.notify();
                return;
            }
        };
        self.error = None;
        self.save_in_flight = true;
        let fut = self.vm.save_server(draft.clone());
        self.save_task = Some(cx.spawn(async move |this, cx| {
            let res = fut.await;
            let _ = this.update(cx, |view, cx| {
                view.save_in_flight = false;
                match res {
                    Ok(()) => {
                        view.error = None;
                        if let Some(f) = view.form.as_mut()
                            && f.editing.is_none()
                        {
                            f.editing = Some(draft.id.clone());
                        }
                    }
                    Err(e) => view.error = Some(e),
                }
                cx.notify();
            });
        }));
        cx.notify();
    }

    /// Connect Check：只探测当前表单草稿（不落盘）；旧探测的回执按序号丢弃。
    pub fn connect_check(&mut self, cx: &mut Context<Self>) {
        let Some(form) = self.form.clone() else {
            return;
        };
        let transport = match self.build_transport(form.kind, cx) {
            Ok(t) => t,
            Err(e) => {
                self.error = Some(e);
                cx.notify();
                return;
            }
        };
        self.probe_seq = self.probe_seq.wrapping_add(1);
        let seq = self.probe_seq;
        self.probe_in_flight = true;
        self.probe_result = None;
        self.error = None;
        let fut = self.vm.probe_transport(transport);
        self.probe_task = Some(cx.spawn(async move |this, cx| {
            let res = fut.await;
            let _ = this.update(cx, |view, cx| {
                if view.probe_seq != seq {
                    return; // 过期回执：丢弃
                }
                view.probe_in_flight = false;
                match res {
                    Ok(report) => {
                        view.probe_result =
                            Some(format!("connected · {} tools", report.tool_count));
                        view.error = None;
                    }
                    Err(e) => {
                        view.probe_result = None;
                        view.error = Some(format!("connect check failed: {e}"));
                    }
                }
                cx.notify();
            });
        }));
        cx.notify();
    }

    /// 删除：首点进二段确认（不动服务），再点才真删。
    pub fn request_delete(&mut self, id: &ServerId, cx: &mut Context<Self>) {
        if self.pending_delete.as_ref() != Some(id) {
            self.pending_delete = Some(id.clone());
            cx.notify();
            return;
        }
        self.pending_delete = None;
        let rid = id.clone();
        let fut = self.vm.remove_server(id.clone());
        self.delete_task = Some(cx.spawn(async move |this, cx| {
            let res = fut.await;
            let _ = this.update(cx, |view, cx| {
                match res {
                    Ok(()) => {
                        view.error = None;
                        if matches!(&view.form, Some(f) if f.editing.as_ref() == Some(&rid)) {
                            view.form = None;
                        }
                    }
                    Err(e) => view.error = Some(e),
                }
                cx.notify();
            });
        }));
        cx.notify();
    }

    pub fn cancel_delete(&mut self, cx: &mut Context<Self>) {
        self.pending_delete = None;
        cx.notify();
    }
}

// ---------- 纯辅助 ----------

fn kv_lines(map: &BTreeMap<String, String>) -> String {
    map.iter()
        .map(|(k, v)| format!("{k}={v}"))
        .collect::<Vec<_>>()
        .join("\n")
}

/// `KEY=VALUE` 行解析（空行忽略；缺 `=` 或空键 = 行内错误，不静默丢）。
fn parse_kv(text: &str, field: &str) -> Result<BTreeMap<String, String>, String> {
    let mut out = BTreeMap::new();
    for line in text.lines() {
        let line = line.trim();
        if line.is_empty() {
            continue;
        }
        let Some((k, v)) = line.split_once('=') else {
            return Err(format!("{field}: expected KEY=VALUE, got `{line}`"));
        };
        let k = k.trim();
        if k.is_empty() {
            return Err(format!("{field}: empty key in `{line}`"));
        }
        out.insert(k.to_string(), v.to_string());
    }
    Ok(out)
}

fn parse_or<T>(text: &str, default: T, field: &str) -> Result<T, String>
where
    T: std::str::FromStr + std::fmt::Display,
{
    let t = text.trim();
    if t.is_empty() {
        return Ok(default);
    }
    t.parse::<T>()
        .map_err(|_| format!("invalid {field}: `{t}`"))
}

fn text_row(text: String) -> AnyElement {
    div().child(text.clone()).test_text(text).into_any_element()
}

fn clickable(
    id: String,
    label: String,
    border: gpui::gpui_kit::Hsla,
    on_click: impl Fn(&gpui::gpui_kit::ClickEvent, &mut Window, &mut App) + 'static,
) -> AnyElement {
    div()
        .id(id)
        .cursor_pointer()
        .px_2()
        .py_0p5()
        .border_1()
        .rounded_md()
        .border_color(border)
        .on_click(on_click)
        .child(div().child(label.clone()).test_text(label))
        .into_any_element()
}

// ---------- 渲染 ----------

impl Render for McpSettingsView {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let snap = self.current_snapshot();
        let border = cx.theme().border;
        let muted = cx.theme().muted_foreground;
        let templates = self.vm.template_choices();

        let mut root = div()
            .id("mcp-settings-root")
            .test_support()
            .size_full()
            .flex()
            .flex_col()
            .gap_2()
            .p_3()
            .child(text_row("MCP Settings".to_string()));

        // ---- 服务器列表 ----
        let mut list = div()
            .id("mcp-settings-list")
            .test_support()
            .flex()
            .flex_col()
            .gap_1();
        for s in snap.servers.iter() {
            list = list.child(self.server_row(s, border, muted, cx));
        }
        root = root.child(list);

        let on_new = cx.listener(|view, _ev, _w, cx| view.start_create(cx));
        root = root.child(clickable(
            "mcp-settings-new".to_string(),
            "new server".to_string(),
            border,
            on_new,
        ));

        // ---- 表单 ----
        if self.form.is_some() {
            self.ensure_inputs(window, cx);
            let form = self.form.clone().expect("form present");
            let mut form_el = div()
                .id("mcp-settings-form")
                .test_support()
                .flex()
                .flex_col()
                .gap_1()
                .border_t_1()
                .border_color(border)
                .pt_2();

            // id：新建可填，编辑只读
            match &form.editing {
                Some(id) => {
                    form_el = form_el.child(text_row(format!("id: {}", id.0)));
                }
                None => {
                    form_el = form_el.child(self.field_row(Field::Id, muted));
                }
            }
            form_el = form_el.child(self.field_row(Field::Name, muted));

            // mode
            let mut mode_row = div().flex().gap_1();
            for mode in [McpMode::Shared, McpMode::Exclusive] {
                let selected = form.mcp_mode == mode;
                let label = if selected {
                    format!("mode:{}*", mode.as_str())
                } else {
                    format!("mode:{}", mode.as_str())
                };
                let on_mode = cx.listener(move |view, _ev, _w, cx| view.set_mode(mode, cx));
                mode_row = mode_row.child(clickable(
                    format!("mcp-settings-mode-{}", mode.as_str()),
                    label,
                    border,
                    on_mode,
                ));
            }
            form_el = form_el.child(mode_row);

            // enabled
            let enabled_label = if form.enabled {
                "enabled=on"
            } else {
                "enabled=off"
            };
            let on_enabled = cx.listener(|view, _ev, _w, cx| view.toggle_enabled(cx));
            form_el = form_el.child(clickable(
                "mcp-settings-enabled".to_string(),
                enabled_label.to_string(),
                border,
                on_enabled,
            ));

            // 协议适配器（传输选择）
            let mut transport_row = div().flex().gap_1();
            for kind in McpTransportKind::ALL {
                let selected = form.kind == kind;
                let label = if selected {
                    format!("transport:{}*", kind.as_str())
                } else {
                    format!("transport:{}", kind.as_str())
                };
                let on_kind = cx.listener(move |view, _ev, _w, cx| view.set_transport(kind, cx));
                transport_row = transport_row.child(clickable(
                    format!("mcp-settings-transport-{}", kind.as_str()),
                    label,
                    border,
                    on_kind,
                ));
            }
            form_el = form_el.child(transport_row);

            // 该传输自己的字段组
            for f in fields_for(form.kind) {
                form_el = form_el.child(self.field_row(*f, muted));
            }

            // 模板反向勾选
            let mut tmpl_row = div().flex().flex_wrap().gap_1().items_center();
            tmpl_row = tmpl_row.child(text_row("templates".to_string()));
            for t in templates.iter() {
                let mark = if form.templates.contains(&t.id) {
                    "x"
                } else {
                    " "
                };
                let label = format!("[{mark}] {}", t.label);
                let tid = t.id;
                let on_t = cx.listener(move |view, _ev, _w, cx| view.toggle_template(tid, cx));
                tmpl_row = tmpl_row.child(clickable(
                    format!("mcp-settings-template-{}", t.id),
                    label,
                    border,
                    on_t,
                ));
            }
            form_el = form_el.child(tmpl_row);

            // 动作：保存 / Connect Check
            let mut actions = div().flex().gap_1();
            let on_save = cx.listener(|view, _ev, _w, cx| view.submit(cx));
            actions = actions.child(clickable(
                "mcp-settings-save".to_string(),
                if self.save_in_flight {
                    "saving…".to_string()
                } else {
                    "save".to_string()
                },
                border,
                on_save,
            ));
            let on_probe = cx.listener(|view, _ev, _w, cx| view.connect_check(cx));
            actions = actions.child(clickable(
                "mcp-settings-probe".to_string(),
                "connect check".to_string(),
                border,
                on_probe,
            ));
            form_el = form_el.child(actions);

            if self.probe_in_flight {
                form_el = form_el.child(
                    div()
                        .id("mcp-settings-probe-status")
                        .test_support()
                        .text_xs()
                        .text_color(muted)
                        .child("checking…")
                        .test_text("checking…"),
                );
            } else if let Some(res) = &self.probe_result {
                form_el = form_el.child(
                    div()
                        .id("mcp-settings-probe-status")
                        .test_support()
                        .text_xs()
                        .child(res.clone())
                        .test_text(res.clone()),
                );
            }
            if let Some(err) = &self.error {
                form_el = form_el.child(
                    div()
                        .id("mcp-settings-error")
                        .test_support()
                        .text_xs()
                        .child(err.clone())
                        .test_text(err.clone()),
                );
            }
            root = root.child(form_el);
        }

        // 无表单时的行内错误也要可见
        if self.form.is_none()
            && let Some(err) = &self.error
        {
            root = root.child(
                div()
                    .id("mcp-settings-error")
                    .test_support()
                    .text_xs()
                    .child(err.clone())
                    .test_text(err.clone()),
            );
        }

        root
    }
}

impl McpSettingsView {
    /// 服务器行：点击进入编辑；删除按钮二段确认。
    fn server_row(
        &self,
        server: &McpServerView,
        border: gpui::gpui_kit::Hsla,
        muted: gpui::gpui_kit::Hsla,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let id = server.id.clone();
        let pending = self.pending_delete.as_ref() == Some(&id);
        let selected = matches!(&self.form, Some(f) if f.editing.as_ref() == Some(&id));
        let summary = format!(
            "{} · {} · {} · {} tools",
            server.id.0,
            server.name,
            server.state.label(),
            server.tool_count
        );
        let sel_id = server.id.clone();
        let on_select = cx.listener(move |view, _ev, _w, cx| view.start_edit(&sel_id, cx));
        let mut row = div()
            .id(format!("mcp-settings-row-{}", server.id.0))
            .test_support()
            .flex()
            .items_center()
            .justify_between()
            .gap_2()
            .cursor_pointer()
            .on_click(on_select)
            .child(div().text_sm().child(summary.clone()).test_text(summary));
        if selected {
            row = row.child(
                div()
                    .text_xs()
                    .text_color(muted)
                    .child("selected")
                    .test_text("selected"),
            );
        }
        let del_id = server.id.clone();
        let del_label = if pending { "confirm delete" } else { "delete" };
        let on_del = cx.listener(move |view, _ev, _w, cx| view.request_delete(&del_id, cx));
        row = row.child(clickable(
            format!("mcp-settings-delete-{}", server.id.0),
            del_label.to_string(),
            border,
            on_del,
        ));
        if pending {
            let on_cancel = cx.listener(|view, _ev, _w, cx| view.cancel_delete(cx));
            row = row.child(clickable(
                format!("mcp-settings-cancel-delete-{}", server.id.0),
                "cancel".to_string(),
                border,
                on_cancel,
            ));
        }
        row.into_any_element()
    }

    fn field_row(&self, field: Field, muted: gpui::gpui_kit::Hsla) -> AnyElement {
        let input = self.inputs.get(&field).map(|i| match i {
            TextInput::Line(e) => TextInput::Line(e.clone()),
            TextInput::Area(e) => TextInput::Area(e.clone()),
        });
        let mut row = div()
            .id(format!("mcp-settings-field-{}", field.key()))
            .test_support()
            .flex()
            .flex_col()
            .gap_0p5()
            .child(
                div()
                    .text_xs()
                    .text_color(muted)
                    .child(field.label())
                    .test_text(field.label()),
            );
        match input {
            Some(TextInput::Line(entity)) => {
                row = row.child(div().child(Input::new(&entity).w_full()));
            }
            Some(TextInput::Area(entity)) => {
                row = row.child(
                    div()
                        .h(gpui::gpui_kit::px(60.))
                        .child(Textarea::new(&entity).w_full()),
                );
            }
            None => {}
        }
        row.into_any_element()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use app_core::contract::PortFuture;
    use app_core::contract::mcp::{
        Effect, McpEvents, ProbeReport, ServerState, SessionChoice, TemplateChoice,
    };
    use app_core::tokio::sync::oneshot;
    use app_core::vocab::SessionId;
    use gpui::gpui_kit::test::TestWindowExt;
    use gpui::gpui_kit::{
        AnyWindowHandle, Bounds, Point, TestAppContext, WindowBounds, WindowOptions, px, size,
    };
    use std::collections::VecDeque;
    use std::sync::atomic::{AtomicU64, Ordering};
    use std::sync::{Mutex, MutexGuard};

    fn lock<T>(m: &Mutex<T>) -> MutexGuard<'_, T> {
        m.lock().unwrap_or_else(|p| p.into_inner())
    }

    fn stdio(cmd: &str) -> McpTransportConfig {
        McpTransportConfig::Stdio {
            command: cmd.to_string(),
            args: Vec::new(),
            env: BTreeMap::new(),
            cwd: None,
        }
    }

    fn server(id: &str, name: &str, transport: McpTransportConfig) -> McpServerView {
        McpServerView {
            id: ServerId::new(id),
            name: name.into(),
            mode: McpMode::Shared,
            transport: transport.kind(),
            transport_config: transport,
            enabled: true,
            templates: Arc::from(vec![0u64]),
            state: ServerState::Connected,
            tool_count: 1,
            holders: Arc::from(vec![]),
        }
    }

    struct FakeVm {
        snap: Mutex<Arc<McpSnapshot>>,
        version: AtomicU64,
        calls: Mutex<Vec<String>>,
        saved: Mutex<Vec<McpServerDraft>>,
        removed: Mutex<Vec<ServerId>>,
        save_results: Mutex<VecDeque<Result<(), String>>>,
        probes: Mutex<VecDeque<oneshot::Receiver<Result<ProbeReport, String>>>>,
        templates: Vec<TemplateChoice>,
    }

    impl FakeVm {
        fn new(servers: Vec<McpServerView>) -> Self {
            Self {
                snap: Mutex::new(Arc::new(McpSnapshot {
                    servers: Arc::from(servers),
                })),
                version: AtomicU64::new(1),
                calls: Mutex::new(Vec::new()),
                saved: Mutex::new(Vec::new()),
                removed: Mutex::new(Vec::new()),
                save_results: Mutex::new(VecDeque::new()),
                probes: Mutex::new(VecDeque::new()),
                templates: vec![
                    TemplateChoice {
                        id: 0,
                        label: "Default".into(),
                    },
                    TemplateChoice {
                        id: 3,
                        label: "Reviewer".into(),
                    },
                ],
            }
        }
        fn set_servers(&self, servers: Vec<McpServerView>) {
            *lock(&self.snap) = Arc::new(McpSnapshot {
                servers: Arc::from(servers),
            });
            self.version.fetch_add(1, Ordering::SeqCst);
        }
        fn push_save_result(&self, r: Result<(), String>) {
            lock(&self.save_results).push_back(r);
        }
        /// 排一次可手动兑现的探测回执，返回发送端。
        fn push_probe(&self) -> oneshot::Sender<Result<ProbeReport, String>> {
            let (tx, rx) = oneshot::channel();
            lock(&self.probes).push_back(rx);
            tx
        }
        fn calls(&self) -> Vec<String> {
            lock(&self.calls).clone()
        }
    }

    impl McpVm for FakeVm {
        fn version(&self) -> u64 {
            self.version.load(Ordering::SeqCst)
        }
        fn snapshot(&self) -> Option<Arc<McpSnapshot>> {
            Some(lock(&self.snap).clone())
        }
        fn watch(&self, _: Arc<dyn McpEvents>) -> bool {
            false
        }
        fn take_effects(&self) -> Vec<Effect> {
            vec![]
        }
        fn session_choices(&self) -> Vec<SessionChoice> {
            vec![]
        }
        fn template_choices(&self) -> Vec<TemplateChoice> {
            self.templates.clone()
        }
        fn bind_workspace(&self, _: PathBuf) -> bool {
            true
        }
        fn set_templates(&self, server: ServerId, templates: Vec<u64>) -> bool {
            lock(&self.calls).push(format!("set_templates:{}:{templates:?}", server.0));
            true
        }
        fn set_enabled(&self, server: ServerId, enabled: bool) -> bool {
            lock(&self.calls).push(format!("set_enabled:{}:{enabled}", server.0));
            true
        }
        fn grant(&self, server: ServerId, session: SessionId) -> bool {
            lock(&self.calls).push(format!("grant:{}:{}", server.0, session.0));
            true
        }
        fn revoke(&self, server: ServerId, session: SessionId) -> bool {
            lock(&self.calls).push(format!("revoke:{}:{}", server.0, session.0));
            true
        }
        fn reconnect(&self, server: ServerId) -> bool {
            lock(&self.calls).push(format!("reconnect:{}", server.0));
            true
        }
        fn save_server(&self, draft: McpServerDraft) -> PortFuture<Result<(), String>> {
            lock(&self.calls).push(format!("save_server:{}", draft.id.0));
            lock(&self.saved).push(draft);
            let result = lock(&self.save_results).pop_front().unwrap_or(Ok(()));
            Box::pin(async move { result })
        }
        fn remove_server(&self, server: ServerId) -> PortFuture<Result<(), String>> {
            lock(&self.calls).push(format!("remove_server:{}", server.0));
            lock(&self.removed).push(server);
            Box::pin(async { Ok(()) })
        }
        fn probe_transport(
            &self,
            _transport: McpTransportConfig,
        ) -> PortFuture<Result<ProbeReport, String>> {
            lock(&self.calls).push("probe_transport".to_string());
            let rx = lock(&self.probes).pop_front();
            match rx {
                Some(rx) => Box::pin(async move {
                    rx.await
                        .unwrap_or_else(|_| Err("probe channel closed".into()))
                }),
                None => Box::pin(async { Ok(ProbeReport { tool_count: 1 }) }),
            }
        }
    }

    fn open_view(
        cx: &mut TestAppContext,
        vm: Arc<FakeVm>,
    ) -> (AnyWindowHandle, Entity<McpSettingsView>) {
        cx.update(gpui::gpui_kit::init);
        let vm_dyn: Arc<dyn McpVm> = vm;
        cx.update(|cx| {
            gpui::gpui_kit::open_window(
                WindowOptions {
                    window_bounds: Some(WindowBounds::Windowed(Bounds {
                        origin: Point::default(),
                        size: size(px(800.), px(600.)),
                    })),
                    ..Default::default()
                },
                cx,
                |_window, cx| cx.new(|cx| McpSettingsView::new(cx, vm_dyn.clone())),
            )
            .expect("open settings window")
        })
    }

    fn render_texts(handle: AnyWindowHandle, cx: &mut TestAppContext) -> Vec<String> {
        cx.update_window(handle, |_, window, cx| {
            window.render_frame(cx);
            gpui::gpui_kit::base::test_support::texts(window)
                .iter()
                .map(|t| t.text().to_string())
                .collect()
        })
        .expect("update window")
    }

    fn error_of(view: &Entity<McpSettingsView>, cx: &mut TestAppContext) -> Option<String> {
        cx.update(|cx| view.read(cx).error().map(str::to_string))
    }

    #[gpui::gpui_kit::test]
    fn renders_server_list_and_reflects_snapshot_update(cx: &mut TestAppContext) {
        let vm = Arc::new(FakeVm::new(vec![
            server("alpha", "Alpha", stdio("cmd-a")),
            server(
                "beta",
                "Beta",
                McpTransportConfig::StreamableHttp {
                    url: "http://x/mcp".into(),
                    headers: BTreeMap::new(),
                },
            ),
        ]));
        let (handle, _view) = open_view(cx, vm.clone());
        let texts = render_texts(handle, cx);
        assert!(
            texts
                .iter()
                .any(|t| t.contains("alpha") && t.contains("Alpha")),
            "{texts:?}"
        );
        assert!(texts.iter().any(|t| t.contains("beta")), "{texts:?}");
        assert!(texts.iter().any(|t| t.contains("connected")), "{texts:?}");

        // 快照更新 + 轮询跑一拍 → 列表刷新
        vm.set_servers(vec![server("alpha2", "Alpha2", stdio("cmd-a"))]);
        cx.executor().advance_clock(Duration::from_millis(1100));
        cx.run_until_parked();
        let texts = render_texts(handle, cx);
        assert!(
            texts.iter().any(|t| t.contains("Alpha2")),
            "轮询后列表刷新: {texts:?}"
        );
        assert!(
            !texts.iter().any(|t| t.contains("Beta")),
            "旧行消失: {texts:?}"
        );
    }

    #[gpui::gpui_kit::test]
    fn form_fields_follow_transport_selection_and_parse_kv(cx: &mut TestAppContext) {
        let vm = Arc::new(FakeVm::new(vec![]));
        let (handle, view) = open_view(cx, vm.clone());
        cx.update_window(handle, |_, _w, cx| {
            view.update(cx, |v, cx| v.start_create(cx));
        })
        .unwrap();
        let texts = render_texts(handle, cx);
        assert!(texts.iter().any(|t| t == "command"), "{texts:?}");
        assert!(
            texts.iter().any(|t| t == "env (KEY=VALUE per line)"),
            "{texts:?}"
        );
        assert!(
            !texts.iter().any(|t| t == "url"),
            "stdio 不显示 http 字段: {texts:?}"
        );

        cx.update_window(handle, |_, _w, cx| {
            view.update(cx, |v, cx| {
                v.set_transport(McpTransportKind::StreamableHttp, cx)
            });
        })
        .unwrap();
        let texts = render_texts(handle, cx);
        assert!(texts.iter().any(|t| t == "url"), "{texts:?}");
        assert!(
            texts.iter().any(|t| t == "headers (KEY=VALUE per line)"),
            "{texts:?}"
        );
        assert!(
            !texts.iter().any(|t| t == "command"),
            "http 不显示 stdio 字段: {texts:?}"
        );

        cx.update_window(handle, |_, _w, cx| {
            view.update(cx, |v, cx| {
                v.set_transport(McpTransportKind::BlenderLab, cx)
            });
        })
        .unwrap();
        let texts = render_texts(handle, cx);
        assert!(texts.iter().any(|t| t == "host"), "{texts:?}");
        assert!(texts.iter().any(|t| t == "port"), "{texts:?}");
        assert!(texts.iter().any(|t| t == "connect_timeout_s"), "{texts:?}");

        // 非法 KEY=VALUE 行 → 行内错误，且不调 save_server
        cx.update_window(handle, |_, window, cx| {
            view.update(cx, |v, cx| {
                v.set_transport(McpTransportKind::StreamableHttp, cx);
                v.set_field(Field::Id, "srv", window, cx);
                v.set_field(Field::Name, "Srv", window, cx);
                v.set_field(Field::Url, "http://x/mcp", window, cx);
                v.set_field(Field::Headers, "no-equals-sign", window, cx);
                v.submit(cx);
            });
        })
        .unwrap();
        cx.run_until_parked();
        let err = error_of(&view, cx).unwrap_or_default();
        assert!(err.contains("expected KEY=VALUE"), "{err}");
        assert!(lock(&vm.saved).is_empty(), "预检失败不调 save_server");
    }

    #[gpui::gpui_kit::test]
    fn prechecks_reject_before_any_save_and_service_error_renders_inline(cx: &mut TestAppContext) {
        let vm = Arc::new(FakeVm::new(vec![server("taken", "Taken", stdio("cmd"))]));
        let (handle, view) = open_view(cx, vm.clone());
        cx.update_window(handle, |_, _w, cx| {
            view.update(cx, |v, cx| v.start_create(cx));
        })
        .unwrap();

        let submit_new = |cx: &mut TestAppContext, id: &str, name: &str, cmd: &str| {
            cx.update_window(handle, |_, window, cx| {
                view.update(cx, |v, cx| {
                    v.set_field(Field::Id, id, window, cx);
                    v.set_field(Field::Name, name, window, cx);
                    v.set_field(Field::Command, cmd, window, cx);
                    v.submit(cx);
                });
            })
            .unwrap();
            cx.run_until_parked();
        };

        submit_new(cx, "Bad__Id", "Srv", "run");
        assert!(
            error_of(&view, cx)
                .unwrap_or_default()
                .contains("invalid server id")
        );
        submit_new(cx, "taken", "Srv", "run");
        assert!(
            error_of(&view, cx)
                .unwrap_or_default()
                .contains("duplicate server id")
        );
        submit_new(cx, "fresh", "   ", "run");
        assert!(
            error_of(&view, cx)
                .unwrap_or_default()
                .contains("empty server name")
        );
        submit_new(cx, "fresh", "Fresh", "");
        assert!(
            error_of(&view, cx)
                .unwrap_or_default()
                .contains("empty stdio command")
        );
        assert!(lock(&vm.saved).is_empty(), "预检拒绝不得发出 save_server");

        // 服务回执 Err 进同一个行内槽并渲染
        vm.push_save_result(Err("disk full".into()));
        submit_new(cx, "fresh", "Fresh", "run");
        assert_eq!(error_of(&view, cx).as_deref(), Some("disk full"));
        let texts = render_texts(handle, cx);
        assert!(
            texts.iter().any(|t| t == "disk full"),
            "服务错误应与表单同屏: {texts:?}"
        );
        assert_eq!(lock(&vm.saved).len(), 1, "只有一次真正发往服务");
    }

    #[gpui::gpui_kit::test]
    fn template_ticking_forwards_set_templates(cx: &mut TestAppContext) {
        let vm = Arc::new(FakeVm::new(vec![server("srv", "Srv", stdio("cmd"))]));
        let (handle, view) = open_view(cx, vm.clone());
        cx.update_window(handle, |_, _w, cx| {
            view.update(cx, |v, cx| v.start_edit(&ServerId::new("srv"), cx));
        })
        .unwrap();
        cx.update_window(handle, |_, _w, cx| {
            view.update(cx, |v, cx| v.toggle_template(3, cx));
        })
        .unwrap();
        let calls = vm.calls();
        assert!(
            calls
                .iter()
                .any(|c| c.starts_with("set_templates:srv:") && c.contains('3')),
            "{calls:?}"
        );
        let templates = cx.update(|cx| {
            view.read(cx)
                .form()
                .map(|f| f.templates.clone())
                .unwrap_or_default()
        });
        assert_eq!(templates, vec![0, 3]);
    }

    #[gpui::gpui_kit::test]
    fn add_and_delete_flows_with_two_step_confirm(cx: &mut TestAppContext) {
        let vm = Arc::new(FakeVm::new(vec![server("srv", "Srv", stdio("cmd"))]));
        let (handle, view) = open_view(cx, vm.clone());

        // 新建（id 可填 + 一条命令落全草稿）
        cx.update_window(handle, |_, _w, cx| {
            view.update(cx, |v, cx| v.start_create(cx));
        })
        .unwrap();
        cx.update_window(handle, |_, window, cx| {
            view.update(cx, |v, cx| {
                v.set_field(Field::Id, "fresh", window, cx);
                v.set_field(Field::Name, "Fresh", window, cx);
                v.set_field(Field::Command, "run-me", window, cx);
                v.set_field(Field::Args, "--stdio\n\n--x", window, cx);
                v.set_field(Field::Env, "K=V", window, cx);
                v.toggle_template(0, cx);
                v.submit(cx);
            });
        })
        .unwrap();
        cx.run_until_parked();
        let saved = lock(&vm.saved).clone();
        assert_eq!(saved.len(), 1);
        assert_eq!(saved[0].id, ServerId::new("fresh"));
        assert_eq!(saved[0].name, "Fresh");
        assert_eq!(
            saved[0].transport,
            McpTransportConfig::Stdio {
                command: "run-me".into(),
                args: vec!["--stdio".into(), "--x".into()],
                env: BTreeMap::from([("K".to_string(), "V".to_string())]),
                cwd: None,
            }
        );
        assert_eq!(saved[0].templates, vec![0]);
        // 保存成功后表单转编辑态（id 只读）
        let editing = cx.update(|cx| view.read(cx).form().and_then(|f| f.editing.clone()));
        assert_eq!(editing, Some(ServerId::new("fresh")));
        let texts = render_texts(handle, cx);
        assert!(
            texts.iter().any(|t| t == "id: fresh"),
            "编辑态 id 只读展示: {texts:?}"
        );

        // 删除：首点只进确认，不调服务
        cx.update_window(handle, |_, _w, cx| {
            view.update(cx, |v, cx| v.request_delete(&ServerId::new("srv"), cx));
        })
        .unwrap();
        cx.run_until_parked();
        assert!(lock(&vm.removed).is_empty(), "首点只进二段确认");
        assert_eq!(
            cx.update(|cx| view.read(cx).pending_delete().cloned()),
            Some(ServerId::new("srv"))
        );
        let texts = render_texts(handle, cx);
        assert!(
            texts.iter().any(|t| t == "confirm delete"),
            "确认态可见: {texts:?}"
        );

        // cancel 不发请求
        cx.update_window(handle, |_, _w, cx| {
            view.update(cx, |v, cx| v.cancel_delete(cx));
        })
        .unwrap();
        cx.run_until_parked();
        assert!(lock(&vm.removed).is_empty(), "取消不发 remove_server");

        // 两段确认后才真删
        cx.update_window(handle, |_, _w, cx| {
            view.update(cx, |v, cx| v.request_delete(&ServerId::new("srv"), cx));
        })
        .unwrap();
        cx.update_window(handle, |_, _w, cx| {
            view.update(cx, |v, cx| v.request_delete(&ServerId::new("srv"), cx));
        })
        .unwrap();
        cx.run_until_parked();
        assert_eq!(lock(&vm.removed).clone(), vec![ServerId::new("srv")]);
    }

    #[gpui::gpui_kit::test]
    fn connect_check_renders_report_and_drops_stale_reply(cx: &mut TestAppContext) {
        let vm = Arc::new(FakeVm::new(vec![]));
        let (handle, view) = open_view(cx, vm.clone());
        cx.update_window(handle, |_, _w, cx| {
            view.update(cx, |v, cx| v.start_create(cx));
        })
        .unwrap();
        cx.update_window(handle, |_, window, cx| {
            view.update(cx, |v, cx| {
                v.set_field(Field::Id, "srv", window, cx);
                v.set_field(Field::Name, "Srv", window, cx);
                v.set_field(Field::Command, "run-me", window, cx);
            });
        })
        .unwrap();

        let tx1 = vm.push_probe();
        let tx2 = vm.push_probe();
        cx.update_window(handle, |_, _w, cx| {
            view.update(cx, |v, cx| v.connect_check(cx));
        })
        .unwrap();
        cx.update_window(handle, |_, _w, cx| {
            view.update(cx, |v, cx| v.connect_check(cx));
        })
        .unwrap();
        cx.run_until_parked();
        assert!(cx.update(|cx| view.read(cx).probe_in_flight()));
        let texts = render_texts(handle, cx);
        assert!(texts.iter().any(|t| t == "checking…"), "{texts:?}");

        // 旧探测先回：按序号丢弃
        tx1.send(Ok(ProbeReport { tool_count: 77 })).ok();
        cx.run_until_parked();
        assert_eq!(
            cx.update(|cx| view.read(cx).probe_result().map(str::to_string)),
            None,
            "过期回执丢弃"
        );
        assert!(
            cx.update(|cx| view.read(cx).probe_in_flight()),
            "仍在等最新探测"
        );

        // 最新探测回执落地
        tx2.send(Ok(ProbeReport { tool_count: 3 })).ok();
        cx.run_until_parked();
        assert_eq!(
            cx.update(|cx| view.read(cx).probe_result().map(str::to_string))
                .as_deref(),
            Some("connected · 3 tools")
        );
        let texts = render_texts(handle, cx);
        assert!(
            texts.iter().any(|t| t == "connected · 3 tools"),
            "{texts:?}"
        );

        // 探测失败 → 显示失败原因，清掉旧成功回执
        let tx3 = vm.push_probe();
        cx.update_window(handle, |_, _w, cx| {
            view.update(cx, |v, cx| v.connect_check(cx));
        })
        .unwrap();
        cx.run_until_parked();
        tx3.send(Err("connection refused".into())).ok();
        cx.run_until_parked();
        assert_eq!(
            cx.update(|cx| view.read(cx).probe_result().map(str::to_string)),
            None
        );
        assert!(
            error_of(&view, cx)
                .unwrap_or_default()
                .contains("connection refused")
        );
    }
}
