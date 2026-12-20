//! dialog overlay 契约（change `add-dialog-module` tasks 5.1/5.2/5.3）：
//! 三型渲染 / 输入注入 / 按钮产出 / 前台泵「取件开框·赢家关框」/ 端到端
//! 回执对账。
//!
//! **零原生窗口**（spec「测试中不依赖原生对话框」）：观察面 = `test_text`
//! 锚点 + 共享效果队列 + 回执记录器；泵拍用 `advance_clock` 确定性驱动
//! （asset wake 同款模板 —— 真实线程上的 actor 落效果另给墙钟）。

use std::path::PathBuf;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use dialog_subsystem::{
    Answer, DialogClient, DialogId, DialogSpec, Feedback, FnReplySink, InputDecision, ReplyPort,
    Show,
};
use gpui::gpui_kit::test::TestWindowExt;
use gpui::gpui_kit::{AnyWindowHandle, App, AppContext, Entity, TestAppContext};
use app_core::kameo::actor::{Actor, ActorRef, PreparedActor};
use app_core::kameo::error::Infallible;
use app_core::kameo::mailbox;
use app_core::kameo::message::{Context, Message};

use agent_subsystem::contract::SessionId;
use crate::app::{DIALOG_WAKE_INTERVAL_MS, TerminalApp};
use crate::view::test_kit::open_app;

// ---------------- 样板 ----------------

/// overlay 是否在呈现。
fn overlay_open(app: &Entity<TerminalApp>, c: &mut App) -> bool {
    let view = app.read(c).dialog_view.clone();
    view.read(c).is_open()
}

/// 推进虚拟时钟驱动 `dialog_wake` 泵，直到谓词成立。
///
/// 效果由**真实线程**上的 `DialogVM` 落进队列，所以每拍先 `advance_clock`
/// + `run_until_parked`（跑泵），不成立就让出 3ms 墙钟再试。
fn drive(cx: &mut TestAppContext, pred: impl Fn(&mut App) -> bool) {
    let deadline = Instant::now() + Duration::from_secs(5);
    loop {
        cx.executor()
            .advance_clock(Duration::from_millis(DIALOG_WAKE_INTERVAL_MS + 5));
        cx.run_until_parked();
        if cx.update(|c| pred(c)) {
            return;
        }
        assert!(Instant::now() < deadline, "泵拍未达预期状态");
        std::thread::sleep(Duration::from_millis(3));
    }
}

/// 渲染一帧并取全部 `test_text`（general_tests 同款）。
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

/// 取 overlay 实体（拆两次 update —— 避免同租约内嵌套借用）。
fn view_of(cx: &mut TestAppContext, app: &Entity<TerminalApp>) -> Entity<crate::view::dialog::DialogView> {
    cx.update(|c| app.read(c).dialog_view.clone())
}

/// 直投一条 `Show`（回执落记录器）—— 返回 `(弹框 id, 回执记录器)`。
fn show(
    cx: &mut TestAppContext,
    app: &Entity<TerminalApp>,
    spec: DialogSpec,
    timeout: Duration,
) -> (DialogId, Arc<Mutex<Vec<Feedback>>>) {
    let got: Arc<Mutex<Vec<Feedback>>> = Arc::new(Mutex::new(Vec::new()));
    let id = DialogId::next();
    let port: ReplyPort = {
        let got = got.clone();
        Arc::new(FnReplySink(move |fb: Feedback| {
            got.lock().expect("receipts").push(fb)
        }))
    };
    let vm = cx.update(|c| app.read(c).domains.dialog.vm());
    vm.tell(Show {
        id,
        spec,
        timeout,
        reply: port,
    })
    .try_send()
    .expect("show 受理");
    (id, got)
}

fn recorded(got: &Arc<Mutex<Vec<Feedback>>>) -> Vec<Feedback> {
    got.lock().expect("receipts").clone()
}

/// 等效果入队（只读积压计数 —— **不取件**，留给泵走拍）。
fn wait_pending(cx: &mut TestAppContext, app: &Entity<TerminalApp>, min: usize) {
    let deadline = Instant::now() + Duration::from_secs(5);
    loop {
        let p = cx.update(|c| app.read(c).domains.dialog.pending_effects());
        if p >= min {
            return;
        }
        assert!(Instant::now() < deadline, "效果未入队 (积压 {p} < {min})");
        std::thread::sleep(Duration::from_millis(3));
    }
}

/// 等回执条数达标（真实线程投递 —— 墙钟轮询）。
fn wait_receipts(got: &Arc<Mutex<Vec<Feedback>>>, n: usize) -> Vec<Feedback> {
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

fn confirm_spec(tag: &str) -> DialogSpec {
    DialogSpec::Confirm {
        title: format!("确认-{tag}"),
        message: format!("正文-{tag}"),
        default: false,
    }
}

fn input_spec(tag: &str, prefill: &str) -> DialogSpec {
    DialogSpec::Input {
        title: format!("输入-{tag}"),
        message: format!("正文-{tag}"),
        prefill: prefill.to_string(),
    }
}

fn notice_spec(tag: &str) -> DialogSpec {
    DialogSpec::NoticeError {
        title: format!("通知-{tag}"),
        message: format!("正文-{tag}"),
    }
}

// ---------------- task 5.1: 三型渲染 / 输入注入 / 按钮产出 ----------------

/// Confirm 型：标题/正文/取消·确认两键上屏；「确认」按钮产出
/// `Answer::Confirm(true)` 回执（无原生窗口）。
#[gpui::gpui_kit::test]
fn confirm_overlay_renders_and_confirm_button_delivers(cx: &mut TestAppContext) {
    let (handle, app) = open_app(cx);
    let (id, got) = show(cx, &app, confirm_spec("c"), Duration::from_secs(60));
    drive(cx, |c| overlay_open(&app, c));

    let texts = render_texts(handle, cx);
    for want in ["确认-c", "正文-c", "取消", "确认"] {
        assert!(
            texts.iter().any(|t| t == want || t.contains(want)),
            "Confirm 三要素缺 {want:?}: {texts:?}"
        );
    }

    // 确认按钮产出 (走 view 缝, 不模拟命中测试 —— 缝本身即契约面)
    let view = view_of(cx, &app);
    cx.update(|c| view.update(c, |v, cx| v.confirm(cx)));
    let r = wait_receipts(&got, 1);
    assert_eq!(r[0].id, id, "回执点名本框");
    assert_eq!(r[0].answer, Answer::Confirm(true), "确认 = Confirm(true)");
}

/// Input 型：`prefill` 预填；注入文本后「确定」发 `{Confirm, Some(原文)}`。
#[gpui::gpui_kit::test]
fn input_overlay_prefills_and_submit_delivers_text(cx: &mut TestAppContext) {
    let (handle, app) = open_app(cx);
    let (id, got) = show(cx, &app, input_spec("i", "orig"), Duration::from_secs(60));
    drive(cx, |c| overlay_open(&app, c));

    let texts = render_texts(handle, cx);
    for want in ["输入-i", "正文-i", "确定"] {
        assert!(
            texts.iter().any(|t| t.contains(want)),
            "Input 要素缺 {want:?}: {texts:?}"
        );
    }

    // prefill 预填
    let view = view_of(cx, &app);
    assert_eq!(
        cx.update(|c| view.read(c).input_value(c)).as_deref(),
        Some("orig"),
        "prefill 预填输入框"
    );

    // 输入注入 + 提交
    cx.update_window(handle, |_, window, cx| {
        view.update(cx, |v, cx| v.set_input("fresh", window, cx));
    })
    .expect("set input");
    cx.run_until_parked();
    assert_eq!(
        cx.update(|c| view.read(c).input_value(c)).as_deref(),
        Some("fresh"),
        "注入生效"
    );
    cx.update(|c| view.update(c, |v, cx| v.submit(cx)));

    let r = wait_receipts(&got, 1);
    assert_eq!(r[0].id, id);
    assert_eq!(
        r[0].answer,
        Answer::Input {
            decision: InputDecision::Confirm,
            value: Some("fresh".into()),
        },
        "提交 = {{Confirm, Some(当前文本)}}"
    );
}

/// Notice 型：只有「关闭」；dismiss = **无回执** + 关框出队（spec「通知框
/// 无回执」）。
#[gpui::gpui_kit::test]
fn notice_overlay_dismiss_dequeues_without_receipt(cx: &mut TestAppContext) {
    let (handle, app) = open_app(cx);
    // 长超时 —— 本测盯人工 dismiss, 不被超时钟抢先 (超时臂在 vm 测)
    let (_id, got) = show(cx, &app, notice_spec("n"), Duration::from_secs(60));
    drive(cx, |c| overlay_open(&app, c));

    let texts = render_texts(handle, cx);
    assert!(
        texts.iter().any(|t| t.contains("通知-n")),
        "通知标题上屏: {texts:?}"
    );
    assert!(
        texts.iter().any(|t| t.contains("关闭")),
        "通知框只有关闭键: {texts:?}"
    );
    assert!(
        !texts.iter().any(|t| t.contains("确认")),
        "通知框无确认键: {texts:?}"
    );

    let view = view_of(cx, &app);
    cx.update(|c| view.update(c, |v, cx| v.cancel(cx)));
    // 泵未走拍前先断言 VM 已落效果 (Close) —— 取走会让泵无件可关, 故只
    // 读积压计数 (泵此刻停在下一拍的 timer 上, 不会抢件)。
    wait_pending(cx, &app, 1);
    drive(cx, |c| !overlay_open(&app, c));
    assert!(recorded(&got).is_empty(), "通知框 dismiss 全程零回执");
}

/// 反馈框「取消」= **该框型的默认反馈经同一回执**（design D6 ——
/// 与超时兜底不可区分）。
#[gpui::gpui_kit::test]
fn cancel_button_delivers_default_answer(cx: &mut TestAppContext) {
    let (_handle, app) = open_app(cx);
    let (id, got) = show(cx, &app, confirm_spec("x"), Duration::from_secs(60));
    drive(cx, |c| overlay_open(&app, c));

    let view = view_of(cx, &app);
    cx.update(|c| view.update(c, |v, cx| v.cancel(cx)));

    let r = wait_receipts(&got, 1);
    assert_eq!(r[0].id, id);
    assert_eq!(
        r[0].answer,
        Answer::Confirm(false),
        "取消送确认框默认值 (spec: 取消即默认反馈)"
    );
}

/// 输入框「取消」= `{Cancel, None}` —— 预填文本不是回执值。
#[gpui::gpui_kit::test]
fn input_cancel_button_delivers_cancel_none(cx: &mut TestAppContext) {
    let (_handle, app) = open_app(cx);
    let (id, got) = show(cx, &app, input_spec("cx", "orig"), Duration::from_secs(60));
    drive(cx, |c| overlay_open(&app, c));

    let view = view_of(cx, &app);
    cx.update(|c| view.update(c, |v, cx| v.cancel(cx)));

    let r = wait_receipts(&got, 1);
    assert_eq!(r[0].id, id);
    assert_eq!(
        r[0].answer,
        Answer::Input {
            decision: InputDecision::Cancel,
            value: None,
        },
        "取消 = {{Cancel, None}}，不回传预填文本"
    );
}

// ---------------- task 5.2: 前台泵取件开框 / 赢家关框 ----------------

/// `dialog_wake` 按拍取件：`Open` 效果 → 渲染 overlay；赢家（人工答复）
/// 的 `Close` 效果 → 关闭 overlay。服务侧零面板触碰。
#[gpui::gpui_kit::test]
fn pump_opens_and_closes_overlay_by_effects(cx: &mut TestAppContext) {
    let (handle, app) = open_app(cx);
    assert!(
        !cx.update(|c| overlay_open(&app, c)),
        "起点无框 (零尺寸占位)"
    );
    let texts = render_texts(handle, cx);
    assert!(
        !texts.iter().any(|t| t.contains("泵-")),
        "起点无 dialog 文本: {texts:?}"
    );

    // 取件开框
    let (id, got) = show(cx, &app, confirm_spec("泵"), Duration::from_secs(60));
    drive(cx, |c| overlay_open(&app, c));
    let texts = render_texts(handle, cx);
    assert!(
        texts.iter().any(|t| t.contains("确认-泵")),
        "泵拍取件后 overlay 上屏: {texts:?}"
    );

    // 赢家关框
    let answered = cx.update(|c| app.read(c).domains.dialog.answer(id, Answer::Confirm(true)));
    assert!(answered, "答复受理");
    drive(cx, |c| !overlay_open(&app, c));
    let texts = render_texts(handle, cx);
    assert!(
        !texts.iter().any(|t| t.contains("确认-泵")),
        "关框效果后 overlay 撤下: {texts:?}"
    );
    assert_eq!(recorded(&got).len(), 1, "赢家恰一条回执");
}

// ---------------- task 5.3: 端到端回执对账 ----------------

/// 端到端：发起（业务键脚手架）→ 泵拍开框 → 注入答复 → **回执对账返回
/// 业务键与答复**。
#[gpui::gpui_kit::test]
fn end_to_end_roundtrip_reconciles_by_business_key(cx: &mut TestAppContext) {
    let (handle, app) = open_app(cx);
    let (echo, got) = spawn_echo(cx, &app);
    let vm = cx.update(|c| app.read(c).domains.dialog.vm());
    let mut client = DialogClient::new(vm, echo, EchoMsg::Fb);

    let key = Ek::Demo;
    let id = client
        .show(key.clone(), confirm_spec("e2e"), Duration::from_secs(60))
        .expect("发起受理");
    assert_eq!(client.pending_id(&key), Some(id), "簿记登记");

    // 泵拍开框
    drive(cx, |c| overlay_open(&app, c));
    let texts = render_texts(handle, cx);
    assert!(
        texts.iter().any(|t| t.contains("确认-e2e")),
        "端到端开框上屏: {texts:?}"
    );

    // 注入答复 (走 overlay 按钮体)
    let view = view_of(cx, &app);
    cx.update(|c| view.update(c, |v, cx| v.confirm(cx)));

    // 回执经发起方 mailbox → 对账返回业务键与答复
    let r = wait_receipts(&got, 1);
    assert_eq!(
        client.received(&r[0]),
        Some((key.clone(), Answer::Confirm(true))),
        "对账返回业务键与答复"
    );
    assert!(client.received(&r[0]).is_none(), "一次性出账");
    assert_eq!(client.pending_len(), 0);

    // 关框效果回流 → overlay 撤下
    drive(cx, |c| !overlay_open(&app, c));
}

// ---------------- e2e 发起方探针 ----------------

/// 业务键（`DlgKey` 永不出发起方 crate —— 测试侧自造最小键）。
#[derive(Clone, PartialEq, Eq, Hash, Debug)]
enum Ek {
    Demo,
}

/// 回执记录探针（发起方 actor；回执口 = 包一个 `tell(EchoMsg::Fb)`）。
struct Echo {
    got: Arc<Mutex<Vec<Feedback>>>,
}

enum EchoMsg {
    Fb(Feedback),
}

impl Actor for Echo {
    type Args = Arc<Mutex<Vec<Feedback>>>;
    type Error = Infallible;

    async fn on_start(got: Arc<Mutex<Vec<Feedback>>>, _me: ActorRef<Self>) -> Result<Self, Self::Error> {
        Ok(Self { got })
    }
}

impl Message<EchoMsg> for Echo {
    type Reply = ();
    async fn handle(&mut self, msg: EchoMsg, _ctx: &mut Context<Self, Self::Reply>) -> Self::Reply {
        let EchoMsg::Fb(fb) = msg;
        self.got.lock().expect("echo poisoned").push(fb);
    }
}

/// 起探针（挂在 app 自己的直起运行时上 —— 与六服务同一条 1-worker）。
fn spawn_echo(
    cx: &mut TestAppContext,
    app: &Entity<TerminalApp>,
) -> (ActorRef<Echo>, Arc<Mutex<Vec<Feedback>>>) {
    let handle = cx.update(|c| app.read(c).domains.runtime.handle().clone());
    let got: Arc<Mutex<Vec<Feedback>>> = Arc::new(Mutex::new(Vec::new()));
    let pair = mailbox::bounded::<Echo>(16);
    let prepared = PreparedActor::new(pair);
    let me = prepared.actor_ref().clone();
    let _join = handle.spawn(prepared.run(got.clone()));
    (me, got)
}

// ---------------- change `add-agent-rename` 5.1: rename 端到端 ----------------

/// 端到端（测试构建、零原生窗口）：`RenameAgent` 事件 → sessions 域 →
/// agent-subsystem Input 框 → 泵开 overlay（预填当前展示名）→ 注入新名并确认
/// → 泵关框 → 会话投影 + 侧栏 workspace `AgentRow` 显示新名；取消路径断言
/// 显示名不变（spec `agent-subsystem` / `workspace-overview` / `dialog`）。
#[gpui::gpui_kit::test]
fn rename_agent_end_to_end_from_event_to_sidebar_and_cancel(cx: &mut TestAppContext) {

    let (handle, app) = open_app(cx);
    // 注入最小工作区 + 项目树（会话 root 落在该 workspace → 侧栏有 agent 行）
    let root = PathBuf::from(cx.update(|c| {
        let mut full = String::new();
        app.update(c, |app, _| {
            full = crate::app::tests::inject_test_workspace(app, "rename-e2e");
        });
        full
    }));

    // 经 sessions 域真建一会话（测试会话工厂）
    cx.update(|c| {
        app.update(c, |app, _cx| {
            assert!(
                app.domains.sessions.create(
                    root.clone(),
                    agent_subsystem::contract::TemplateId::DEFAULT,
                    agent_subsystem::contract::SessionLocation::from_working_dir(root.clone()),
                ),
                "create 受理"
            );
        });
    });

    let deadline = Instant::now() + Duration::from_secs(5);
    let (id, auto) = loop {
        cx.run_until_parked();
        let found = cx.update(|c| {
            let snap = app.read(c).domains.sessions.snapshot();
            snap.sessions_view.as_ref().and_then(|v| {
                v.sessions
                    .first()
                    .map(|s| (s.id, s.label().to_string()))
            })
        });
        if let Some(x) = found {
            break x;
        }
        assert!(Instant::now() < deadline, "会话未落投影");
        std::thread::sleep(Duration::from_millis(3));
    };

    // 事件入口：RenameAgent → sessions.rename_prompt → BeginRename
    cx.update_window(handle, |_, window, cx| {
        app.update(cx, |app, cx| {
            app.on_workspace_overview_event(
                workspace_subsystem::view::WorkspaceOverviewEvent::RenameAgent(id),
                window,
                cx,
            );
        });
    })
    .expect("dispatch RenameAgent");

    // 泵拍开 overlay（Input 框，预填当前展示名）
    drive(cx, |c| overlay_open(&app, c));
    let texts = render_texts(handle, cx);
    assert!(
        texts.iter().any(|t| t.contains("重命名会话")),
        "重命名 overlay 上屏: {texts:?}"
    );
    let view = view_of(cx, &app);
    assert_eq!(
        cx.update(|c| view.read(c).input_value(c)).as_deref(),
        Some(auto.as_str()),
        "预填 = 当前有效展示名 {auto:?}"
    );

    // 注入新名并确认 → 泵关框
    cx.update_window(handle, |_, window, cx| {
        view.update(cx, |v, cx| v.set_input("后端重构", window, cx));
    })
    .expect("set input");
    cx.run_until_parked();
    cx.update(|c| view.update(c, |v, cx| v.submit(cx)));
    drive(cx, |c| !overlay_open(&app, c));

    // 投影 + 侧栏 AgentRow 均显示新名；身份不变
    let row_name =
        |cx: &mut TestAppContext| -> (Option<String>, Option<SessionId>, Option<String>) {
            cx.update(|c| {
                let sessions = app.read(c).domains.sessions.snapshot();
                let (label, got_id) = sessions
                    .sessions_view
                    .as_ref()
                    .and_then(|v| v.sessions.first())
                    .map(|s| (Some(s.label().to_string()), Some(s.id)))
                    .unwrap_or((None, None));
                let ws = app.read(c).domains.workspace.snapshot();
                let agent_row = ws.ws_view().and_then(|view| {
                    view.solutions
                        .first()
                        .and_then(|s| s.projects.first())
                        .and_then(|p| p.agents.first())
                        .map(|a| a.name.clone())
                });
                (label, got_id, agent_row)
            })
        };
    loop {
        cx.run_until_parked();
        let (label, got_id, row) = row_name(cx);
        if label.as_deref() == Some("后端重构") && row.as_deref() == Some("后端重构") {
            assert_eq!(got_id, Some(id), "身份不变");
            break;
        }
        assert!(
            Instant::now() < deadline,
            "投影/侧栏未更新: label={label:?}, row={row:?}"
        );
        std::thread::sleep(Duration::from_millis(3));
    }

    // 取消路径：再次发起（预填已是新名）→ overlay 取消 → 显示名不变
    cx.update_window(handle, |_, window, cx| {
        app.update(cx, |app, cx| {
            app.on_workspace_overview_event(
                workspace_subsystem::view::WorkspaceOverviewEvent::RenameAgent(id),
                window,
                cx,
            );
        });
    })
    .expect("dispatch RenameAgent again");
    drive(cx, |c| overlay_open(&app, c));
    let view = view_of(cx, &app);
    assert_eq!(
        cx.update(|c| view.read(c).input_value(c)).as_deref(),
        Some("后端重构"),
        "再次发起预填当前自定义显示名"
    );
    cx.update(|c| view.update(c, |v, cx| v.cancel(cx)));
    drive(cx, |c| !overlay_open(&app, c));
    std::thread::sleep(Duration::from_millis(150));
    cx.run_until_parked();
    let (label, got_id, row) = row_name(cx);
    assert_eq!(label.as_deref(), Some("后端重构"), "取消后显示名不变");
    assert_eq!(got_id, Some(id), "取消后身份不变");
    assert_eq!(row.as_deref(), Some("后端重构"), "取消后侧栏不变");
}
