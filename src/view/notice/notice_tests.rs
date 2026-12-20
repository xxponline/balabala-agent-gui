//! notice overlay 集成契约（change `add-notice-module` tasks 4.2/5.2）：
//! 前台泵「取件上屏·出槽撤下」/ 与 dialog overlay **同屏并存不遮挡** /
//! `TerminalApp` 装配（`notice_view` 实体 + `notice_wake` 泵 + render 挂载）。
//!
//! **零原生窗口**：观察面 = `test_text` 锚点 + 共享效果队列 + bounds 快照；
//! 泵拍用 `advance_clock` 确定性驱动（dialog `overlay_tests` 同款模板 ——
//! 真实线程上的 actor 落效果另给墙钟）。

use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use dialog_subsystem::{DialogId, DialogSpec, Feedback, ReplyPort, Show};
use gpui::gpui_kit::test::TestWindowExt;
use gpui::gpui_kit::{AnyWindowHandle, App, AppContext, Entity, TestAppContext};
use notice_subsystem::{NoticeId, NoticeLevel, NoticeSpec};

use crate::app::{DIALOG_WAKE_INTERVAL_MS, NOTICE_WAKE_INTERVAL_MS, TerminalApp};
use crate::view::test_kit::open_app;

// ---------------- 样板 ----------------

/// overlay 上的提示条条数。
fn notice_rows(app: &Entity<TerminalApp>, c: &mut App) -> usize {
    let view = app.read(c).notice_view.clone();
    view.read(c).rows().len()
}

/// dialog overlay 是否在呈现。
fn dialog_open(app: &Entity<TerminalApp>, c: &mut App) -> bool {
    let view = app.read(c).dialog_view.clone();
    view.read(c).is_open()
}

/// 推进虚拟时钟驱动 wake 泵（dialog/notice 两条泵同拍），直到谓词成立。
///
/// 效果由**真实线程**上的域 actor 落进队列，所以每拍先 `advance_clock` +
/// `run_until_parked`（跑泵），不成立就让出 3ms 墙钟再试。
fn drive(cx: &mut TestAppContext, pred: impl Fn(&mut App) -> bool) {
    let step = DIALOG_WAKE_INTERVAL_MS.max(NOTICE_WAKE_INTERVAL_MS) + 5;
    let deadline = Instant::now() + Duration::from_secs(5);
    loop {
        cx.executor().advance_clock(Duration::from_millis(step));
        cx.run_until_parked();
        if cx.update(|c| pred(c)) {
            return;
        }
        assert!(Instant::now() < deadline, "泵拍未达预期状态");
        std::thread::sleep(Duration::from_millis(3));
    }
}

/// 渲染一帧并取全部 `test_text`（dialog overlay_tests 同款）。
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

/// 直投一条提示条（反馈落记录器）—— 返回提示条 id。
fn notify(
    cx: &mut TestAppContext,
    app: &Entity<TerminalApp>,
    spec: NoticeSpec,
) -> (NoticeId, Arc<Mutex<Vec<notice_subsystem::NoticeFeedback>>>) {
    let got: Arc<Mutex<Vec<notice_subsystem::NoticeFeedback>>> = Arc::new(Mutex::new(Vec::new()));
    let id = NoticeId::next();
    let port: notice_subsystem::NoticePort = {
        let got = got.clone();
        Arc::new(notice_subsystem::FnNoticeSink(move |fb: notice_subsystem::NoticeFeedback| {
            got.lock().expect("feedbacks").push(fb)
        }))
    };
    let vm = cx.update(|c| app.read(c).domains.notice.vm());
    vm.tell(notice_subsystem::Show {
        id,
        spec,
        reply: port,
    })
    .try_send()
    .expect("show 受理");
    (id, got)
}

/// 直投一个 dialog 弹框（回执落记录器）—— 返回 `(弹框 id, 回执记录器)`。
fn show_dialog(
    cx: &mut TestAppContext,
    app: &Entity<TerminalApp>,
    spec: DialogSpec,
) -> (DialogId, Arc<Mutex<Vec<Feedback>>>) {
    let got: Arc<Mutex<Vec<Feedback>>> = Arc::new(Mutex::new(Vec::new()));
    let id = DialogId::next();
    let port: ReplyPort = {
        let got = got.clone();
        Arc::new(dialog_subsystem::FnReplySink(move |fb: Feedback| {
            got.lock().expect("receipts").push(fb)
        }))
    };
    let vm = cx.update(|c| app.read(c).domains.dialog.vm());
    vm.tell(Show {
        id,
        spec,
        timeout: Duration::from_secs(60),
        reply: port,
    })
    .try_send()
    .expect("show 受理");
    (id, got)
}

fn confirm_spec(tag: &str) -> DialogSpec {
    DialogSpec::Confirm {
        title: format!("确认-{tag}"),
        message: format!("正文-{tag}"),
        default: false,
    }
}

// ---------------- task 5.2: 前台泵取件上屏 / 出槽撤下 ----------------

/// `notice_wake` 按拍取件：`Show` 效果 → 上屏；`Close` 效果（点击回投的
/// 出槽）→ 撤下。服务侧零面板触碰（`advance_clock` 确定性驱动）。
#[gpui::gpui_kit::test]
fn pump_shows_and_closes_notice_overlay_by_effects(cx: &mut TestAppContext) {
    let (handle, app) = open_app(cx);
    assert_eq!(
        cx.update(|c| notice_rows(&app, c)),
        0,
        "起点无条 (零尺寸占位)"
    );
    let texts = render_texts(handle, cx);
    assert!(
        !texts.iter().any(|t| t.contains("泵-")),
        "起点无 notice 文本: {texts:?}"
    );

    // 取件上屏 (长时限 —— 本测盯泵拍, 不被超时钟抢先)
    let (_id, _got) = notify(
        cx,
        &app,
        NoticeSpec::with_timeout(NoticeLevel::Info, "泵-提示", Duration::from_secs(60)),
    );
    drive(cx, |c| notice_rows(&app, c) == 1);
    let texts = render_texts(handle, cx);
    assert!(
        texts.iter().any(|t| t == "泵-提示"),
        "泵拍取件后提示条上屏: {texts:?}"
    );

    // 出槽效果 (点击回投) → 撤下
    let id = cx.update(|c| {
        let view = app.read(c).notice_view.clone();
        let id = view.read(c).rows()[0].id;
        view.update(c, |v, cx| v.click(id, cx));
        id
    });
    drive(cx, |c| notice_rows(&app, c) == 0);
    let texts = render_texts(handle, cx);
    assert!(
        !texts.iter().any(|t| t.contains("泵-")),
        "出槽效果后提示条撤下: {texts:?}"
    );
    assert!(id.0 > 0, "点击回投按 id 点名");
}

// ---------------- task 4.2: 与弹框同屏并存不遮挡 ----------------

/// spec「与弹框同屏并存」：居中 dialog 弹框呈现的同时提示条在右下角上屏 ——
/// 两者 bounds 不相交（不遮挡），弹框仍可交互（确认键照常出回执）。
#[gpui::gpui_kit::test]
fn notice_stack_coexists_with_dialog_overlay(cx: &mut TestAppContext) {
    let (handle, app) = open_app(cx);

    // ① 弹框居中呈现
    let (dialog_id, receipts) = show_dialog(cx, &app, confirm_spec("共存"));
    drive(cx, |c| dialog_open(&app, c));

    // ② 提示条右下角上屏 (同一窗口)
    let (notice_id, feedbacks) = notify(
        cx,
        &app,
        NoticeSpec::with_timeout(NoticeLevel::Error, "共存-提示", Duration::from_secs(60)),
    );
    drive(cx, |c| notice_rows(&app, c) == 1);

    // ③ 同屏: 两段文本都在
    let texts = render_texts(handle, cx);
    for want in ["确认-共存", "正文-共存", "共存-提示"] {
        assert!(
            texts.iter().any(|t| t.contains(want)),
            "同屏并存缺 {want:?}: {texts:?}"
        );
    }

    // ④ bounds: 弹框居中、提示条右下、两者不相交 (不遮挡)
    let placed = cx
        .update_window(handle, |_, window, cx| {
            window.render_frame(cx);
            let vp = window.viewport_size();
            let found = gpui::gpui_kit::base::test_support::texts(window)
                .iter()
                .filter(|t| t.text() == "确认-共存" || t.text() == "共存-提示")
                .map(|t| (t.text().to_string(), t.bounds()))
                .collect::<Vec<_>>();
            (vp, found)
        })
        .expect("render frame");
    let (vp, found) = placed;
    assert_eq!(found.len(), 2, "两段文本 bounds 都取到: {found:?}");
    let dialog_b = found
        .iter()
        .find(|(t, _)| t == "确认-共存")
        .map(|(_, b)| *b)
        .expect("弹框文本 bounds");
    let notice_b = found
        .iter()
        .find(|(t, _)| t == "共存-提示")
        .map(|(_, b)| *b)
        .expect("提示条文本 bounds");

    // 提示条落在右下象限
    assert!(
        notice_b.origin.x > vp.width / 2. && notice_b.origin.y > vp.height / 2.,
        "提示条应在右下角: {notice_b:?}"
    );
    // 弹框文本在左/中区 (居中弹框的标题行不过右下象限)
    assert!(
        dialog_b.origin.y < notice_b.origin.y,
        "弹框在中、提示条在下: dialog={dialog_b:?} notice={notice_b:?}"
    );
    // AABB 不相交
    let disjoint = dialog_b.origin.x + dialog_b.size.width <= notice_b.origin.x
        || notice_b.origin.x + notice_b.size.width <= dialog_b.origin.x
        || dialog_b.origin.y + dialog_b.size.height <= notice_b.origin.y
        || notice_b.origin.y + notice_b.size.height <= dialog_b.origin.y;
    assert!(disjoint, "弹框与提示条不相交: {dialog_b:?} / {notice_b:?}");

    // ⑤ 提示条自身出槽 → 弹框仍在屏 (互不干扰; 提示条点击不被弹框吞掉)
    cx.update(|c| app.read(c).domains.notice.click(notice_id));
    drive(cx, |c| notice_rows(&app, c) == 0);
    assert!(
        cx.update(|c| dialog_open(&app, c)),
        "提示条出槽后弹框仍在屏"
    );
    // 反馈通路独立: 点击消亡的 Clicked 回投发起方记录器
    let deadline = Instant::now() + Duration::from_secs(5);
    loop {
        let n = feedbacks.lock().expect("feedbacks").len();
        if n >= 1 {
            break;
        }
        assert!(Instant::now() < deadline, "提示条反馈未达");
        std::thread::sleep(Duration::from_millis(3));
    }
    assert_eq!(
        feedbacks.lock().expect("feedbacks")[0].kind,
        notice_subsystem::NoticeFeedbackKind::Clicked,
        "点击消亡回投 Clicked"
    );
    assert_eq!(
        feedbacks.lock().expect("feedbacks")[0].id,
        notice_id,
        "反馈点名提示条"
    );

    // ⑥ 弹框保持可交互: 确认键照常出回执 (提示条反馈通路独立)
    let view = cx.update(|c| app.read(c).dialog_view.clone());
    cx.update(|c| view.update(c, |v, cx| v.confirm(cx)));
    let deadline = Instant::now() + Duration::from_secs(5);
    loop {
        let n = receipts.lock().expect("receipts").len();
        if n >= 1 {
            break;
        }
        assert!(Instant::now() < deadline, "弹框回执未达");
        std::thread::sleep(Duration::from_millis(3));
    }
    assert_eq!(
        receipts.lock().expect("receipts")[0].id,
        dialog_id,
        "回执点名弹框"
    );
    drive(cx, |c| !dialog_open(&app, c));
}
