//! 右槽 MCP 面板（change add-mcp-subsystem design D9）：**以服务器为中心**。
//!
//! 面板只读 `McpVm` 快照 + 转发命令（`set_templates` / `grant` / `revoke` /
//! `reconnect`）；无本地业务规则。

use std::sync::Arc;

use gpui::gpui_kit::base::{TestSupportExt, TestTextExt};
use gpui::gpui_kit::component::ActiveTheme;
use gpui::gpui_kit::component::dock::{BasePanel, Panel, PanelEvent};
use gpui::gpui_kit::component::menu::{ContextMenuExt, PopupMenuItem};
use gpui::gpui_kit::{
    AnyElement, App, Context, EventEmitter, FocusHandle, Focusable, InteractiveElement,
    IntoElement, ParentElement, Render, StatefulInteractiveElement, Styled, Window, div, px,
};

use app_core::contract::host_ui::HostUiPort;
use app_core::contract::mcp::{McpServerView, McpSnapshot, McpVm, ServerId};
use app_core::vocab::{SessionId, Slot};

/// 右槽 MCP 面板实体。
pub struct McpPanel {
    vm: Arc<dyn McpVm>,
    #[allow(dead_code)]
    ui: Arc<dyn HostUiPort>,
    focus: FocusHandle,
    pub last_generation: Option<u64>,
    pub view_pulls: usize,
}

impl McpPanel {
    pub fn new(vm: Arc<dyn McpVm>, ui: Arc<dyn HostUiPort>, cx: &mut Context<Self>) -> Self {
        Self {
            vm,
            ui,
            focus: cx.focus_handle(),
            last_generation: None,
            view_pulls: 0,
        }
    }

    fn snapshot(&self) -> Option<Arc<McpSnapshot>> {
        self.vm.snapshot()
    }

    fn sync_generation(&mut self) {
        let Some(snapshot) = self.snapshot() else {
            return;
        };
        let v = self.vm.version();
        if self.last_generation == Some(v) {
            return;
        }
        self.last_generation = Some(v);
        self.view_pulls += 1;
        let _ = snapshot;
    }

    /// 数据变化入口（宿主 notify 转发）：槽关闭则跳过同步工作。
    pub fn on_data_changed(&mut self, cx: &mut Context<Self>) {
        let mut unit = ();
        let mut call = app_core::contract::host_ui::ViewCall::new(&mut unit, &mut **cx);
        if !self.ui.is_slot_open_in(Slot::Right, &mut call) {
            return;
        }
        self.sync_generation();
        cx.notify();
    }

    /// 测试/面板动作缝：切换某服务器的一个模板勾选。
    pub fn toggle_template(&mut self, server: &ServerId, template: u64, cx: &mut Context<Self>) {
        let current: Vec<u64> = self
            .snapshot()
            .and_then(|s| {
                s.servers
                    .iter()
                    .find(|x| &x.id == server)
                    .map(|x| x.templates.to_vec())
            })
            .unwrap_or_default();
        let mut next = current.clone();
        if let Some(pos) = next.iter().position(|t| *t == template) {
            next.remove(pos);
        } else {
            next.push(template);
            next.sort_unstable();
        }
        self.vm.set_templates(server.clone(), next);
        cx.notify();
    }

    pub fn grant(&mut self, server: &ServerId, session: SessionId, cx: &mut Context<Self>) {
        self.vm.grant(server.clone(), session);
        cx.notify();
    }

    pub fn revoke(&mut self, server: &ServerId, session: SessionId, cx: &mut Context<Self>) {
        self.vm.revoke(server.clone(), session);
        cx.notify();
    }

    pub fn reconnect(&mut self, server: &ServerId, cx: &mut Context<Self>) {
        self.vm.reconnect(server.clone());
        cx.notify();
    }
}

impl BasePanel for McpPanel {
    fn panel_name(&self) -> &'static str {
        "mcp-view"
    }
    fn closable(&self, _: &App) -> bool {
        false
    }
    fn zoomable(&self, _: &App) -> bool {
        false
    }
}

impl Panel for McpPanel {
    fn title(&mut self, _window: &mut Window, _cx: &mut Context<Self>) -> impl IntoElement {
        div().text_sm().child("MCP").test_text("MCP")
    }
    fn title_bar(&self, _: &App) -> bool {
        false
    }
    fn inner_padding(&self, _: &App) -> bool {
        false
    }
}

impl EventEmitter<PanelEvent> for McpPanel {}

impl Focusable for McpPanel {
    fn focus_handle(&self, _: &App) -> FocusHandle {
        self.focus.clone()
    }
}

impl Render for McpPanel {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        self.sync_generation();
        let snapshot = self.snapshot().unwrap_or_default();
        let muted = cx.theme().muted_foreground;
        let border = cx.theme().border;
        let templates = self.vm.template_choices();
        let sessions = self.vm.session_choices();

        let body: AnyElement = if snapshot.servers.is_empty() {
            div()
                .id("mcp-empty")
                .test_support()
                .flex_1()
                .w_full()
                .flex()
                .flex_col()
                .items_center()
                .justify_center()
                .gap_1()
                .text_sm()
                .text_color(muted)
                .child("no MCP servers")
                .test_text("no MCP servers")
                .into_any_element()
        } else {
            let rows: Vec<AnyElement> = snapshot
                .servers
                .iter()
                .map(|server| server_row(server, &templates, &sessions, &self.vm, muted, border))
                .collect();
            div()
                .id("mcp-list")
                .test_support()
                .flex_1()
                .min_h(px(0.))
                .w_full()
                .flex()
                .flex_col()
                .overflow_y_scroll()
                .children(rows)
                .into_any_element()
        };

        div()
            .id("mcp-root")
            .test_support()
            .size_full()
            .flex()
            .flex_col()
            .child(
                div()
                    .id("mcp-header")
                    .test_support()
                    .flex()
                    .items_center()
                    .justify_between()
                    .px_3()
                    .py_2()
                    .border_b_1()
                    .border_color(border)
                    .child(
                        div()
                            .text_sm()
                            .child("MCP Servers")
                            .test_text("MCP Servers"),
                    )
                    .child(
                        div()
                            .text_xs()
                            .text_color(muted)
                            .child(format!("{}", snapshot.servers.len()))
                            .test_text(format!("{}", snapshot.servers.len())),
                    ),
            )
            .child(body)
    }
}

fn server_row(
    server: &McpServerView,
    templates: &[app_core::contract::mcp::TemplateChoice],
    sessions: &[app_core::contract::mcp::SessionChoice],
    vm: &Arc<dyn McpVm>,
    muted: gpui::gpui_kit::Hsla,
    border: gpui::gpui_kit::Hsla,
) -> AnyElement {
    let server_id = server.id.clone();
    let template_names: Vec<String> = templates
        .iter()
        .map(|t| {
            let mark = if server.templates.contains(&t.id) {
                "x"
            } else {
                " "
            };
            format!("[{mark}] {}", t.label)
        })
        .collect();
    let holders: Vec<String> = server
        .holders
        .iter()
        .map(|h| format!("session #{}", h.0))
        .collect();
    let holder_text = if holders.is_empty() {
        "no lease".to_string()
    } else {
        format!("holder: {}", holders.join(", "))
    };
    let summary = format!(
        "{} · {} · {} tools · {} · {}",
        server.name,
        server.state.label(),
        server.tool_count,
        server.mode.as_str(),
        holder_text
    );

    // 菜单动作快照（'static 闭包）
    let templates_owned: Vec<(u64, String)> =
        templates.iter().map(|t| (t.id, t.label.clone())).collect();
    let sessions_owned: Vec<(SessionId, String)> =
        sessions.iter().map(|s| (s.id, s.label.clone())).collect();
    let current_templates = server.templates.to_vec();
    let current_holders = server.holders.to_vec();
    let vm_menu = vm.clone();
    let server_for_menu = server_id.clone();

    div()
        .id(format!("mcp-server-{}", server.id.0))
        .test_support()
        .w_full()
        .px_3()
        .py_2()
        .border_b_1()
        .border_color(border)
        .flex()
        .flex_col()
        .gap_1()
        .context_menu(move |mut menu, _window, _cx| {
            for (tid, label) in &templates_owned {
                let vm = vm_menu.clone();
                let server = server_for_menu.clone();
                let mut next = current_templates.clone();
                if let Some(pos) = next.iter().position(|t| t == tid) {
                    next.remove(pos);
                } else {
                    next.push(*tid);
                    next.sort_unstable();
                }
                let mark = if current_templates.contains(tid) {
                    "✓"
                } else {
                    " "
                };
                menu = menu.item(
                    PopupMenuItem::new(format!("{mark} Template: {label}")).on_click(
                        move |_event, _window, _cx| {
                            vm.set_templates(server.clone(), next.clone());
                        },
                    ),
                );
            }
            for (sid, label) in &sessions_owned {
                let vm = vm_menu.clone();
                let server = server_for_menu.clone();
                let sid = *sid;
                let holds = current_holders.contains(&sid);
                let item_label = if holds {
                    format!("Revoke lease: {label}")
                } else {
                    format!("Grant lease: {label}")
                };
                menu = menu.item(PopupMenuItem::new(item_label).on_click(
                    move |_event, _window, _cx| {
                        if holds {
                            vm.revoke(server.clone(), sid);
                        } else {
                            vm.grant(server.clone(), sid);
                        }
                    },
                ));
            }
            let vm = vm_menu.clone();
            let server = server_for_menu.clone();
            menu.item(
                PopupMenuItem::new("Reconnect").on_click(move |_event, _window, _cx| {
                    vm.reconnect(server.clone());
                }),
            )
        })
        .child(
            div()
                .id(format!("mcp-server-name-{}", server.id.0))
                .test_support()
                .text_sm()
                .child(server.name.clone())
                .test_text(server.name.clone()),
        )
        .child(
            div()
                .id(format!("mcp-server-summary-{}", server.id.0))
                .test_support()
                .text_xs()
                .text_color(muted)
                .child(summary.clone())
                .test_text(summary),
        )
        .child(
            div()
                .id(format!("mcp-server-templates-{}", server.id.0))
                .test_support()
                .text_xs()
                .text_color(muted)
                .child(if template_names.is_empty() {
                    "no templates".to_string()
                } else {
                    template_names.join("  ")
                })
                .test_text(if template_names.is_empty() {
                    "no templates".to_string()
                } else {
                    template_names.join("  ")
                }),
        )
        .into_any_element()
}

#[cfg(test)]
mod tests {
    use super::*;
    use app_core::contract::mcp::{
        Effect, McpEvents, McpMode, McpServerView, McpSnapshot, McpTransportKind, ServerState,
        SessionChoice, TemplateChoice,
    };
    use gpui::gpui_kit::AppContext;
    use gpui::gpui_kit::test::TestWindowExt;
    use std::sync::Mutex;
    use std::sync::atomic::{AtomicU64, Ordering};

    struct FakeVm {
        snap: Mutex<Arc<McpSnapshot>>,
        version: AtomicU64,
        calls: Mutex<Vec<String>>,
        templates: Vec<TemplateChoice>,
        sessions: Vec<SessionChoice>,
    }

    impl FakeVm {
        fn new() -> Arc<Self> {
            Arc::new(Self {
                snap: Mutex::new(Arc::new(McpSnapshot {
                    servers: Arc::from(vec![McpServerView {
                        id: ServerId::new("blender"),
                        name: "Blender".into(),
                        mode: McpMode::Exclusive,
                        transport: McpTransportKind::BlenderLab,
                        enabled: true,
                        templates: Arc::from(vec![0u64]),
                        state: ServerState::Connected,
                        tool_count: 4,
                        holders: Arc::from(vec![]),
                    }]),
                })),
                version: AtomicU64::new(1),
                calls: Mutex::new(Vec::new()),
                templates: vec![TemplateChoice {
                    id: 0,
                    label: "Default".into(),
                }],
                sessions: vec![SessionChoice {
                    id: SessionId(7),
                    label: "proj/pi-1".into(),
                }],
            })
        }
        fn set_holders(&self, holders: Vec<SessionId>) {
            let mut snap = (**self.snap.lock().expect("snap")).clone();
            let mut s = snap.servers[0].clone();
            s.holders = Arc::from(holders);
            snap.servers = Arc::from(vec![s]);
            *self.snap.lock().expect("snap") = Arc::new(snap);
            self.version.fetch_add(1, Ordering::SeqCst);
        }
        fn calls(&self) -> Vec<String> {
            self.calls.lock().expect("calls").clone()
        }
    }

    impl McpVm for FakeVm {
        fn version(&self) -> u64 {
            self.version.load(Ordering::SeqCst)
        }
        fn snapshot(&self) -> Option<Arc<McpSnapshot>> {
            Some(self.snap.lock().expect("snap").clone())
        }
        fn watch(&self, _: Arc<dyn McpEvents>) -> bool {
            false
        }
        fn take_effects(&self) -> Vec<Effect> {
            vec![]
        }
        fn session_choices(&self) -> Vec<SessionChoice> {
            self.sessions.clone()
        }
        fn template_choices(&self) -> Vec<TemplateChoice> {
            self.templates.clone()
        }
        fn bind_workspace(&self, _: std::path::PathBuf) -> bool {
            true
        }
        fn set_templates(&self, server: ServerId, templates: Vec<u64>) -> bool {
            self.calls
                .lock()
                .expect("calls")
                .push(format!("set_templates:{}:{templates:?}", server.0));
            true
        }
        fn set_enabled(&self, server: ServerId, enabled: bool) -> bool {
            self.calls
                .lock()
                .expect("calls")
                .push(format!("set_enabled:{}:{enabled}", server.0));
            true
        }
        fn grant(&self, server: ServerId, session: SessionId) -> bool {
            self.calls
                .lock()
                .expect("calls")
                .push(format!("grant:{}:{}", server.0, session.0));
            true
        }
        fn revoke(&self, server: ServerId, session: SessionId) -> bool {
            self.calls
                .lock()
                .expect("calls")
                .push(format!("revoke:{}:{}", server.0, session.0));
            true
        }
        fn reconnect(&self, server: ServerId) -> bool {
            self.calls
                .lock()
                .expect("calls")
                .push(format!("reconnect:{}", server.0));
            true
        }
    }

    struct FakeUi;
    impl HostUiPort for FakeUi {
        fn is_slot_open(&self, _slot: Slot) -> bool {
            true
        }
        fn focus_active_center(&self) {}
        fn close_dock(&self, _slot: Slot) {}
    }

    fn open_panel(
        cx: &mut gpui::gpui_kit::TestAppContext,
        vm: Arc<dyn McpVm>,
    ) -> (
        gpui::gpui_kit::AnyWindowHandle,
        gpui::gpui_kit::Entity<McpPanel>,
    ) {
        use gpui::gpui_kit::{Bounds, Point, WindowBounds, WindowOptions, px, size};
        cx.update(gpui::gpui_kit::init);
        let ui: Arc<dyn HostUiPort> = Arc::new(FakeUi);
        cx.update(|cx| {
            gpui::gpui_kit::open_window(
                WindowOptions {
                    window_bounds: Some(WindowBounds::Windowed(Bounds {
                        origin: Point::default(),
                        size: size(px(400.), px(600.)),
                    })),
                    ..Default::default()
                },
                cx,
                |_window, cx| cx.new(|cx| McpPanel::new(vm, ui.clone(), cx)),
            )
            .expect("open panel window")
        })
    }

    fn render_texts(
        handle: gpui::gpui_kit::AnyWindowHandle,
        cx: &mut gpui::gpui_kit::TestAppContext,
    ) -> Vec<String> {
        cx.update_window(handle, |_, window, cx| {
            window.render_frame(cx);
            gpui::gpui_kit::base::test_support::texts(window)
                .iter()
                .map(|t| t.text().to_string())
                .collect()
        })
        .expect("update window")
    }

    /// 面板无头渲染：服务器行出现 + 快照更新后行内容更新。
    #[gpui::gpui_kit::test]
    fn panel_renders_rows_and_updates_live(cx: &mut gpui::gpui_kit::TestAppContext) {
        let vm = FakeVm::new();
        let vm_dyn: Arc<dyn McpVm> = vm.clone();
        let (handle, panel) = open_panel(cx, vm_dyn);
        let texts = render_texts(handle, cx);
        assert!(
            texts.iter().any(|t| t == "Blender"),
            "server row: {texts:?}"
        );
        assert!(
            texts.iter().any(|t| t.contains("no lease")),
            "lease row: {texts:?}"
        );
        assert!(
            texts.iter().any(|t| t.contains("4 tools")),
            "tool count: {texts:?}"
        );

        vm.set_holders(vec![SessionId(7)]);
        cx.update_window(handle, |_, _window, cx| {
            panel.update(cx, |panel, cx| panel.on_data_changed(cx));
        })
        .expect("notify");
        cx.run_until_parked();
        let texts2 = render_texts(handle, cx);
        assert!(
            texts2.iter().any(|t| t.contains("holder: session #7")),
            "live update shows holder: {texts2:?}"
        );
    }

    /// 面板动作转发（toggle_template / grant / revoke / reconnect）。
    #[gpui::gpui_kit::test]
    fn panel_actions_forward_to_vm(cx: &mut gpui::gpui_kit::TestAppContext) {
        let vm = FakeVm::new();
        let vm_dyn: Arc<dyn McpVm> = vm.clone();
        let (handle, panel) = open_panel(cx, vm_dyn);
        cx.update_window(handle, |_, _window, cx| {
            panel.update(cx, |p, cx| {
                p.revoke(&ServerId::new("blender"), SessionId(7), cx);
                p.grant(&ServerId::new("blender"), SessionId(7), cx);
                p.reconnect(&ServerId::new("blender"), cx);
                p.toggle_template(&ServerId::new("blender"), 1, cx);
            });
        })
        .expect("update");
        let calls = vm.calls();
        assert!(calls.contains(&"revoke:blender:7".to_string()), "{calls:?}");
        assert!(calls.contains(&"grant:blender:7".to_string()), "{calls:?}");
        assert!(
            calls.contains(&"reconnect:blender".to_string()),
            "{calls:?}"
        );
        assert!(
            calls
                .iter()
                .any(|c| c.starts_with("set_templates:blender") && c.contains('1')),
            "{calls:?}"
        );
    }

    #[test]
    fn snapshot_row_state_and_live_update() {
        let vm = FakeVm::new();
        let snap = vm.snapshot().expect("snap");
        assert_eq!(snap.servers.len(), 1);
        assert_eq!(snap.servers[0].name, "Blender");
        assert_eq!(snap.servers[0].tool_count, 4);
        assert!(snap.servers[0].holders.is_empty());
        vm.set_holders(vec![SessionId(7)]);
        assert_eq!(vm.version(), 2, "快照代数推进");
        assert_eq!(vm.snapshot().expect("snap").servers[0].holders.len(), 1);
        assert!(vm.grant(ServerId::new("blender"), SessionId(7)));
        assert!(vm.calls().contains(&"grant:blender:7".to_string()));
    }
}
