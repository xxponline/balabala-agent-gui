//! view 块自足冒烟（change `align-dialog-crate` task 3.3；cpp/detail-content
//! 先例）：**以 `DialogView` 为根开窗，不需要 `宿主根实体`** —— 证明面板
//! 离开 bin 可活（构造期注入 `DialogDomain`，效果由测试直取直送，零泵）。
//!
//! 覆盖三型渲染锚点（Confirm/Input/Notice）与答复通路（确认/取消=默认反馈/
//! 输入框提交带 Confirm 判决/通知框 dismiss 无回执），全程零原生窗口。

use std::sync::{Arc, Mutex, OnceLock};
use std::time::{Duration, Instant};

use gpui::gpui_kit::test::TestWindowExt;
use gpui::gpui_kit::{
    AnyWindowHandle, AppContext, Bounds, Entity, Point, TestAppContext, WindowBounds,
    WindowOptions, px, size,
};

use super::DialogView;
use crate::contract::{
    Answer, DialogId, DialogSpec, Effect, Feedback, FnReplySink, InputDecision, ReplyPort, Show,
};
use crate::vm::DialogDomain;

// ---------------- 样板 ----------------

/// 测试静态 runtime（GUI 测试线程不在 tokio 上下文；detail-content view
/// 测试同款惰性自持）。
fn test_domain() -> DialogDomain {
    static RT: OnceLock<app_core::tokio::runtime::Runtime> = OnceLock::new();
    let rt = RT.get_or_init(|| {
        app_core::tokio::runtime::Builder::new_multi_thread()
            .worker_threads(1)
            .enable_all()
            .thread_name("dialog-view-test")
            .build()
            .expect("dialog view test runtime")
    });
    DialogDomain::spawn(rt.handle())
}

type Receipts = Arc<Mutex<Vec<Feedback>>>;

fn receipts() -> Receipts {
    Arc::new(Mutex::new(Vec::new()))
}

fn recorded(got: &Receipts) -> Vec<Feedback> {
    got.lock().expect("receipts poisoned").clone()
}

/// 直投 `Show`（回执落记录器）。
fn show(dom: &DialogDomain, spec: DialogSpec, timeout: Duration, got: &Receipts) -> DialogId {
    let id = DialogId::next();
    let got = got.clone();
    let port: ReplyPort = Arc::new(FnReplySink(move |fb: Feedback| {
        got.lock().expect("receipts poisoned").push(fb);
    }));
    dom.vm()
        .tell(Show {
            id,
            spec,
            timeout,
            reply: port,
        })
        .try_send()
        .expect("show 受理");
    id
}

/// 等回执条数达标（真实线程投递 —— 墙钟轮询）。
fn wait_receipts(got: &Receipts, n: usize) -> Vec<Feedback> {
    let deadline = Instant::now() + Duration::from_secs(5);
    loop {
        let r = recorded(got);
        if r.len() >= n {
            return r;
        }
        assert!(Instant::now() < deadline, "回执未达 {n} 条: {r:?}");
        std::thread::sleep(Duration::from_millis(3));
    }
}

/// 以 view 为根开窗。
fn open_view(cx: &mut TestAppContext, dom: DialogDomain) -> (AnyWindowHandle, Entity<DialogView>) {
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
            |_window, cx| cx.new(|_cx| DialogView::new(dom)),
        )
        .expect("open dialog view window")
    });
    cx.run_until_parked();
    (handle, view)
}

/// 取队列里的 `Open` 效果（测试即泵：直取直送 view）。
fn take_open(dom: &DialogDomain, id: DialogId) -> DialogSpec {
    let deadline = Instant::now() + Duration::from_secs(5);
    loop {
        for e in dom.take_effects() {
            if let Effect::Open { id: got, spec } = e
                && got == id
            {
                return spec;
            }
        }
        assert!(Instant::now() < deadline, "Open 效果未达: {id}");
        std::thread::sleep(Duration::from_millis(3));
    }
}

/// 渲染一帧并取全部 `test_text`。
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

// ---------------- 三型渲染 + 答复通路 ----------------

/// Confirm 型：标题/正文/取消·确认两键上屏；「确认」→ `Confirm(true)`。
#[gpui::gpui_kit::test]
fn confirm_view_renders_and_confirm_delivers(cx: &mut TestAppContext) {
    let dom = test_domain();
    let got = receipts();
    let (handle, view) = open_view(cx, dom.clone());
    let spec = DialogSpec::Confirm {
        title: "确认-c".into(),
        message: "正文-c".into(),
        default: false,
    };
    let id = show(&dom, spec, Duration::from_secs(60), &got);
    let spec = take_open(&dom, id);
    cx.update(|c| view.update(c, |v, cx| v.open(id, spec, cx)));

    let texts = render_texts(handle, cx);
    for want in ["确认-c", "正文-c", "取消", "确认"] {
        assert!(
            texts.iter().any(|t| t == want || t.contains(want)),
            "Confirm 要素缺 {want:?}: {texts:?}"
        );
    }

    cx.update(|c| view.update(c, |v, cx| v.confirm(cx)));
    let r = wait_receipts(&got, 1);
    assert_eq!(r[0].id, id, "回执点名本框");
    assert_eq!(r[0].answer, Answer::Confirm(true), "确认 = Confirm(true)");
}

/// 取消 = 该框型默认反馈经同一回执（与超时不可区分）。
#[gpui::gpui_kit::test]
fn cancel_sends_spec_default_receipt(cx: &mut TestAppContext) {
    let dom = test_domain();
    let got = receipts();
    let (handle, view) = open_view(cx, dom.clone());
    let spec = DialogSpec::Confirm {
        title: "确认-d".into(),
        message: "正文-d".into(),
        default: true,
    };
    let id = show(&dom, spec, Duration::from_secs(60), &got);
    let spec = take_open(&dom, id);
    cx.update(|c| view.update(c, |v, cx| v.open(id, spec, cx)));
    render_texts(handle, cx);

    cx.update(|c| view.update(c, |v, cx| v.cancel(cx)));
    let r = wait_receipts(&got, 1);
    assert_eq!(r[0].answer, Answer::Confirm(true), "取消 = 发起时默认值");
}

/// Input 型：`prefill` 仅预填（非回执值）；「确定」发 `{Confirm, Some(原文)}`。
#[gpui::gpui_kit::test]
fn input_view_prefills_and_submit_delivers_text(cx: &mut TestAppContext) {
    let dom = test_domain();
    let got = receipts();
    let (handle, view) = open_view(cx, dom.clone());
    let spec = DialogSpec::Input {
        title: "输入-i".into(),
        message: "正文-i".into(),
        prefill: "orig".into(),
    };
    let id = show(&dom, spec, Duration::from_secs(60), &got);
    let spec = take_open(&dom, id);
    cx.update(|c| view.update(c, |v, cx| v.open(id, spec, cx)));

    let texts = render_texts(handle, cx);
    for want in ["输入-i", "正文-i", "确定"] {
        assert!(
            texts.iter().any(|t| t.contains(want)),
            "Input 要素缺 {want:?}: {texts:?}"
        );
    }
    assert_eq!(
        cx.update(|c| view.read(c).input_value(c)).as_deref(),
        Some("orig"),
        "prefill 预填输入框"
    );

    cx.update_window(handle, |_, window, cx| {
        view.update(cx, |v, cx| v.set_input("fresh", window, cx));
    })
    .expect("set input");
    cx.run_until_parked();
    assert_eq!(
        cx.update(|c| view.read(c).input_value(c)).as_deref(),
        Some("fresh"),
        "注入文本生效"
    );

    cx.update(|c| view.update(c, |v, cx| v.submit(cx)));
    let r = wait_receipts(&got, 1);
    assert_eq!(
        r[0].answer,
        Answer::Input {
            decision: InputDecision::Confirm,
            value: Some("fresh".into()),
        },
        "确定 = {{Confirm, Some(当前文本)}}"
    );
}

/// Input 型：取消得 `{Cancel, None}` —— 不回传预填文本。
#[gpui::gpui_kit::test]
fn input_cancel_delivers_cancel_without_prefill(cx: &mut TestAppContext) {
    let dom = test_domain();
    let got = receipts();
    let (handle, view) = open_view(cx, dom.clone());
    let spec = DialogSpec::Input {
        title: "输入-c".into(),
        message: "正文-c".into(),
        prefill: "orig".into(),
    };
    let id = show(&dom, spec, Duration::from_secs(60), &got);
    let spec = take_open(&dom, id);
    cx.update(|c| view.update(c, |v, cx| v.open(id, spec, cx)));
    render_texts(handle, cx);

    cx.update(|c| view.update(c, |v, cx| v.cancel(cx)));
    let r = wait_receipts(&got, 1);
    assert_eq!(
        r[0].answer,
        Answer::Input {
            decision: InputDecision::Cancel,
            value: None,
        },
        "取消 = {{Cancel, None}}，不是预填文本 orig"
    );
}

/// Input 型：清空后「确定」原样发 `{Confirm, Some("")}`（折 None 归发起方）。
#[gpui::gpui_kit::test]
fn input_empty_confirm_passes_raw_empty_text(cx: &mut TestAppContext) {
    let dom = test_domain();
    let got = receipts();
    let (handle, view) = open_view(cx, dom.clone());
    let spec = DialogSpec::Input {
        title: "输入-e".into(),
        message: "正文-e".into(),
        prefill: "orig".into(),
    };
    let id = show(&dom, spec, Duration::from_secs(60), &got);
    let spec = take_open(&dom, id);
    cx.update(|c| view.update(c, |v, cx| v.open(id, spec, cx)));
    render_texts(handle, cx);

    cx.update_window(handle, |_, window, cx| {
        view.update(cx, |v, cx| v.set_input("", window, cx));
    })
    .expect("clear input");
    cx.run_until_parked();
    cx.update(|c| view.update(c, |v, cx| v.submit(cx)));
    let r = wait_receipts(&got, 1);
    assert_eq!(
        r[0].answer,
        Answer::Input {
            decision: InputDecision::Confirm,
            value: Some(String::new()),
        },
        "空提交仍带 Confirm 判决，原文交给发起方规范化"
    );
}

/// Notice 型：只有关闭键（无取消/确认）；dismiss 无回执、出队开下一框。
#[gpui::gpui_kit::test]
fn notice_view_dismisses_without_receipt(cx: &mut TestAppContext) {
    let dom = test_domain();
    let got = receipts();
    let (handle, view) = open_view(cx, dom.clone());
    let spec = DialogSpec::NoticeError {
        title: "通知-n".into(),
        message: "正文-n".into(),
    };
    let id = show(&dom, spec, Duration::from_secs(60), &got);
    let spec = take_open(&dom, id);
    cx.update(|c| view.update(c, |v, cx| v.open(id, spec, cx)));

    let texts = render_texts(handle, cx);
    for want in ["通知-n", "正文-n", "关闭"] {
        assert!(
            texts.iter().any(|t| t.contains(want)),
            "Notice 要素缺 {want:?}: {texts:?}"
        );
    }
    assert!(
        !texts
            .iter()
            .any(|t| t == "取消" || t == "确定" || t == "确认"),
        "通知框不该有反馈键: {texts:?}"
    );

    cx.update(|c| view.update(c, |v, cx| v.cancel(cx)));
    // 无回执：Close 效果落地 + view 关框（按 id 匹配）
    let deadline = Instant::now() + Duration::from_secs(5);
    loop {
        let effs = dom.take_effects();
        if effs
            .iter()
            .any(|e| matches!(e, Effect::Close { id: c } if *c == id))
        {
            break;
        }
        assert!(Instant::now() < deadline, "Close 效果未达");
        std::thread::sleep(Duration::from_millis(3));
    }
    cx.update(|c| view.update(c, |v, cx| v.close(id, cx)));
    cx.run_until_parked();
    assert!(recorded(&got).is_empty(), "通知框 dismiss 不产生回执");
    assert!(!cx.update(|c| view.read(c).is_open()), "关框后 view 空");
}

/// 迟到 `Close`（id 对不上）不误关当前框（view 侧按 id 匹配契约）。
#[gpui::gpui_kit::test]
fn stale_close_does_not_dismiss_newer_frame(cx: &mut TestAppContext) {
    let dom = test_domain();
    let got = receipts();
    let (_handle, view) = open_view(cx, dom.clone());
    let spec = DialogSpec::NoticeError {
        title: "通知-s".into(),
        message: "正文-s".into(),
    };
    let id = show(&dom, spec, Duration::from_secs(60), &got);
    let spec = take_open(&dom, id);
    cx.update(|c| view.update(c, |v, cx| v.open(id, spec, cx)));

    let stale = DialogId(id.0 + 999);
    cx.update(|c| view.update(c, |v, cx| v.close(stale, cx)));
    assert!(
        cx.update(|c| view.read(c).is_open()),
        "迟到 Close 不得误关当前框"
    );

    // 真的关闭该 id 才生效
    cx.update(|c| view.update(c, |v, cx| v.close(id, cx)));
    assert!(!cx.update(|c| view.read(c).is_open()), "id 匹配关闭生效");
}

/// Select 型（change `iterate-handoff-forward-dialog` 2.2/2.3）：只显示
/// label 不显示隐藏 id；未选中时确认不生效且不关框；选中后确认回执
/// `{Confirm, Some(id)}`；取消回执 `{Cancel, None}`。
#[gpui::gpui_kit::test]
fn select_renders_labels_and_confirm_returns_hidden_id(cx: &mut TestAppContext) {
    let dom = test_domain();
    let got = receipts();
    let (handle, view) = open_view(cx, dom.clone());
    let spec = DialogSpec::Select {
        title: "选择目标".into(),
        message: "挑一个会话".into(),
        options: vec![
            crate::contract::DialogOption {
                id: "hidden-a".into(),
                label: "后端重构".into(),
            },
            crate::contract::DialogOption {
                id: "hidden-b".into(),
                label: "foo/pi-2".into(),
            },
        ],
    };
    let id = show(&dom, spec, Duration::from_secs(60), &got);
    let spec = take_open(&dom, id);
    cx.update(|c| view.update(c, |v, cx| v.open(id, spec, cx)));

    let texts = render_texts(handle, cx);
    for want in [
        "选择目标",
        "挑一个会话",
        "后端重构",
        "foo/pi-2",
        "取消",
        "确认",
    ] {
        assert!(
            texts.iter().any(|t| t.contains(want)),
            "缺 {want:?}: {texts:?}"
        );
    }
    assert!(
        !texts
            .iter()
            .any(|t| t.contains("hidden-a") || t.contains("hidden-b")),
        "隐藏 id 不得呈现: {texts:?}"
    );

    // 未选中点确认：不产生回执、不关框
    cx.update(|c| view.update(c, |v, cx| v.confirm(cx)));
    cx.run_until_parked();
    assert!(recorded(&got).is_empty(), "未选中确认不得产生回执");
    assert!(cx.update(|c| view.read(c).is_open()), "未选中确认不得关框");

    // 选中第二项（隐藏 id）→ 确认 → {Confirm, Some(id)}
    cx.update(|c| view.update(c, |v, cx| v.select("hidden-b", cx)));
    cx.run_until_parked();
    cx.update(|c| view.update(c, |v, cx| v.confirm(cx)));
    let r = wait_receipts(&got, 1);
    assert_eq!(
        r[0].answer,
        Answer::Select {
            decision: InputDecision::Confirm,
            id: Some("hidden-b".into()),
        },
        "确认携带选中项隐藏 id"
    );

    // 取消 → {Cancel, None}
    let spec = DialogSpec::Select {
        title: "再选".into(),
        message: "m".into(),
        options: vec![crate::contract::DialogOption {
            id: "hidden-c".into(),
            label: "C".into(),
        }],
    };
    let id2 = show(&dom, spec, Duration::from_secs(60), &got);
    let spec2 = take_open(&dom, id2);
    cx.update(|c| view.update(c, |v, cx| v.open(id2, spec2, cx)));
    cx.update(|c| view.update(c, |v, cx| v.cancel(cx)));
    let r = wait_receipts(&got, 2);
    assert_eq!(
        r[1].answer,
        Answer::Select {
            decision: InputDecision::Cancel,
            id: None,
        },
        "取消返回 {{Cancel, 无标识}}"
    );
}

/// NoticeError 型（change `migrate-notice-to-notice-subsystem` 1.2）：
/// 级别由变体名承担，级别词面不再上屏；标题/正文/关闭键照常渲染。
#[gpui::gpui_kit::test]
fn notice_error_renders_without_level_word(cx: &mut TestAppContext) {
    let dom = test_domain();
    let got = receipts();
    let (handle, view) = open_view(cx, dom.clone());
    let spec = DialogSpec::NoticeError {
        title: "出错了".into(),
        message: "查询失败".into(),
    };
    let id = show(&dom, spec, Duration::from_secs(60), &got);
    let spec = take_open(&dom, id);
    cx.update(|c| view.update(c, |v, cx| v.open(id, spec, cx)));
    let texts = render_texts(handle, cx);
    for want in ["出错了", "查询失败", "关闭"] {
        assert!(
            texts.iter().any(|t| t.contains(want)),
            "NoticeError 要素缺 {want:?}: {texts:?}"
        );
    }
    for level in ["info", "warning", "error"] {
        assert!(
            !texts.iter().any(|t| t == level),
            "级别词面已退出 dialog 词汇: {texts:?}"
        );
    }
}
