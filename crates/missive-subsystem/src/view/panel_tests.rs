//! `MissivesPanel` 渲染契约（task 4.3）：经窄缝 fake host 驱动 —— 活跃书信
//! 列出、`Done` 不出现、空态、发布变更后行更新、dock 关闭时零工作。

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, MutexGuard};

use gpui::gpui_kit::test::TestWindowExt;
use gpui::gpui_kit::{
    AnyWindowHandle, AppContext, Bounds, Entity, Point, TestAppContext, WindowBounds,
    WindowOptions, px, size,
};

use super::MissivesPanel;
use crate::contract::{
    Actor, ActorType, MissiveInfo, MissiveSnapshot, MissiveType, Status, missive_actions,
};

fn lock<T>(m: &Mutex<T>) -> MutexGuard<'_, T> {
    m.lock().unwrap_or_else(|p| p.into_inner())
}

struct FakeHost {
    open: AtomicBool,
    snapshot: Mutex<Option<MissiveSnapshot>>,
    closed: Mutex<usize>,
    /// 点行记录（add-missive-chain-detail task 4.1：open 意图序）。
    opens: Mutex<Vec<i64>>,
    /// 转发请求记录（change `iterate-handoff-forward-dialog` D5：只发
    /// `missive_id`，弹框/选择/投递全在书信域）。
    forwards: Mutex<Vec<i64>>,
    /// 完成请求记录（change add-common-missive 2.3：只发 `missive_id`）。
    completes: Mutex<Vec<i64>>,
}

impl FakeHost {
    fn new(open: bool) -> Self {
        Self {
            open: AtomicBool::new(open),
            snapshot: Mutex::new(None),
            closed: Mutex::new(0),
            opens: Mutex::new(Vec::new()),
            forwards: Mutex::new(Vec::new()),
            completes: Mutex::new(Vec::new()),
        }
    }

    fn set(&self, snapshot: MissiveSnapshot) {
        *lock(&self.snapshot) = Some(snapshot);
    }

    /// 收到的转发请求（missive_id 序列）。
    fn forwards(&self) -> Vec<i64> {
        lock(&self.forwards).clone()
    }

    /// 收到的完成请求（missive_id 序列）。
    fn completes(&self) -> Vec<i64> {
        lock(&self.completes).clone()
    }
}

impl app_core::contract::host_ui::HostUiPort for FakeHost {
    fn is_slot_open(&self, slot: app_core::vocab::Slot) -> bool {
        matches!(slot, app_core::vocab::Slot::Right) && self.open.load(Ordering::Relaxed)
    }
    fn focus_active_center(&self) {}
    fn close_dock(&self, _slot: app_core::vocab::Slot) {}
    fn close_dock_in(
        &self,
        _slot: app_core::vocab::Slot,
        _call: &mut app_core::contract::host_ui::ViewCall<'_>,
    ) {
        *lock(&self.closed) += 1;
    }
}

impl app_core::contract::tabs::TabsPort for FakeHost {
    fn open_tab(&self, _kind: app_core::vocab::PanelKind, _key: String) -> bool {
        false
    }
    fn open_object(&self, _obj: app_core::vocab::OpenObject) -> bool {
        false
    }
    fn close_tab(&self, _key: &app_core::vocab::PanelKey) -> bool {
        false
    }
}

impl app_core::contract::missive::MissiveVm for FakeHost {
    fn version(&self) -> u64 {
        0
    }
    fn view(&self) -> Option<MissiveSnapshot> {
        lock(&self.snapshot).clone()
    }
    fn debug_result(&self) -> Option<(u64, crate::contract::OpResult)> {
        None
    }
    fn bind_workspace(&self, _workspace_dir: std::path::PathBuf) -> bool {
        false
    }
    fn debug_op(&self, _op: crate::ops::ParsedRequest) -> bool {
        false
    }
    fn begin_forward(&self, missive_id: i64) -> bool {
        lock(&self.forwards).push(missive_id);
        true
    }
    fn complete(&self, missive_id: i64) -> bool {
        lock(&self.completes).push(missive_id);
        true
    }
}

impl app_core::contract::detail::DetailVm for FakeHost {
    fn snapshot(&self) -> Option<std::sync::Arc<app_core::contract::detail::DetailSnapshot>> {
        None
    }
    fn version(&self) -> u64 {
        0
    }
    fn open(&self, _path: std::path::PathBuf) {}
    fn open_missive(&self, anchor: i64) {
        lock(&self.opens).push(anchor);
    }
    fn close_missive(&self, _anchor: i64) {}
    fn answer(&self, _id: i64, _text: String) {}
    fn reload(&self, _path: std::path::PathBuf) {}
    fn close(&self, _path: std::path::PathBuf) {}
    fn take_effects(&self) -> Vec<app_core::contract::detail::Effect> {
        Vec::new()
    }
}

/// `handoff_to_implement` 行（带 project —— 候选查询的入参来源）。
fn handoff(id: i64, title: &str, status: Status) -> MissiveInfo {
    MissiveInfo {
        missive_type: MissiveType::HandoffToImplement,
        project: Some("project:///p".into()),
        // 描述符按行构造：base helper 用的是 common 体裁，这里重算。
        actions: missive_actions(MissiveType::HandoffToImplement, status),
        ..missive(id, title, status)
    }
}

/// 普通（无附加动作）行：`ask_questions` 体裁只有 `打开`。
fn missive(id: i64, title: &str, status: Status) -> MissiveInfo {
    MissiveInfo {
        id,
        title: title.into(),
        content: "body".into(),
        missive_type: MissiveType::AskQuestions,
        from_session: None,
        to_session: None,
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
        actions: missive_actions(MissiveType::AskQuestions, status),
    }
}

/// `common` 行（描述符按行构造：new 带 `转发` + `完成`）。
fn common(id: i64, title: &str, status: Status) -> MissiveInfo {
    MissiveInfo {
        missive_type: MissiveType::Common,
        actions: missive_actions(MissiveType::Common, status),
        ..missive(id, title, status)
    }
}

fn open_panel(
    cx: &mut TestAppContext,
    open: bool,
) -> (AnyWindowHandle, Entity<MissivesPanel>, Arc<FakeHost>) {
    cx.update(gpui::gpui_kit::init);
    let host = Arc::new(FakeHost::new(open));
    let for_vm: Arc<dyn app_core::contract::missive::MissiveVm> = host.clone();
    let for_detail: Arc<dyn app_core::contract::detail::DetailVm> = host.clone();
    let for_tabs: Arc<dyn app_core::contract::tabs::TabsPort> = host.clone();
    let for_ui: Arc<dyn app_core::contract::host_ui::HostUiPort> = host.clone();
    let (handle, panel) = cx.update(|cx| {
        gpui::gpui_kit::open_window(
            WindowOptions {
                window_bounds: Some(WindowBounds::Windowed(Bounds {
                    origin: Point::default(),
                    size: size(px(400.), px(600.)),
                })),
                ..Default::default()
            },
            cx,
            |_window, cx| {
                cx.new(|cx| {
                    MissivesPanel::new(
                        Arc::clone(&for_vm),
                        Arc::clone(&for_detail),
                        Arc::clone(&for_tabs),
                        Arc::clone(&for_ui),
                        cx,
                    )
                })
            },
        )
        .expect("open panel window")
    });
    (handle, panel, host)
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

/// 4.3: 空态渲染（无书信）。
#[gpui::gpui_kit::test]
fn empty_workspace_shows_empty_state(cx: &mut TestAppContext) {
    let (handle, _panel, _host) = open_panel(cx, true);
    let texts = render_texts(handle, cx);
    assert!(
        texts.iter().any(|t| t == "no active missives"),
        "empty state visible: {texts:?}"
    );
    assert!(texts.iter().any(|t| t == "0"), "count row: {texts:?}");
}

/// 4.3: 活跃书信逐行列出（标题/发送方→接收方/状态），`Done` 不在视图。
#[gpui::gpui_kit::test]
fn active_missives_are_listed_and_done_is_absent(cx: &mut TestAppContext) {
    let (handle, panel, host) = open_panel(cx, true);
    host.set(MissiveSnapshot {
        missives: vec![
            missive(1, "new work", Status::New),
            missive(2, "claimed work", Status::Processing),
        ],
        finished: vec![missive(9, "already done", Status::Done)],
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
        "finished missives hidden by default: {texts:?}"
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
#[gpui::gpui_kit::test]
fn rows_update_after_a_published_change(cx: &mut TestAppContext) {
    let (handle, panel, host) = open_panel(cx, true);
    host.set(MissiveSnapshot {
        missives: vec![missive(1, "before", Status::New)],
        finished: Vec::new(),
        generation: 1,
    });
    let _ = render_texts(handle, cx);
    assert!(
        render_texts(handle, cx).iter().any(|t| t == "before"),
        "first row visible"
    );

    host.set(MissiveSnapshot {
        missives: vec![
            missive(1, "before", Status::Processing),
            missive(2, "after", Status::New),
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
#[gpui::gpui_kit::test]
fn closed_dock_skips_sync_work(cx: &mut TestAppContext) {
    let (handle, panel, host) = open_panel(cx, false);
    host.set(MissiveSnapshot {
        missives: vec![missive(1, "hidden", Status::New)],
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
#[gpui::gpui_kit::test]
fn toggle_reveals_finished_missives(cx: &mut TestAppContext) {
    let (handle, panel, host) = open_panel(cx, true);
    host.set(MissiveSnapshot {
        missives: vec![missive(1, "active work", Status::New)],
        finished: vec![
            missive(2, "phase done work", Status::PhaseDone),
            missive(3, "closed work", Status::Done),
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

/// 8.x: 只显示历史面时（无活跃书信）不显示空态。
#[gpui::gpui_kit::test]
fn finished_only_view_skips_the_empty_state(cx: &mut TestAppContext) {
    let (handle, panel, host) = open_panel(cx, true);
    host.set(MissiveSnapshot {
        missives: Vec::new(),
        finished: vec![missive(7, "old work", Status::Done)],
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
        !texts.iter().any(|t| t == "no active missives"),
        "empty state not shown while history rows exist: {texts:?}"
    );
}

/// 4.1（spec: Activating a row opens the missive chain detail / Activation
/// performs no service operation）：点行 = 一个 open 意图（锚 = 行 id）；
/// 激活不改面板显示；活跃行与已完成行同权。
#[gpui::gpui_kit::test]
fn row_click_opens_chain_detail_without_panel_changes(cx: &mut TestAppContext) {
    let (handle, panel, host) = open_panel(cx, true);
    host.set(MissiveSnapshot {
        missives: vec![missive(1, "clickable", Status::New)],
        finished: vec![missive(2, "old work", Status::Done)],
        generation: 1,
    });
    let before = render_texts(handle, cx);
    assert!(before.iter().any(|t| t == "clickable"), "{before:?}");

    // 点活跃行 → 窄缝收到 open 意图
    cx.update_window(handle, |_, window, cx| window.click("missive-row-1", cx))
        .expect("click active row");
    cx.run_until_parked();
    assert_eq!(
        *lock(&host.opens),
        vec![1],
        "点行 = 一个 open 意图（锚 = 行 id）"
    );

    // 激活不改面板显示（行列表/状态原样）
    let after = render_texts(handle, cx);
    assert_eq!(after, before, "行列表与状态零变化");

    // 已完成行同权（开 toggle 后点历史行）
    cx.update_window(handle, |_, _window, cx| {
        panel.update(cx, |panel, cx| panel.toggle_finished(cx));
    })
    .expect("toggle on");
    cx.run_until_parked();
    cx.update_window(handle, |_, window, cx| window.click("missive-row-2", cx))
        .expect("click finished row");
    cx.run_until_parked();
    assert_eq!(*lock(&host.opens), vec![1, 2], "已完成行同权可点");
}

/// change missive-row-context-menu 2.2（spec: Row offers a right-click
/// context menu / Menu open entry behaves exactly like row activation）：
/// 右键行 → 菜单恰一项 `打开`（label 归服务，从快照描述符同步构建）；
/// 右键本身不开签；点击 = 与左键同一条 open 意图（恰一条该 id），行列表
/// 与 `show_finished` 不变；活跃行与已完成行同权。
#[gpui::gpui_kit::test]
fn right_click_offers_a_single_open_entry_equal_to_left_click(cx: &mut TestAppContext) {
    use gpui::gpui_kit::Role;
    use gpui::gpui_kit::test::{TestQueryExt, TestWindowExt};

    let (handle, panel, host) = open_panel(cx, true);
    host.set(MissiveSnapshot {
        missives: vec![missive(1, "clickable", Status::New)],
        finished: vec![missive(2, "old work", Status::Done)],
        generation: 1,
    });
    let before = render_texts(handle, cx);
    assert!(before.iter().any(|t| t == "clickable"), "{before:?}");

    // 右键活跃行 → 菜单恰一项 `打开`
    cx.update_window(handle, |_, window, cx| {
        window.right_click("missive-row-1", cx)
    })
    .expect("right click active row");
    cx.run_until_parked();
    let item_id = cx
        .update_window(handle, |_, window, cx| {
            window.render_frame(cx);
            let items = window.find_all_by_role(Role::MenuItem);
            assert_eq!(items.len(), 1, "唯一声明项: {items:?}");
            assert_eq!(items[0].label(), Some("打开"), "label 归服务");
            items[0].path().last().expect("菜单项路径").clone()
        })
        .expect("menu items");
    // design Risks 第一条：右键本身不额外触发开签。
    assert!(
        lock(&host.opens).is_empty(),
        "右键不产生 open 意图: {:?}",
        lock(&host.opens)
    );

    // 菜单项激活 → 与左键同一条 open 意图（恰好一条该 id）
    cx.update_window(handle, |_, window, cx| {
        let mut menu = window.within("popup-menu");
        menu.click(item_id, cx);
    })
    .expect("click 打开");
    cx.run_until_parked();
    assert_eq!(
        *lock(&host.opens),
        vec![1],
        "菜单激活 = 恰好一条 open 意图（锚 = 行 id）"
    );

    // 激活不改面板显示（行列表原样）与“显示已完成”开关
    let after = render_texts(handle, cx);
    assert_eq!(after, before, "行列表与状态零变化");
    assert!(
        !cx.update(|cx| panel.read(cx).show_finished),
        "显示开关不变"
    );

    // 已完成行同权（spec: Right-click opens the menu on a finished row）
    cx.update_window(handle, |_, _window, cx| {
        panel.update(cx, |panel, cx| panel.toggle_finished(cx));
    })
    .expect("toggle on");
    cx.run_until_parked();
    cx.update_window(handle, |_, window, cx| {
        window.right_click("missive-row-2", cx)
    })
    .expect("right click finished row");
    cx.run_until_parked();
    let item_id = cx
        .update_window(handle, |_, window, cx| {
            window.render_frame(cx);
            let items = window.find_all_by_role(Role::MenuItem);
            assert_eq!(items.len(), 1, "已完成行菜单同形: {items:?}");
            assert_eq!(items[0].label(), Some("打开"), "label 归服务");
            items[0].path().last().expect("菜单项路径").clone()
        })
        .expect("finished menu items");
    cx.update_window(handle, |_, window, cx| {
        let mut menu = window.within("popup-menu");
        menu.click(item_id, cx);
    })
    .expect("click 打开 (finished)");
    cx.run_until_parked();
    assert_eq!(*lock(&host.opens), vec![1, 2], "已完成行菜单激活同权");
    assert!(
        cx.update(|cx| panel.read(cx).show_finished),
        "菜单激活不改显示开关"
    );
}

// ---- change add-handoff-to-implement task 5.1–5.3 ----

/// 右键 `missive-row-1` 并激活菜单里的 `转发`（选择栏打开的通用前置）。
fn open_forward_menu(cx: &mut TestAppContext, handle: AnyWindowHandle) {
    use gpui::gpui_kit::Role;
    use gpui::gpui_kit::test::{TestQueryExt, TestWindowExt};

    cx.update_window(handle, |_, window, cx| {
        window.right_click("missive-row-1", cx)
    })
    .expect("right click handoff row");
    cx.run_until_parked();
    let item_id = cx
        .update_window(handle, |_, window, cx| {
            window.render_frame(cx);
            let items = window.find_all_by_role(Role::MenuItem);
            let forward = items
                .iter()
                .find(|item| item.label() == Some("转发"))
                .expect("菜单里有 转发");
            forward.path().last().expect("菜单项路径").clone()
        })
        .expect("find 转发 item");
    cx.update_window(handle, |_, window, cx| {
        let mut menu = window.within("popup-menu");
        menu.click(item_id, cx);
    })
    .expect("click 转发");
    cx.run_until_parked();
}

/// task 5.1（spec: The menu offers `打开` on every row, and SHALL additionally
/// offer `转发` on exactly those rows whose descriptors carry it）：菜单项与
/// 行描述符**同构** —— handoff-new 行两项、其余一行一项，零往返。
#[gpui::gpui_kit::test]
fn menu_items_mirror_row_action_descriptors(cx: &mut TestAppContext) {
    use gpui::gpui_kit::Role;
    use gpui::gpui_kit::test::{TestQueryExt, TestWindowExt};

    let (handle, panel, host) = open_panel(cx, true);
    host.set(MissiveSnapshot {
        missives: vec![
            handoff(1, "交接任务", Status::New),
            missive(2, "普通任务", Status::New),
        ],
        finished: vec![handoff(3, "已完成交接", Status::PhaseDone)],
        generation: 1,
    });

    let labels_of = |cx: &mut TestAppContext, row: String| -> Vec<String> {
        cx.update_window(handle, move |_, window, cx| window.right_click(row, cx))
            .expect("right click row");
        cx.run_until_parked();
        cx.update_window(handle, |_, window, cx| {
            window.render_frame(cx);
            window
                .find_all_by_role(Role::MenuItem)
                .iter()
                .map(|item| item.label().unwrap_or_default().to_string())
                .collect()
        })
        .expect("menu labels")
    };

    // handoff + new → 打开 + 转发（描述符同构）
    assert_eq!(
        labels_of(cx, "missive-row-1".to_string()),
        vec!["打开", "转发"],
        "handoff-new 行两项"
    );
    // 普通 new 行 → 只有 打开
    assert_eq!(
        labels_of(cx, "missive-row-2".to_string()),
        vec!["打开"],
        "非 handoff 行只有一项"
    );

    // 已完成 handoff 行（非 new）→ 只有 打开
    cx.update_window(handle, |_, _window, cx| {
        panel.update(cx, |panel, cx| panel.toggle_finished(cx))
    })
    .expect("toggle finished");
    cx.run_until_parked();
    assert_eq!(
        labels_of(cx, "missive-row-3".to_string()),
        vec!["打开"],
        "非 new handoff 行只有一项"
    );

    // 右键本身不产生 open 意图（描述符 view-executed，零服务往返）。
    assert!(
        lock(&host.opens).is_empty(),
        "右键/菜单不产生 open 意图: {:?}",
        lock(&host.opens)
    );
}

/// change `iterate-handoff-forward-dialog` 5.1（spec: The forward entry
/// requests a forward from the missive domain）：激活 `转发` = 恰一次请求、
/// 面板内不渲染候选/选择 popup（弹框由 dialog 模块 overlay 呈现）。
#[gpui::gpui_kit::test]
fn forward_entry_requests_forward_without_in_panel_popup(cx: &mut TestAppContext) {
    use gpui::gpui_kit::test::TestWindowExt;

    let (handle, _panel, host) = open_panel(cx, true);
    host.set(MissiveSnapshot {
        missives: vec![handoff(1, "交接任务", Status::New)],
        finished: Vec::new(),
        generation: 1,
    });

    open_forward_menu(cx, handle);
    assert_eq!(
        host.forwards(),
        vec![1],
        "恰一次转发请求（只带 missive_id）"
    );
    cx.update_window(handle, |_, window, _| {
        assert!(
            window.try_find("forward-popup").is_none(),
            "面板不渲染转发选择 popup"
        );
        assert!(
            window.try_find("forward-candidate-0").is_none(),
            "面板不列候选"
        );
        assert!(
            window.try_find("forward-empty").is_none(),
            "面板不渲染空候选占位"
        );
    })
    .expect("no in-panel popup");
    let texts = render_texts(handle, cx);
    assert!(
        texts.iter().any(|t| t == "new"),
        "转发请求不自行改行状态，仍随快照显示 new: {texts:?}"
    );
    assert!(
        !texts
            .iter()
            .any(|t| t.contains("新建") || t.contains("创建")),
        "面板无创建入口: {texts:?}"
    );
}

/// 失败/未完成（快照未变 = 行仍 `new`）→ `转发` 仍可再次发起。
#[gpui::gpui_kit::test]
fn forward_request_stays_retryable_while_row_is_new(cx: &mut TestAppContext) {
    let (handle, _panel, host) = open_panel(cx, true);
    host.set(MissiveSnapshot {
        missives: vec![handoff(1, "交接任务", Status::New)],
        finished: Vec::new(),
        generation: 1,
    });

    open_forward_menu(cx, handle);
    open_forward_menu(cx, handle);
    assert_eq!(
        host.forwards(),
        vec![1, 1],
        "行仍 new ⇒ 转发入口仍在，可再次发起请求"
    );
    let texts = render_texts(handle, cx);
    assert!(texts.iter().any(|t| t == "new"), "行仍显示 new: {texts:?}");
}

// ---- change add-common-missive task 2.3 ----

/// change add-common-missive 2.3（spec: A new common missive can be completed
/// directly / Other rows carry no completion action）：菜单项与描述符同构 ——
/// common-new 行三项（打开/转发/完成），common-processing 与其它体裁只有
/// 打开；激活 `完成` 只调 request_complete 缝，不改行、不发转发。
#[gpui::gpui_kit::test]
fn new_common_row_menu_offers_forward_and_complete(cx: &mut TestAppContext) {
    use gpui::gpui_kit::Role;
    use gpui::gpui_kit::test::{TestQueryExt, TestWindowExt};

    let (handle, _panel, host) = open_panel(cx, true);
    host.set(MissiveSnapshot {
        missives: vec![
            common(1, "普通新信", Status::New),
            common(2, "处理中信", Status::Processing),
            missive(3, "结构化问题", Status::New),
        ],
        finished: Vec::new(),
        generation: 1,
    });

    let open_menu = |cx: &mut TestAppContext, row: String| -> Vec<String> {
        cx.update_window(handle, |_, window, cx| window.right_click(row, cx))
            .expect("right click row");
        cx.run_until_parked();
        cx.update_window(handle, |_, window, cx| {
            window.render_frame(cx);
            window
                .find_all_by_role(Role::MenuItem)
                .iter()
                .map(|item| item.label().unwrap_or_default().to_string())
                .collect()
        })
        .expect("menu labels")
    };
    let click_menu_item = |cx: &mut TestAppContext, label: &str| {
        let item_id = cx
            .update_window(handle, |_, window, cx| {
                window.render_frame(cx);
                let items = window.find_all_by_role(Role::MenuItem);
                items
                    .iter()
                    .find(|item| item.label() == Some(label))
                    .unwrap_or_else(|| panic!("菜单缺 {label}: {items:?}"))
                    .path()
                    .last()
                    .expect("菜单项路径")
                    .clone()
            })
            .expect("find menu item");
        cx.update_window(handle, |_, window, cx| {
            let mut menu = window.within("popup-menu");
            menu.click(item_id, cx);
        })
        .expect("click menu item");
        cx.run_until_parked();
    };

    assert_eq!(
        open_menu(cx, "missive-row-1".to_string()),
        vec!["打开", "转发", "完成"],
        "common-new 行三项"
    );

    // 激活 `完成` → 只一次完成请求；行状态等快照（仍 new）。
    click_menu_item(cx, "完成");
    assert_eq!(host.completes(), vec![1], "恰一次完成请求");
    assert!(host.forwards().is_empty(), "完成不触发转发");
    assert!(lock(&host.opens).is_empty(), "完成不触发开签");
    let texts = render_texts(handle, cx);
    assert!(
        texts.iter().any(|t| t == "new"),
        "行状态不本地改写，仍随快照显示 new: {texts:?}"
    );

    // 激活 `转发` 仍走既有转发缝。
    assert_eq!(
        open_menu(cx, "missive-row-1".to_string()),
        vec!["打开", "转发", "完成"]
    );
    click_menu_item(cx, "转发");
    assert_eq!(host.forwards(), vec![1], "转发缝照常");

    // common-processing 行与其它体裁行没有 `完成`。
    assert_eq!(open_menu(cx, "missive-row-2".to_string()), vec!["打开"]);
    assert_eq!(open_menu(cx, "missive-row-3".to_string()), vec!["打开"]);
    assert_eq!(host.completes(), vec![1], "无完成入口 ⇒ 零额外完成请求");
}
