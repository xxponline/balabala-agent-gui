//! view 块自足冒烟（change `add-notice-module` tasks 4.1/4.2；dialog view
//! 同款）：**以 `NoticeView` 为根开窗，不需要 `TerminalApp`** —— 证明面板
//! 离开 bin 可活（构造期注入 `NoticeDomain`，效果由测试直取直送，零泵）。
//!
//! 覆盖三级别可区分 / 单段文案无标题 / 右下角堆叠 / 点击出槽补位 + `Clicked`
//! 回投，全程零原生窗口。

use std::sync::OnceLock;
use std::time::{Duration, Instant};

use gpui::gpui_kit::component::ActiveTheme;
use gpui::gpui_kit::test::TestWindowExt;
use gpui::gpui_kit::{
    AnyWindowHandle, AppContext, Bounds, Entity, Point, TestAppContext, WindowBounds,
    WindowOptions, px, size,
};

use super::{NoticeView, accent_of};
use crate::contract::{
    Effect, NoticeFeedback, NoticeFeedbackKind, NoticeId, NoticeLevel, NoticePort, NoticeSpec,
    Show,
};
use crate::testkit::{Feedbacks, feedbacks, recorded, recording_port};
use crate::vm::NoticeDomain;

// ---------------- 样板 ----------------

/// 测试静态 runtime（GUI 测试线程不在 app_core::tokio 上下文；dialog view 测试同款
/// 惰性自持）。
fn test_domain() -> NoticeDomain {
    static RT: OnceLock<app_core::tokio::runtime::Runtime> = OnceLock::new();
    let rt = RT.get_or_init(|| {
        app_core::tokio::runtime::Builder::new_multi_thread()
            .worker_threads(1)
            .enable_all()
            .thread_name("notice-view-test")
            .build()
            .expect("notice view test runtime")
    });
    NoticeDomain::spawn(rt.handle())
}

/// 以 view 为根开窗。
fn open_view(cx: &mut TestAppContext, dom: NoticeDomain) -> (AnyWindowHandle, Entity<NoticeView>) {
    cx.update(gpui::gpui_kit::init);
    let (handle, view) = cx.update(|cx| {
        gpui::gpui_kit::open_window(
            WindowOptions {
                window_bounds: Some(WindowBounds::Windowed(Bounds {
                    origin: Point::default(),
                    size: size(px(800.), px(600.)),
                })),
                ..Default::default()
            },
            cx,
            |_window, cx| cx.new(|_cx| NoticeView::new(dom)),
        )
        .expect("open notice view window")
    });
    cx.run_until_parked();
    (handle, view)
}

/// 直投一条 `Show`（反馈落记录器）。
fn show(dom: &NoticeDomain, spec: NoticeSpec, port: &NoticePort) -> NoticeId {
    let id = NoticeId::next();
    dom.vm()
        .tell(Show {
            id,
            spec,
            reply: port.clone(),
        })
        .try_send()
        .expect("show 受理");
    id
}

/// 测试即泵：取效果并施加到 view（`notice_wake` 同款语义，直取直送）。
fn pump_once(cx: &mut TestAppContext, dom: &NoticeDomain, view: &Entity<NoticeView>) {
    let effs = dom.take_effects();
    if effs.is_empty() {
        return;
    }
    cx.update(|c| {
        view.update(c, |v, cx| {
            for e in &effs {
                match e {
                    Effect::Show { id, spec } => v.show(*id, spec.clone(), cx),
                    Effect::Close { id } => v.close(*id, cx),
                }
            }
        });
    });
}

/// 轮询：泵拍 + 谓词（真实线程上的 VM 落效果 → 墙钟轮询）。
fn drive(
    cx: &mut TestAppContext,
    dom: &NoticeDomain,
    view: &Entity<NoticeView>,
    pred: impl Fn(&NoticeView) -> bool,
) {
    let deadline = Instant::now() + Duration::from_secs(5);
    loop {
        pump_once(cx, dom, view);
        if cx.update(|c| pred(view.read(c))) {
            return;
        }
        assert!(Instant::now() < deadline, "泵拍未达预期状态");
        std::thread::sleep(Duration::from_millis(3));
    }
}

/// 轮询反馈记录器直到条数达标（真实线程投递 —— 墙钟轮询）。
fn wait_feedbacks(got: &Feedbacks, n: usize) -> Vec<NoticeFeedback> {
    let deadline = Instant::now() + Duration::from_secs(5);
    loop {
        let r = recorded(got);
        if r.len() >= n {
            return r;
        }
        assert!(Instant::now() < deadline, "反馈未达 {n} 条: {r:?}");
        std::thread::sleep(Duration::from_millis(3));
    }
}

/// 渲染一帧并取全部 `test_text`（dialog view 测试同款）。
fn render_texts(handle: AnyWindowHandle, cx: &mut TestAppContext) -> Vec<String> {
    cx.update_window(handle, |_, window, cx| {
        window.render_frame(cx);
        gpui::gpui_kit::base::test_support::texts(window)
            .iter()
            .map(|t| t.text().to_string())
            .collect()
    })
    .expect("render frame")
}

fn info(tag: &str) -> NoticeSpec {
    NoticeSpec::new(NoticeLevel::Info, format!("信息-{tag}"))
}

// ---------------- task 4.1: 三级别可区分 / 无标题单段文案 ----------------

/// spec「三级别可区分」：info/warning/error 三条同屏呈现 —— 各自进所属行
/// （级别写进样式钩子 id），且三级别强调色两两互异（ElementSnapshot 无颜色
/// API → 同仓 badge 先例：token 互异作可辨性代理，配色读口 = `accent_of`）。
#[gpui::gpui_kit::test]
fn three_levels_render_distinguishable_styles(cx: &mut TestAppContext) {
    let dom = test_domain();
    let got = feedbacks();
    let port = recording_port(&got);
    let (handle, view) = open_view(cx, dom.clone());

    let i = show(&dom, NoticeSpec::new(NoticeLevel::Info, "查询完成"), &port);
    let w = show(&dom, NoticeSpec::new(NoticeLevel::Warning, "磁盘将满"), &port);
    let e = show(&dom, NoticeSpec::new(NoticeLevel::Error, "保存失败"), &port);
    drive(cx, &dom, &view, |v| v.rows().len() == 3);

    let texts = render_texts(handle, cx);
    for want in ["查询完成", "磁盘将满", "保存失败"] {
        assert!(
            texts.iter().any(|t| t == want),
            "三级别文案缺 {want:?}: {texts:?}"
        );
    }

    cx.update_window(handle, |_, window, cx| {
        window.render_frame(cx);
        let targets = [
            format!("notice-row-info-{}", i.0),
            format!("notice-row-warning-{}", w.0),
            format!("notice-row-error-{}", e.0),
        ];
        for target in targets {
            assert!(
                window.try_find(target.clone()).is_some(),
                "级别行缺失: {target}"
            );
        }
        // 三级别强调色两两互异 (配色读口 = render 同款 accent_of)
        let theme = cx.theme();
        let accents = [
            accent_of(NoticeLevel::Info, theme),
            accent_of(NoticeLevel::Warning, theme),
            accent_of(NoticeLevel::Error, theme),
        ];
        assert_ne!(accent_of(NoticeLevel::Info, theme), theme.warning, "info 非警告色");
        assert!(
            accents[0] != accents[1] && accents[1] != accents[2] && accents[0] != accents[2],
            "三级别强调色两两互异: {accents:?}"
        );
    })
    .expect("update window");
}

/// spec「无标题单段文案」：提示条只呈现该文案 —— 窗口内除消息本身零文本、
/// 无标题区元素。
#[gpui::gpui_kit::test]
fn single_message_renders_without_title(cx: &mut TestAppContext) {
    let dom = test_domain();
    let got = feedbacks();
    let port = recording_port(&got);
    let (handle, view) = open_view(cx, dom.clone());

    let id = show(
        &dom,
        NoticeSpec::new(NoticeLevel::Info, "会话已创建"),
        &port,
    );
    drive(cx, &dom, &view, |v| v.rows().len() == 1);
    assert_eq!(
        cx.update(|c| view.read(c).rows()[0].id),
        id,
        "屏上即该条"
    );

    // 只呈现该文案: 无标题文本、无级别词文本、无按钮文本
    let texts = render_texts(handle, cx);
    assert_eq!(
        texts,
        vec!["会话已创建".to_string()],
        "单段文案, 不渲染标题区: {texts:?}"
    );

    cx.update_window(handle, |_, window, cx| {
        window.render_frame(cx);
        assert!(
            window.try_find("notice-title").is_none(),
            "结构上无标题元素"
        );
        assert!(
            window.try_find("notice-message").is_some(),
            "单段消息在场"
        );
    })
    .expect("update window");
}

/// spec「右下角呈现且不遮挡弹框」的呈现臂：多条纵向堆叠、整体落在窗口
/// 右下角（同屏并存臂在 bin 侧集成测试）。
#[gpui::gpui_kit::test]
fn rows_stack_in_bottom_right_corner(cx: &mut TestAppContext) {
    let dom = test_domain();
    let got = feedbacks();
    let port = recording_port(&got);
    let (handle, view) = open_view(cx, dom.clone());

    show(&dom, info("上"), &port);
    show(&dom, info("下"), &port);
    drive(cx, &dom, &view, |v| v.rows().len() == 2);

    let placed = cx
        .update_window(handle, |_, window, cx| {
            window.render_frame(cx);
            gpui::gpui_kit::base::test_support::texts(window)
                .iter()
                .map(|t| (t.text().to_string(), t.bounds()))
                .collect::<Vec<_>>()
        })
        .expect("render frame");
    assert_eq!(placed.len(), 2, "两条文案: {placed:?}");

    // 窗口 800x600 (open_view 固定): 右下象限分界 = (400, 300)
    for (text, bounds) in &placed {
        assert!(
            bounds.origin.x > px(400.) && bounds.origin.y > px(300.),
            "{text} 未落右下角: {bounds:?}"
        );
    }
    // 纵向堆叠: 后上屏的在下方 (flex_col 顺序)
    assert!(
        placed[0].1.origin.y < placed[1].1.origin.y,
        "纵向堆叠: {:?} 应在 {:?} 上方",
        placed[0].1.origin,
        placed[1].1.origin
    );
}

// ---------------- task 4.2: 点击出槽补位 + Clicked 回投 ----------------

/// spec「点击立即出槽」（view 臂）：点击屏上第一条 → **立即**消失（本地
/// 移除，不等泵拍），同通道队首等待者经泵拍补位上屏；`Clicked` 反馈回投
/// 发起方，恰一次。
#[gpui::gpui_kit::test]
fn click_discharges_row_immediately_and_promotes_waiter(cx: &mut TestAppContext) {
    let dom = test_domain();
    let got = feedbacks();
    let port = recording_port(&got);
    let (handle, view) = open_view(cx, dom.clone());

    // 顶满 info/warning 通道 4 槽 → 第 5 条排队
    let on_screen: Vec<NoticeId> = (0..4)
        .map(|i| show(&dom, info(&format!("屏-{i}")), &port))
        .collect();
    drive(cx, &dom, &view, |v| v.rows().len() == 4);
    let queued = show(&dom, info("排队"), &port);
    std::thread::sleep(Duration::from_millis(40));
    pump_once(cx, &dom, &view);
    assert_eq!(
        cx.update(|c| view.read(c).rows().len()),
        4,
        "满位排队: 第 5 条不上屏"
    );

    // 真实命中测试点击第一条 (锚点 id = 级别 + 标识)
    let target = format!("notice-row-info-{}", on_screen[0].0);
    cx.update_window(handle, |_, window, cx| {
        window.render_frame(cx);
        window.click(target, cx);
    })
    .expect("click row");

    // 立即消失 (本地移除, 不等泵拍)
    assert_eq!(
        cx.update(|c| view.read(c).rows().len()),
        3,
        "点击立即出槽"
    );

    // 泵拍: Close + 补位 Show 都施加到 overlay
    drive(cx, &dom, &view, |v| v.rows().iter().any(|r| r.id == queued));
    assert_eq!(cx.update(|c| view.read(c).rows().len()), 4, "补位后回到 4 行");
    assert!(
        cx.update(|c| view.read(c).rows().iter().all(|r| r.id != on_screen[0])),
        "被点的那条不再在屏"
    );

    let r = wait_feedbacks(&got, 1);
    assert_eq!(r[0].id, on_screen[0], "反馈点名被点的那条");
    assert_eq!(
        r[0].kind,
        NoticeFeedbackKind::Clicked,
        "点击消亡 = Clicked"
    );
}

/// 迟到 `Close`（id 对不上）不误关新条（view 侧按 id 匹配契约）。
#[gpui::gpui_kit::test]
fn stale_close_does_not_dismiss_newer_row(cx: &mut TestAppContext) {
    let dom = test_domain();
    let got = feedbacks();
    let port = recording_port(&got);
    let (_handle, view) = open_view(cx, dom.clone());

    let id = show(&dom, info("本条"), &port);
    drive(cx, &dom, &view, |v| v.rows().len() == 1);

    cx.update(|c| view.update(c, |v, cx| v.close(NoticeId(id.0 + 999), cx)));
    assert_eq!(
        cx.update(|c| view.read(c).rows().len()),
        1,
        "迟到 Close 不得误关"
    );

    cx.update(|c| view.update(c, |v, cx| v.close(id, cx)));
    assert_eq!(
        cx.update(|c| view.read(c).rows().len()),
        0,
        "id 匹配出槽生效"
    );
}
