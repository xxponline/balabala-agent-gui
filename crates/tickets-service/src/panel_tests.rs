//! `TicketsPanel` 渲染契约（task 4.3）：经窄缝 fake host 驱动 —— 活跃票券
//! 列出、`Done` 不出现、空态、发布变更后行更新、dock 关闭时零工作。

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, MutexGuard};

use gpui_kit::test::TestWindowExt;
use gpui_kit::{
    AnyWindowHandle, App, AppContext, Bounds, Entity, Point, TestAppContext, WindowBounds,
    WindowOptions, px, size,
};

use super::{TicketHost, TicketsPanel};
use crate::contract::{Actor, ActorType, Status, TicketInfo, TicketSnapshot};

fn lock<T>(m: &Mutex<T>) -> MutexGuard<'_, T> {
    m.lock().unwrap_or_else(|p| p.into_inner())
}

struct FakeHost {
    open: AtomicBool,
    snapshot: Mutex<Option<TicketSnapshot>>,
    closed: Mutex<usize>,
}

impl FakeHost {
    fn new(open: bool) -> Self {
        Self {
            open: AtomicBool::new(open),
            snapshot: Mutex::new(None),
            closed: Mutex::new(0),
        }
    }

    fn set(&self, snapshot: TicketSnapshot) {
        *lock(&self.snapshot) = Some(snapshot);
    }
}

impl TicketHost for FakeHost {
    fn right_dock_open(&self, _cx: &App) -> bool {
        self.open.load(Ordering::Relaxed)
    }

    fn ticket_view(&self, _cx: &App) -> Option<TicketSnapshot> {
        lock(&self.snapshot).clone()
    }

    fn focus_active_center_panel(&self, _window: &mut gpui_kit::Window, _cx: &mut App) {}

    fn close_right_dock(&self, _window: &mut gpui_kit::Window, _cx: &mut App) {
        *lock(&self.closed) += 1;
    }
}

fn ticket(id: i64, title: &str, status: Status) -> TicketInfo {
    TicketInfo {
        id,
        title: title.into(),
        content: "body".into(),
        from: Actor {
            kind: ActorType::Agent,
            id: "agent-1".into(),
        },
        to: Actor {
            kind: ActorType::User,
            id: "operator".into(),
        },
        status,
        solution: None,
        project: None,
        prev: None,
        created_at: 1,
        updated_at: 1,
    }
}

fn open_panel(
    cx: &mut TestAppContext,
    open: bool,
) -> (AnyWindowHandle, Entity<TicketsPanel>, Arc<FakeHost>) {
    cx.update(gpui_kit::init);
    let host = Arc::new(FakeHost::new(open));
    let for_panel: Arc<dyn TicketHost> = host.clone();
    let (handle, panel) = cx.update(|cx| {
        gpui_kit::open_window(
            WindowOptions {
                window_bounds: Some(WindowBounds::Windowed(Bounds {
                    origin: Point::default(),
                    size: size(px(400.), px(600.)),
                })),
                ..Default::default()
            },
            cx,
            |_window, cx| cx.new(|cx| TicketsPanel::new(Arc::clone(&for_panel), cx)),
        )
        .expect("open panel window")
    });
    (handle, panel, host)
}

fn render_texts(handle: AnyWindowHandle, cx: &mut TestAppContext) -> Vec<String> {
    cx.update_window(handle, |_, window, cx| {
        window.render_frame(cx);
        gpui_kit::base::test_support::texts(window)
            .iter()
            .map(|t| t.text().to_string())
            .collect()
    })
    .expect("update window")
}

/// 4.3: 空态渲染（无票券）。
#[gpui_kit::test]
fn empty_workspace_shows_empty_state(cx: &mut TestAppContext) {
    let (handle, _panel, _host) = open_panel(cx, true);
    let texts = render_texts(handle, cx);
    assert!(
        texts.iter().any(|t| t == "no active tickets"),
        "empty state visible: {texts:?}"
    );
    assert!(texts.iter().any(|t| t == "0"), "count row: {texts:?}");
}

/// 4.3: 活跃票券逐行列出（标题/发送方→接收方/状态），`Done` 不在视图。
#[gpui_kit::test]
fn active_tickets_are_listed_and_done_is_absent(cx: &mut TestAppContext) {
    let (handle, panel, host) = open_panel(cx, true);
    host.set(TicketSnapshot {
        tickets: vec![
            ticket(1, "new work", Status::New),
            ticket(2, "claimed work", Status::Processing),
        ],
        finished: vec![ticket(9, "already done", Status::Done)],
        generation: 1,
    });
    cx.update_window(handle, |_, _window, cx| {
        panel.update(cx, |panel, cx| panel.on_data_changed(cx));
    })
    .expect("notify");
    cx.run_until_parked();
    let texts = render_texts(handle, cx);
    for expect in [
        "new work",
        "claimed work",
        "new",
        "processing",
        "agent-1 → operator",
    ] {
        assert!(
            texts.iter().any(|t| t.contains(expect)),
            "row content {expect:?} present: {texts:?}"
        );
    }
    assert!(
        !texts.iter().any(|t| t.contains("already done")),
        "finished tickets hidden by default: {texts:?}"
    );
    assert!(
        !texts.iter().any(|t| t == "Done" || t == "PhaseDone"),
        "finished statuses hidden by default: {texts:?}"
    );
    // spec: no filtering controls.
    assert!(
        !texts.iter().any(|t| t.to_lowercase().contains("filter")),
        "no filter controls: {texts:?}"
    );
}

/// 4.3: 发布变更（新代数）→ 行内容更新，无需重启。
#[gpui_kit::test]
fn rows_update_after_a_published_change(cx: &mut TestAppContext) {
    let (handle, panel, host) = open_panel(cx, true);
    host.set(TicketSnapshot {
        tickets: vec![ticket(1, "before", Status::New)],
        finished: Vec::new(),
        generation: 1,
    });
    let _ = render_texts(handle, cx);
    assert!(
        render_texts(handle, cx).iter().any(|t| t == "before"),
        "first row visible"
    );

    host.set(TicketSnapshot {
        tickets: vec![
            ticket(1, "before", Status::Processing),
            ticket(2, "after", Status::New),
        ],
        finished: Vec::new(),
        generation: 2,
    });
    cx.update_window(handle, |_, _window, cx| {
        panel.update(cx, |panel, cx| panel.on_data_changed(cx));
    })
    .expect("notify");
    cx.run_until_parked();
    let texts = render_texts(handle, cx);
    assert!(texts.iter().any(|t| t == "after"), "new row: {texts:?}");
    assert!(
        texts.iter().any(|t| t.contains("processing")),
        "status refreshed: {texts:?}"
    );
}

/// 4.3: dock 关闭 = 面板未渲染 → 数据通知零同步工作（重开时惰性补）。
#[gpui_kit::test]
fn closed_dock_skips_sync_work(cx: &mut TestAppContext) {
    let (handle, panel, host) = open_panel(cx, false);
    host.set(TicketSnapshot {
        tickets: vec![ticket(1, "hidden", Status::New)],
        finished: Vec::new(),
        generation: 1,
    });
    cx.update_window(handle, |_, _window, cx| {
        panel.update(cx, |panel, cx| panel.on_data_changed(cx));
    })
    .expect("notify");
    cx.run_until_parked();
    let pulls = cx.update(|cx| panel.read(cx).view_pulls);
    assert_eq!(pulls, 0, "dock 关闭时不做同步工作");

    // 重开 dock 后渲染路径补同步。
    host.open.store(true, Ordering::Relaxed);
    let texts = render_texts(handle, cx);
    assert!(texts.iter().any(|t| t == "hidden"), "{texts:?}");
    let pulls = cx.update(|cx| panel.read(cx).view_pulls);
    assert_eq!(pulls, 1, "重开后补一次同步");
}

/// 8.x: "显示已完成"切换 → 历史面（PhaseDone/Done）出现/消失。
#[gpui_kit::test]
fn toggle_reveals_finished_tickets(cx: &mut TestAppContext) {
    let (handle, panel, host) = open_panel(cx, true);
    host.set(TicketSnapshot {
        tickets: vec![ticket(1, "active work", Status::New)],
        finished: vec![
            ticket(2, "phase done work", Status::PhaseDone),
            ticket(3, "closed work", Status::Done),
        ],
        generation: 1,
    });
    let texts = render_texts(handle, cx);
    assert!(texts.iter().any(|t| t == "active work"), "{texts:?}");
    assert!(
        !texts.iter().any(|t| t == "closed work"),
        "history hidden while the toggle is off: {texts:?}"
    );
    assert!(
        texts.iter().any(|t| t == "显示已完成"),
        "toggle control visible: {texts:?}"
    );

    cx.update_window(handle, |_, _window, cx| {
        panel.update(cx, |panel, cx| panel.toggle_finished(cx));
    })
    .expect("toggle on");
    cx.run_until_parked();
    let texts = render_texts(handle, cx);
    for expect in [
        "已完成 (2)",
        "phase done work",
        "closed work",
        "PhaseDone",
        "Done",
        "隐藏已完成",
    ] {
        assert!(
            texts.iter().any(|t| t.contains(expect)),
            "history row {expect:?} visible after toggle: {texts:?}"
        );
    }

    cx.update_window(handle, |_, _window, cx| {
        panel.update(cx, |panel, cx| panel.toggle_finished(cx));
    })
    .expect("toggle off");
    cx.run_until_parked();
    let texts = render_texts(handle, cx);
    assert!(
        !texts.iter().any(|t| t == "closed work"),
        "history hidden again: {texts:?}"
    );
}

/// 8.x: 只显示历史面时（无活跃票券）不显示空态。
#[gpui_kit::test]
fn finished_only_view_skips_the_empty_state(cx: &mut TestAppContext) {
    let (handle, panel, host) = open_panel(cx, true);
    host.set(TicketSnapshot {
        tickets: Vec::new(),
        finished: vec![ticket(7, "old work", Status::Done)],
        generation: 1,
    });
    cx.update_window(handle, |_, _window, cx| {
        panel.update(cx, |panel, cx| panel.toggle_finished(cx));
    })
    .expect("toggle");
    cx.run_until_parked();
    let texts = render_texts(handle, cx);
    assert!(texts.iter().any(|t| t == "old work"), "{texts:?}");
    assert!(
        !texts.iter().any(|t| t == "no active tickets"),
        "empty state not shown while history rows exist: {texts:?}"
    );
}
