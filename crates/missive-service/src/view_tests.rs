//! `missives` debug 视图渲染契约（task 6.1/6.3）：经窄缝的 fake host 验证
//! 「校验失败不分发 / 成功分发 / 服务拒绝显示」，再用**真实 `MissiveService`**
//! 做 section 级链路验证（创建 → 出现在发布视图；不变量拒绝不留行；
//! 删除级联）。
//!
//! 显式导入、不用 glob —— 防 `gpui_kit::*` 把 `#[test]` 解析到
//! `gpui_kit::test`（lua view_tests 同款教训）。

use std::sync::{Arc, Mutex, MutexGuard};
use std::time::Duration;

use gpui_kit::test::TestWindowExt;
use gpui_kit::{
    AnyWindowHandle, App, AppContext, Bounds, Entity, Point, TestAppContext, WindowBounds,
    WindowOptions, px, size,
};
use service_core::Service;

use super::{MissivesDebugHost, MissivesDebugView};
use crate::contract::{
    KIND_CLAIM, KIND_COMPLETE, KIND_CREATE, KIND_DELETE, KIND_FINALIZE, KIND_OP_REPLY, KIND_UPDATE,
    MissiveInfo, MissiveSnapshot, OpError, OpResult, Status,
};
use crate::ops::ParsedRequest;

fn lock<T>(m: &Mutex<T>) -> MutexGuard<'_, T> {
    m.lock().unwrap_or_else(|p| p.into_inner())
}

/// fake host：记录 dispatch，结果由测试注入。
#[derive(Default)]
struct FakeHost {
    snapshot: Mutex<Option<MissiveSnapshot>>,
    dispatched: Mutex<Vec<ParsedRequest>>,
    result: Mutex<Option<(u64, OpResult)>>,
}

impl FakeHost {
    fn dispatched(&self) -> Vec<ParsedRequest> {
        lock(&self.dispatched).clone()
    }

    fn queue_result(&self, seq: u64, result: OpResult) {
        *lock(&self.result) = Some((seq, result));
    }

    fn set_snapshot(&self, snapshot: MissiveSnapshot) {
        *lock(&self.snapshot) = Some(snapshot);
    }
}

impl MissivesDebugHost for FakeHost {
    fn snapshot(&self, _cx: &App) -> Option<MissiveSnapshot> {
        lock(&self.snapshot).clone()
    }

    fn dispatch(&self, request: ParsedRequest, _cx: &mut App) -> Result<(), String> {
        lock(&self.dispatched).push(request);
        Ok(())
    }

    fn result(&self, _cx: &App) -> Option<(u64, OpResult)> {
        lock(&self.result).clone()
    }
}

fn open_view(
    cx: &mut TestAppContext,
) -> (AnyWindowHandle, Entity<MissivesDebugView>, Arc<FakeHost>) {
    cx.update(gpui_kit::init);
    let host = Arc::new(FakeHost::default());
    let for_view: Arc<dyn MissivesDebugHost> = host.clone();
    let (handle, view) = cx.update(|cx| {
        gpui_kit::open_window(
            WindowOptions {
                window_bounds: Some(WindowBounds::Windowed(Bounds {
                    origin: Point::default(),
                    size: size(px(900.), px(700.)),
                })),
                ..Default::default()
            },
            cx,
            |_window, cx| cx.new(|cx| MissivesDebugView::new(cx, Arc::clone(&for_view))),
        )
        .expect("open view window")
    });
    (handle, view, host)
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

fn set_json(
    handle: AnyWindowHandle,
    view: &Entity<MissivesDebugView>,
    text: &str,
    cx: &mut TestAppContext,
) {
    let text = text.to_string();
    cx.update_window(handle, |_, window, cx| {
        view.update(cx, |view, cx| view.set_input_text(&text, window, cx));
    })
    .expect("set input");
    cx.run_until_parked();
}

fn submit(handle: AnyWindowHandle, view: &Entity<MissivesDebugView>, cx: &mut TestAppContext) {
    cx.update_window(handle, |_, _window, cx| {
        view.update(cx, |view, cx| view.submit(cx));
    })
    .expect("submit");
    cx.run_until_parked();
}

/// 回归：异步回执经 tick 落地 —— 点 Call 后**不需要**重绘/切焦点才看到结果。
#[gpui_kit::test]
fn result_lands_without_a_render_or_focus_change(cx: &mut TestAppContext) {
    let (handle, view, host) = open_view(cx);
    let _ = render_texts(handle, cx);
    set_json(
        handle,
        &view,
        r#"{
            "title": "t",
            "content": "c",
            "from": { "type": "agent", "id": "a" },
            "to": { "type": "user", "id": "u" }
        }"#,
        cx,
    );
    submit(handle, &view, cx);
    host.queue_result(1, Err(OpError::NoWorkspace));

    // 不渲染、不切焦点：只让回执轮询醒来。
    cx.executor().advance_clock(Duration::from_millis(250));
    cx.run_until_parked();
    let (seq, outcome) = cx.update(|cx| {
        let view = view.read(cx);
        (view.last_result_seq, view.outcome.clone())
    });
    assert_eq!(seq, 1, "tick consumed the async reply without a render");
    assert_eq!(outcome, Some(Err(OpError::NoWorkspace)));
}

/// 6.1: 缺必填字段 → 字段级错误就地显示，分发零消息。
#[gpui_kit::test]
fn invalid_input_shows_field_errors_and_dispatches_nothing(cx: &mut TestAppContext) {
    let (handle, view, host) = open_view(cx);
    // 首帧建输入框（模板 = create 的完整示例）。
    let _ = render_texts(handle, cx);
    set_json(handle, &view, r#"{"title":"only a title"}"#, cx);
    submit(handle, &view, cx);
    let texts = render_texts(handle, cx);
    assert!(
        texts.iter().any(|t| t.starts_with("content:")),
        "missing field error names its path: {texts:?}"
    );
    assert!(host.dispatched().is_empty(), "nothing reached the service");
    assert!(
        !texts.iter().any(|t| t.contains("ok:")),
        "no outcome for a rejected-at-validation call"
    );
}

/// 6.1: 合法 JSON → 分发强类型请求；服务拒绝显示为可见错误行。
#[gpui_kit::test]
fn valid_input_dispatches_and_service_rejection_is_visible(cx: &mut TestAppContext) {
    let (handle, view, host) = open_view(cx);
    let _ = render_texts(handle, cx);
    set_json(
        handle,
        &view,
        r#"{
            "title": "t",
            "content": "c",
            "from": { "type": "agent", "id": "a" },
            "to": { "type": "user", "id": "u" }
        }"#,
        cx,
    );
    submit(handle, &view, cx);
    let dispatched = host.dispatched();
    assert_eq!(dispatched.len(), 1, "exactly one dispatch");
    assert!(matches!(dispatched[0], ParsedRequest::Create(_)));

    // 服务拒绝（前驱状态不合法）→ 可见错误行，视图仍无字段错误。
    host.queue_result(
        1,
        Err(OpError::PredecessorNotPhaseDone {
            id: 3,
            status: Status::New,
        }),
    );
    let texts = render_texts(handle, cx);
    assert!(
        texts
            .iter()
            .any(|t| t.starts_with("rejected:") && t.contains("PhaseDone")),
        "service rejection visible: {texts:?}"
    );
    assert!(
        !texts.iter().any(|t| t.starts_with("content:")),
        "field errors cleared on a dispatched call"
    );
}

/// 6.1: 成功后清错误，并展示服务发布的当前视图。
#[gpui_kit::test]
fn success_clears_errors_and_shows_published_view(cx: &mut TestAppContext) {
    let (handle, view, host) = open_view(cx);
    let _ = render_texts(handle, cx);
    // 先制造一个字段错误。
    set_json(handle, &view, r#"{}"#, cx);
    submit(handle, &view, cx);
    let texts = render_texts(handle, cx);
    assert!(texts.iter().any(|t| t.starts_with("title:")));

    let snapshot = MissiveSnapshot {
        missives: vec![MissiveInfo {
            id: 9,
            title: "created".into(),
            content: "c".into(),
            from: crate::contract::Actor {
                kind: crate::contract::ActorType::Agent,
                id: "a".into(),
            },
            to: crate::contract::Actor {
                kind: crate::contract::ActorType::User,
                id: "u".into(),
            },
            status: Status::New,
            solution: None,
            project: None,
            prev: None,
            created_at: 1,
            updated_at: 1,
        }],
        finished: Vec::new(),
        generation: 1,
    };
    host.set_snapshot(snapshot.clone());
    host.queue_result(1, Ok(snapshot));
    let texts = render_texts(handle, cx);
    assert!(
        texts.iter().any(|t| t == "active=1"),
        "count row: {texts:?}"
    );
    assert!(
        texts.iter().any(|t| t.contains("9 new a -> u")),
        "published missive row: {texts:?}"
    );
    assert!(
        texts.iter().any(|t| t.starts_with("ok:")),
        "success outcome: {texts:?}"
    );
}

// ---------- 6.3: section 级链路（真实服务 + 真实 SQLite） ----------

/// 真实服务宿主：dispatch 同步驱动服务（阻塞池由测试驱动），结果供视图读。
struct ServiceHost {
    svc: Mutex<crate::service::MissiveService>,
    msg: Arc<crate::testkit::TestMessaging>,
    snapshot: Mutex<Option<MissiveSnapshot>>,
    result: Mutex<Option<(u64, OpResult)>>,
    seq: Mutex<u64>,
}

fn settle(svc: &mut crate::service::MissiveService, msg: &crate::testkit::TestMessaging) {
    for _ in 0..8 {
        let ran = msg.run_spawned();
        let tells = msg.take_kinds(&[
            crate::contract::KIND_STORE_DONE,
            crate::contract::KIND_WORKSPACE_OPENED,
        ]);
        if tells.is_empty() && ran == 0 {
            break;
        }
        for env in tells {
            drop(svc.handle(env));
        }
    }
}

impl ServiceHost {
    fn new() -> Self {
        let (ctx, msg) = crate::testkit::test_ctx(41);
        let mut svc = crate::service::MissiveService::new(ctx);
        svc.install_store(Box::new(
            crate::store::sqlite::SqliteStore::open_in_memory().expect("memory db"),
        ));
        Self {
            svc: Mutex::new(svc),
            msg,
            snapshot: Mutex::new(None),
            result: Mutex::new(None),
            seq: Mutex::new(0),
        }
    }

    fn run<T: std::any::Any + Send + Sync>(&self, kind: &'static str, payload: T) {
        let mut svc = lock(&self.svc);
        self.msg.take_kinds(&[KIND_OP_REPLY]);
        drop(svc.handle(crate::testkit::ask_env(kind, payload)));
        settle(&mut svc, &self.msg);
        let replies = self.msg.take_kinds(&[KIND_OP_REPLY]);
        let result = replies
            .first()
            .and_then(|env| env.downcast::<OpResult>().ok().cloned())
            .unwrap_or(Err(OpError::Store("missing reply".into())));
        if let Ok(snapshot) = &result {
            *lock(&self.snapshot) = Some(snapshot.clone());
        }
        let mut seq = lock(&self.seq);
        *seq += 1;
        *lock(&self.result) = Some((*seq, result));
    }
}

impl MissivesDebugHost for ServiceHost {
    fn snapshot(&self, _cx: &App) -> Option<MissiveSnapshot> {
        lock(&self.snapshot).clone()
    }

    fn dispatch(&self, request: ParsedRequest, _cx: &mut App) -> Result<(), String> {
        match request {
            ParsedRequest::Create(req) => self.run(KIND_CREATE, req),
            ParsedRequest::Update(req) => self.run(KIND_UPDATE, req),
            ParsedRequest::Claim(req) => self.run(KIND_CLAIM, req),
            ParsedRequest::Complete(req) => self.run(KIND_COMPLETE, req),
            ParsedRequest::Finalize(req) => self.run(KIND_FINALIZE, req),
            ParsedRequest::Delete(req) => self.run(KIND_DELETE, req),
        }
        Ok(())
    }

    fn result(&self, _cx: &App) -> Option<(u64, OpResult)> {
        lock(&self.result).clone()
    }
}

fn open_service_view(
    cx: &mut TestAppContext,
) -> (AnyWindowHandle, Entity<MissivesDebugView>, Arc<ServiceHost>) {
    cx.update(gpui_kit::init);
    let host = Arc::new(ServiceHost::new());
    let for_view: Arc<dyn MissivesDebugHost> = host.clone();
    let (handle, view) = cx.update(|cx| {
        gpui_kit::open_window(
            WindowOptions {
                window_bounds: Some(WindowBounds::Windowed(Bounds {
                    origin: Point::default(),
                    size: size(px(900.), px(700.)),
                })),
                ..Default::default()
            },
            cx,
            |_window, cx| cx.new(|cx| MissivesDebugView::new(cx, Arc::clone(&for_view))),
        )
        .expect("open view window")
    });
    (handle, view, host)
}

fn select_op(
    handle: AnyWindowHandle,
    view: &Entity<MissivesDebugView>,
    op: &str,
    cx: &mut TestAppContext,
) {
    let index = crate::ops::op_specs()
        .iter()
        .position(|spec| spec.op == op)
        .expect("known op");
    cx.update_window(handle, |_, window, cx| {
        view.update(cx, |view, cx| view.select_op(index, window, cx));
    })
    .expect("select op");
    cx.run_until_parked();
}

/// 6.3: 通过 section 创建 → 出现在发布视图；不变量拒绝不留行；删除级联后
/// 旧前驱确已消失。
#[gpui_kit::test]
fn section_manages_missives_through_the_validated_path(cx: &mut TestAppContext) {
    let (handle, view, _host) = open_service_view(cx);
    let _ = render_texts(handle, cx);

    // ---- create（无前驱）→ 发布视图出现新书信 ----
    set_json(
        handle,
        &view,
        r#"{
            "title": "first",
            "content": "c",
            "from": { "type": "agent", "id": "agent-1" },
            "to": { "type": "user", "id": "operator" }
        }"#,
        cx,
    );
    submit(handle, &view, cx);
    let texts = render_texts(handle, cx);
    assert!(texts.iter().any(|t| t == "active=1"), "{texts:?}");
    assert!(
        texts
            .iter()
            .any(|t| t.contains("1 new agent-1 -> operator"))
    );

    // ---- 前驱仍在 new 的 create → 服务拒绝，且没有新行 ----
    select_op(handle, &view, KIND_CREATE, cx);
    set_json(
        handle,
        &view,
        r#"{
            "title": "too early",
            "content": "c",
            "from": { "type": "agent", "id": "agent-1" },
            "to": { "type": "user", "id": "operator" },
            "prev": 1
        }"#,
        cx,
    );
    submit(handle, &view, cx);
    let texts = render_texts(handle, cx);
    assert!(
        texts
            .iter()
            .any(|t| t.starts_with("rejected:") && t.contains("not PhaseDone")),
        "{texts:?}"
    );
    assert!(texts.iter().any(|t| t == "active=1"), "no extra row");

    // ---- 走完整链：complete 1 → create 2 → complete 2 → finalize 2 ----
    select_op(handle, &view, KIND_COMPLETE, cx);
    set_json(handle, &view, r#"{ "id": 1 }"#, cx);
    submit(handle, &view, cx);

    select_op(handle, &view, KIND_CREATE, cx);
    set_json(
        handle,
        &view,
        r#"{
            "title": "second",
            "content": "c",
            "from": { "type": "agent", "id": "agent-1" },
            "to": { "type": "user", "id": "operator" },
            "prev": 1
        }"#,
        cx,
    );
    submit(handle, &view, cx);

    select_op(handle, &view, KIND_COMPLETE, cx);
    set_json(handle, &view, r#"{ "id": 2 }"#, cx);
    submit(handle, &view, cx);

    select_op(handle, &view, KIND_FINALIZE, cx);
    set_json(handle, &view, r#"{ "id": 2 }"#, cx);
    submit(handle, &view, cx);
    let texts = render_texts(handle, cx);
    assert!(
        texts.iter().any(|t| t.starts_with("ok:")),
        "finalize accepted: {texts:?}"
    );

    // ---- 删除 Done 尾 → 整条链消失（旧前驱再作 prev 必须 missing） ----
    select_op(handle, &view, KIND_DELETE, cx);
    set_json(handle, &view, r#"{ "id": 2 }"#, cx);
    submit(handle, &view, cx);
    let texts = render_texts(handle, cx);
    assert!(texts.iter().any(|t| t == "active=0"), "{texts:?}");

    select_op(handle, &view, KIND_CREATE, cx);
    set_json(
        handle,
        &view,
        r#"{
            "title": "after delete",
            "content": "c",
            "from": { "type": "agent", "id": "agent-1" },
            "to": { "type": "user", "id": "operator" },
            "prev": 1
        }"#,
        cx,
    );
    submit(handle, &view, cx);
    let texts = render_texts(handle, cx);
    assert!(
        texts
            .iter()
            .any(|t| t.starts_with("rejected:") && t.contains("predecessor 1 not found")),
        "chain really deleted: {texts:?}"
    );
}
