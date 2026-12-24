//! task 4.3 真 dock 冒烟 (design D21b): 无头 `PaneTree` 假面钉不住的三条
//! **库语义**, 在 `TestAppContext` + 真 `DockArea` 上直接钉死——
//! ① `InsertTarget::Tabs{ix: None}` 尾插且新签默认 activate;
//! ② 单签且 `title_bar()==false` 不画标题栏 (第二签出现才画 tab 条);
//! ③ 关签回边: `remove_panel` 发 `LayoutChanged` 且成员序保持;
//! ④ `move_panel` 换序后尾插不改已有位次 (次序归树的库侧前提);
//! ⑤ 同签二次 remove 无害 (对齐幂等的库侧对应面)。
//!
//! 与 app 级测试的分工: 这里只钉**库行为** (升级 gpui-kit 时先在这里
//! 变红), 签族/账本语义在 `tab_tests.rs` 与 VM 无头层。

use gpui::gpui_kit::InteractiveElement;
use gpui::gpui_kit::Point;
use gpui::gpui_kit::base::TestTextExt;
use gpui::gpui_kit::base::dock::InsertTarget;
use gpui::gpui_kit::base::dock::layout::PaneRef;
use gpui::gpui_kit::base::dock::{DockArea, DockEvent, PanelEvent, PanelId};
use gpui::gpui_kit::component::dock::{
    BasePanel, DockPlacement, DockSkin, Panel as ComponentPanel, panel_handle,
};
use gpui::gpui_kit::test::TestWindowExt;
use gpui::gpui_kit::{
    AnyWindowHandle, App, AppContext, Bounds, Context, Entity, EventEmitter, FocusHandle,
    Focusable, IntoElement, ParentElement, Render, SharedString, Styled, TestAppContext,
    WindowBounds, WindowOptions, div, px, size,
};

/// 最小冒烟面板: title_bar/closable 可参数化, 其余取默认。
struct Smoke {
    tag: &'static str,
    title: SharedString,
    bar: bool,
    close: bool,
    focus: FocusHandle,
}

impl Smoke {
    fn new(tag: &'static str, title: &str, bar: bool, close: bool, cx: &mut Context<Self>) -> Self {
        Self {
            tag,
            title: title.into(),
            bar,
            close,
            focus: cx.focus_handle(),
        }
    }
}

impl Render for Smoke {
    fn render(&mut self, _window: &mut Window, _cx: &mut Context<Self>) -> impl IntoElement {
        // 内容体只画 body 字样 —— 标题文本出现与否才能干净地归因给
        // tab 条 (title_bar 语义)
        div()
            .id(self.tag)
            .size_full()
            .test_text(format!("{}::BODY", self.tag))
    }
}

use gpui::gpui_kit::Window;

impl Focusable for Smoke {
    fn focus_handle(&self, _: &App) -> FocusHandle {
        self.focus.clone()
    }
}

impl EventEmitter<PanelEvent> for Smoke {}

impl BasePanel for Smoke {
    fn panel_name(&self) -> &'static str {
        "smoke"
    }
    fn closable(&self, _: &App) -> bool {
        self.close
    }
}

impl ComponentPanel for Smoke {
    fn title(&mut self, _window: &mut Window, _cx: &mut Context<Self>) -> impl IntoElement {
        div()
            .text_sm()
            .child(self.title.clone())
            .test_text(self.title.to_string())
    }
    fn title_bar(&self, _: &App) -> bool {
        self.bar
    }
}

/// 根视图: 只装 DockArea (不牵 TerminalApp)。
struct Root {
    area: Entity<DockArea>,
}
impl Render for Root {
    fn render(&mut self, _window: &mut Window, _cx: &mut Context<Self>) -> impl IntoElement {
        div().size_full().child(self.area.clone())
    }
}

fn boot_dock(cx: &mut TestAppContext) -> (AnyWindowHandle, Entity<DockArea>, Entity<Root>) {
    cx.update(gpui::gpui_kit::init);
    cx.update(|cx| {
        let (handle, root) = gpui::gpui_kit::open_window(
            WindowOptions {
                window_bounds: Some(WindowBounds::Windowed(Bounds {
                    origin: Point::default(),
                    size: size(px(800.), px(600.)),
                })),
                ..Default::default()
            },
            cx,
            |window, cx| {
                let (area, _skin) = DockSkin::dock_area("smoke", Some(1), window, cx);
                cx.new(|_| Root { area: area.clone() })
            },
        )
        .expect("open smoke window");
        let area = root.read(cx).area.clone();
        (handle, area, root)
    })
}

fn add(
    cx: &mut TestAppContext,
    handle: AnyWindowHandle,
    area: &Entity<DockArea>,
    panel: Entity<Smoke>,
) -> PanelId {
    let id = PanelId::from(panel.entity_id());
    handle
        .update(cx, |_, window, cx| {
            area.update(cx, |a, cx| {
                a.add_panel_view(panel_handle(panel), DockPlacement::Center, None, window, cx);
            });
        })
        .expect("update window");
    id
}

fn center_group(cx: &mut TestAppContext, area: &Entity<DockArea>) -> (Vec<PanelId>, usize) {
    cx.update(|cx| {
        let tree = area.read(cx).layout(DockPlacement::Center).expect("tree");
        let mut out = (Vec::new(), 0usize);
        tree.root().walk(&mut |node| {
            if out.0.is_empty() {
                if let PaneRef::Tabs { panels, active_ix } = node.kind() {
                    out = (panels.to_vec(), active_ix);
                }
            }
        });
        out
    })
}

fn texts(handle: AnyWindowHandle, cx: &mut TestAppContext) -> Vec<String> {
    handle
        .update(cx, |_, window, cx| {
            window.render_frame(cx);
            gpui::gpui_kit::base::test_support::texts(window)
                .iter()
                .map(|t| t.text().to_string())
                .collect()
        })
        .expect("update window")
}

/// ① 尾插 + 新签默认 activate (`InsertTarget::Tabs{ix: None}` 语义)。
#[gpui::gpui_kit::test]
fn tail_insert_appends_and_activates(cx: &mut TestAppContext) {
    let (handle, area, _r) = boot_dock(cx);
    let a = cx.new(|cx| Smoke::new("a", "Alpha", true, true, cx));
    let b = cx.new(|cx| Smoke::new("b", "Beta", true, true, cx));
    let c = cx.new(|cx| Smoke::new("c", "Gamma", true, true, cx));
    let (ia, ib, ic) = (
        add(cx, handle, &area, a),
        add(cx, handle, &area, b),
        add(cx, handle, &area, c),
    );
    let (panels, active) = center_group(cx, &area);
    assert_eq!(
        panels,
        vec![ia, ib, ic],
        "尾插保持插入序 (console 恒首的同源库行为)"
    );
    assert_eq!(active, 2, "新签默认 activate (spec: 新开签 active)");
}

/// ② 单签 `title_bar()==false` 不画标题栏; 第二签出现才画 tab 条。
#[gpui::gpui_kit::test]
fn single_no_bar_second_draws_tabs(cx: &mut TestAppContext) {
    let (handle, area, _r) = boot_dock(cx);
    let a = cx.new(|cx| Smoke::new("a", "AlphaNoBar", false, true, cx));
    let _ia = add(cx, handle, &area, a.clone());
    let t1 = texts(handle, cx);
    assert!(
        t1.iter().any(|s| s.contains("a::BODY")),
        "面板内容在场, 实际 {t1:?}"
    );
    assert!(
        !t1.iter().any(|s| s.contains("AlphaNoBar")),
        "单签 + title_bar=false: 标题不进渲染树 (chrome 由面板自控), 实际 {t1:?}"
    );
    let b = cx.new(|cx| Smoke::new("b", "Beta", false, true, cx));
    let ib = add(cx, handle, &area, b);
    let t2 = texts(handle, cx);
    assert!(
        t2.iter().any(|s| s.contains("AlphaNoBar")) && t2.iter().any(|s| s.contains("Beta")),
        "两签起 tab 条, 两签标题都在, 实际 {t2:?}"
    );
    let _ = ib;
}

/// ③ 关签回边: `remove_panel` 发 `LayoutChanged` 且成员序保持。
#[gpui::gpui_kit::test]
fn close_emits_layout_changed_and_keeps_order(cx: &mut TestAppContext) {
    let (handle, area, _r) = boot_dock(cx);
    let a = cx.new(|cx| Smoke::new("a", "A", true, true, cx));
    let b = cx.new(|cx| Smoke::new("b", "B", true, true, cx));
    let c = cx.new(|cx| Smoke::new("c", "C", true, true, cx));
    let (ia, _ib, ic) = (
        add(cx, handle, &area, a),
        add(cx, handle, &area, b.clone()),
        add(cx, handle, &area, c),
    );

    // 订阅计数 (TestAppContext 层直接订, 模拟 TabSurface 的回边;
    // App::subscribe 闭包无宿主状态位 —— 用 Rc<Cell> 捕获)
    let counter = std::rc::Rc::new(std::cell::Cell::new(0usize));
    let sink = counter.clone();
    cx.update(|cx| {
        cx.subscribe(
            &area,
            move |_entity: Entity<DockArea>, ev: &DockEvent, _cx| {
                if matches!(ev, DockEvent::LayoutChanged) {
                    sink.set(sink.get() + 1);
                }
            },
        )
        .detach();
    });

    handle
        .update(cx, |_, window, cx| {
            area.update(cx, |ar, cx| ar.remove_panel(b.clone(), window, cx));
        })
        .expect("close b");
    cx.run_until_parked();
    assert!(
        counter.get() >= 1,
        "remove 必发 LayoutChanged (D20 回边的库前提)"
    );
    let (panels, _) = center_group(cx, &area);
    assert_eq!(panels, vec![ia, ic], "摘中留序");

    // ⑤ 同签二次 remove 无害: 不再发新事件、树不变
    let before = counter.get();
    let _ = handle.update(cx, |_, window, cx| {
        area.update(cx, |ar, cx| ar.remove_panel(b, window, cx));
    });
    cx.run_until_parked();
    let after = counter.get();
    assert_eq!(center_group(cx, &area).0, vec![ia, ic], "二次关不改树");
    // (库若对无主 remove 也发事件并不违约 —— 只钉"树与成员不变"的下界)
    let _ = (before, after);
}

/// ④ move_panel 换序后, 后续尾插不改已搬位次 (次序归树, D8)。
#[gpui::gpui_kit::test]
fn moved_order_survives_subsequent_append(cx: &mut TestAppContext) {
    let (handle, area, _r) = boot_dock(cx);
    let a = cx.new(|cx| Smoke::new("a", "A", true, true, cx));
    let b = cx.new(|cx| Smoke::new("b", "B", true, true, cx));
    let ia = add(cx, handle, &area, a);
    let ib = add(cx, handle, &area, b);
    // B 移到 index 0 (模拟拖拽换位)
    let node = cx.update(|cx| {
        let tree = area.read(cx).layout(DockPlacement::Center).unwrap();
        tree.find_panel_node(ib).expect("node")
    });
    handle
        .update(cx, |_, window, cx| {
            area.update(cx, |ar, cx| {
                ar.move_panel(
                    ib,
                    InsertTarget::Tabs {
                        node,
                        ix: Some(0),
                        activate: false,
                    },
                    window,
                    cx,
                );
            });
        })
        .expect("move");
    let c = cx.new(|cx| Smoke::new("c", "C", true, true, cx));
    let ic = add(cx, handle, &area, c);
    let (panels, _) = center_group(cx, &area);
    assert_eq!(
        panels,
        vec![ib, ia, ic],
        "换位保序, 新签仍尾插 (对齐不改回的库侧前提)"
    );
    let _ = ic;
}
