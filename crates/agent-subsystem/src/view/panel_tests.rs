//! Agent Templates 面板渲染与提交契约（change `add-agent-templates` task 5.1）：
//! Default 只读、表单经宿主窄缝派发（面板零文件写路径）。

use std::sync::{Arc, Mutex, MutexGuard};

use gpui::gpui_kit::test::TestWindowExt;
use gpui::gpui_kit::{
    AnyWindowHandle, AppContext, Bounds, Entity, Point, TestAppContext, WindowBounds,
    WindowOptions, px, size,
};

use super::AgentTemplatesView;
use crate::contract::{TemplateDraft, TemplateId, TemplateKind, TemplateView, TemplatesSnapshot};
use crate::template::default_template;
use app_core::contract::agent::{Effect as AgentEffect, SessionsVm};

fn lock<T>(m: &Mutex<T>) -> MutexGuard<'_, T> {
    m.lock().unwrap_or_else(|p| p.into_inner())
}

#[derive(Default)]
struct FakeHost {
    snapshot: Mutex<Option<TemplatesSnapshot>>,
    saved: Mutex<Vec<TemplateDraft>>,
    deleted: Mutex<Vec<TemplateId>>,
}

impl SessionsVm for FakeHost {
    fn version(&self) -> u64 {
        0
    }
    fn sessions_view(&self) -> Option<Arc<app_core::vocab::SessionView>> {
        None
    }
    fn templates_snapshot(&self) -> Option<TemplatesSnapshot> {
        lock(&self.snapshot).clone()
    }
    fn watch(&self, _subscriber: Arc<dyn app_core::contract::agent::AgentEvents>) -> bool {
        false
    }
    fn take_effects(&self) -> Vec<AgentEffect> {
        Vec::new()
    }
    fn select(&self, _id: app_core::vocab::SessionId) -> bool {
        false
    }
    fn begin_create(&self, _location: app_core::vocab::SessionLocation) -> bool {
        false
    }
    fn bind_workspace(&self, _dir: std::path::PathBuf) -> bool {
        false
    }
    fn save_template(&self, draft: TemplateDraft) -> bool {
        lock(&self.saved).push(draft);
        true
    }
    fn delete_template(&self, id: TemplateId) -> bool {
        lock(&self.deleted).push(id);
        true
    }
    fn close(&self, _id: app_core::vocab::SessionId) -> bool {
        false
    }
    fn close_silent(&self, _id: app_core::vocab::SessionId) -> bool {
        false
    }
    fn quit(&self, _id: app_core::vocab::SessionId) -> bool {
        false
    }
    fn rename_prompt(&self, _id: app_core::vocab::SessionId) -> bool {
        false
    }
    fn ask_idle(&self, _id: app_core::vocab::SessionId) -> bool {
        false
    }
    fn finish_mount(&self, _id: app_core::vocab::SessionId) -> bool {
        false
    }
    fn wants_submit(&self) -> Vec<app_core::vocab::SessionId> {
        Vec::new()
    }
    fn take_successes(&self) -> Vec<crate::contract::CtrlOp> {
        Vec::new()
    }
    fn take_idle_for_close(&self) -> Option<(app_core::vocab::SessionId, Option<bool>)> {
        None
    }
    fn take_pending_select(&self) -> Option<app_core::vocab::SessionId> {
        None
    }
}

fn snapshot_with(custom: Vec<TemplateView>) -> TemplatesSnapshot {
    let mut items = vec![TemplateView::from_template(&default_template(), true)];
    items.extend(custom);
    TemplatesSnapshot {
        templates: items.into(),
    }
}

fn custom(id: u64, name: &str) -> TemplateView {
    let mut t = default_template();
    t.id = TemplateId(id);
    t.name = name.to_string();
    TemplateView::from_template(&t, false)
}

fn open_panel(
    cx: &mut TestAppContext,
) -> (AnyWindowHandle, Entity<AgentTemplatesView>, Arc<FakeHost>) {
    cx.update(gpui::gpui_kit::init);
    let host = Arc::new(FakeHost::default());
    let for_view: Arc<dyn SessionsVm> = host.clone();
    let (handle, view) = cx.update(|cx| {
        gpui::gpui_kit::open_window(
            WindowOptions {
                window_bounds: Some(WindowBounds::Windowed(Bounds {
                    origin: Point::default(),
                    size: size(px(800.), px(400.)),
                })),
                ..Default::default()
            },
            cx,
            |_window, cx| cx.new(|cx| AgentTemplatesView::new(cx, Arc::clone(&for_view))),
        )
        .expect("open panel window")
    });
    cx.run_until_parked();
    (handle, view, host)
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

#[gpui::gpui_kit::test]
fn default_is_rendered_read_only(cx: &mut TestAppContext) {
    let (handle, _view, host) = open_panel(cx);
    *lock(&host.snapshot) = Some(snapshot_with(vec![]));
    let texts = render_texts(handle, cx);
    assert!(
        texts
            .iter()
            .any(|t| t.contains("Default") && t.contains("customization")),
        "Default 列出: {texts:?}"
    );
    assert!(
        texts.iter().any(|t| t == "read-only"),
        "Default 只读标记: {texts:?}"
    );
    assert!(
        !texts.iter().any(|t| t == "edit"),
        "Default 无 edit 动作: {texts:?}"
    );
    assert!(
        !texts.iter().any(|t| t == "delete"),
        "Default 无 delete 动作: {texts:?}"
    );
}

#[gpui::gpui_kit::test]
fn create_edit_delete_dispatch_through_host(cx: &mut TestAppContext) {
    let (handle, view, host) = open_panel(cx);
    *lock(&host.snapshot) = Some(snapshot_with(vec![custom(3, "Reviewer")]));
    render_texts(handle, cx);

    // create
    cx.update_window(handle, |_, _w, cx| {
        view.update(cx, |v, cx| v.start_create(cx));
    })
    .expect("start create");
    render_texts(handle, cx);
    cx.update_window(handle, |_, window, cx| {
        view.update(cx, |v, cx| {
            v.set_inputs("My Template", "line1\nline2", window, cx);
            v.set_kind(TemplateKind::Explorer, cx);
            v.toggle_tool("read", cx);
            v.toggle_tool("ask_user", cx);
            v.toggle_trusted(cx);
            v.submit(cx);
        });
    })
    .expect("submit create");
    let saved = lock(&host.saved).clone();
    assert_eq!(saved.len(), 1, "一次保存 dispatch");
    assert_eq!(saved[0].id, None, "新建无 id");
    assert_eq!(saved[0].name, "My Template");
    assert_eq!(saved[0].kind, TemplateKind::Explorer);
    assert_eq!(saved[0].system_prompt, "line1\nline2");
    assert!(saved[0].tools.read && saved[0].tools.ask_user);
    assert!(saved[0].trusted);

    // edit existing custom (id preserved)
    cx.update_window(handle, |_, _w, cx| {
        view.update(cx, |v, cx| v.start_edit(TemplateId(3), cx));
    })
    .expect("start edit");
    render_texts(handle, cx);
    cx.update_window(handle, |_, window, cx| {
        view.update(cx, |v, cx| {
            v.set_inputs("Reviewer Renamed", "new prompt", window, cx);
            v.submit(cx);
        });
    })
    .expect("submit edit");
    let saved = lock(&host.saved).clone();
    assert_eq!(saved.len(), 2);
    assert_eq!(saved[1].id, Some(TemplateId(3)), "更新保留 id");
    assert_eq!(saved[1].name, "Reviewer Renamed");

    // delete custom; default delete is ignored
    cx.update_window(handle, |_, _w, cx| {
        view.update(cx, |v, cx| {
            v.request_delete(TemplateId(3), cx);
            v.request_delete(TemplateId::DEFAULT, cx);
        });
    })
    .expect("delete");
    assert_eq!(
        lock(&host.deleted).clone(),
        vec![TemplateId(3)],
        "仅自定义可删"
    );
    let _ = (&handle, &host);
}

#[gpui::gpui_kit::test]
fn form_exposes_twelve_tool_switches_and_trust(cx: &mut TestAppContext) {
    let (handle, view, host) = open_panel(cx);
    *lock(&host.snapshot) = Some(snapshot_with(vec![]));
    cx.update_window(handle, |_, _w, cx| {
        view.update(cx, |v, cx| v.start_create(cx));
    })
    .expect("start create");
    let texts = render_texts(handle, cx);
    for name in [
        "read",
        "bash",
        "powershell",
        "edit",
        "write",
        "grep",
        "find",
        "ls",
        "codemode",
        "ask_user",
        "handoff_to_implement",
        "common_missive",
    ] {
        assert!(
            texts.iter().any(|t| *t == format!("{name}=off")),
            "表单须暴露工具开关 {name}: {texts:?}"
        );
    }
    assert!(
        texts.iter().any(|t| t == "trust=off"),
        "信任开关: {texts:?}"
    );
    assert!(
        texts.iter().any(|t| t == "type:customization*"),
        "类型选择: {texts:?}"
    );
    let _ = view;
}

/// change add-codemode-tool-switch 3.2：表单切换 `codemode` 后提交的
/// `TemplateDraft.tools.codemode` 为 true。
#[gpui::gpui_kit::test]
fn codemode_switch_toggles_into_submitted_draft(cx: &mut TestAppContext) {
    let (handle, view, host) = open_panel(cx);
    *lock(&host.snapshot) = Some(snapshot_with(vec![]));
    cx.update_window(handle, |_, _w, cx| {
        view.update(cx, |v, cx| v.start_create(cx));
    })
    .expect("start create");
    // 初始 off
    let texts = render_texts(handle, cx);
    assert!(
        texts.iter().any(|t| t == "codemode=off"),
        "初始应为 off: {texts:?}"
    );
    // 切一次 → on，提交
    cx.update_window(handle, |_, window, cx| {
        view.update(cx, |v, cx| {
            v.toggle_tool("codemode", cx);
            v.set_inputs("With Codemode", "", window, cx);
            v.submit(cx);
        });
    })
    .expect("toggle and submit");
    let texts = render_texts(handle, cx);
    assert!(
        texts.iter().any(|t| t == "codemode=on"),
        "切换后应为 on: {texts:?}"
    );
    let saved = lock(&host.saved).clone();
    assert_eq!(saved.len(), 1, "一次保存 dispatch");
    assert!(saved[0].tools.codemode, "draft 携带 codemode 开关");
    assert!(
        !saved[0].tools.powershell && !saved[0].tools.grep,
        "未触碰的开关保持默认关闭"
    );
    let _ = view;
}
