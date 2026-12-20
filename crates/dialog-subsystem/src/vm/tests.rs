//! `DialogVM` 行为验收（change `add-dialog-module` tasks 2.1–2.4 + change
//! `align-dialog-crate`）：排队串行 / 开框才起钟 / 单赢家裁决 / 撤旧·通知
//! dismiss·回执失败 / 起法（无 crash 上报，崩溃后句柄 fail-fast）。
//!
//! 全程零原生窗口：观察面 = 共享效果队列 + 回执记录器（spec
//! 「测试中不依赖原生对话框」）。

use std::time::{Duration, Instant};

use super::*;
use crate::client::DialogClient;
use crate::testkit::{
    K, Receipts, recording_port, recorded, receipts, spawn_probe, wrap,
};

// ---------------- 样板 ----------------

async fn boot() -> DialogDomain {
    let handle = app_core::tokio::runtime::Handle::current();
    DialogDomain::spawn(&handle)
}

/// 直投一条 `Show`（不经脚手架 —— 本组测 VM 行为）。
fn show(dom: &DialogDomain, spec: DialogSpec, timeout: Duration, reply: ReplyPort) -> DialogId {
    let id = DialogId::next();
    dom.vm()
        .tell(Show {
            id,
            spec,
            timeout,
            reply,
        })
        .try_send()
        .expect("show 受理");
    id
}

async fn settle(d: Duration) {
    app_core::tokio::time::sleep(d).await;
}

/// 轮询取件直到效果序列满足谓词（取走的全部保留 —— 跨拍累积断言）。
async fn wait_effects<F: Fn(&[Effect]) -> bool>(dom: &DialogDomain, pred: F) -> Vec<Effect> {
    let deadline = Instant::now() + Duration::from_secs(5);
    let mut got: Vec<Effect> = Vec::new();
    loop {
        got.extend(dom.take_effects());
        if pred(&got) {
            return got;
        }
        assert!(Instant::now() < deadline, "效果未达预期: {got:?}");
        app_core::tokio::time::sleep(Duration::from_millis(3)).await;
    }
}

/// 轮询回执记录器直到条数达标。
async fn wait_receipts(got: &Receipts, n: usize) -> Vec<Feedback> {
    let deadline = Instant::now() + Duration::from_secs(5);
    loop {
        let r = recorded(got);
        if r.len() >= n {
            return r;
        }
        assert!(Instant::now() < deadline, "回执未达 {n} 条: {r:?}");
        app_core::tokio::time::sleep(Duration::from_millis(3)).await;
    }
}

fn confirm(tag: &str) -> DialogSpec {
    DialogSpec::Confirm {
        title: format!("t-{tag}"),
        message: format!("m-{tag}"),
        default: false,
    }
}

fn notice_error(tag: &str) -> DialogSpec {
    DialogSpec::NoticeError {
        title: format!("t-{tag}"),
        message: format!("m-{tag}"),
    }
}

fn has_open(effs: &[Effect], id: DialogId) -> bool {
    effs.iter().any(|e| matches!(e, Effect::Open { id: x, .. } if *x == id))
}

fn has_close(effs: &[Effect], id: DialogId) -> bool {
    effs.iter().any(|e| matches!(e, Effect::Close { id: x } if *x == id))
}

// ---------------- task 2.2: 排队开框 ----------------

/// task 2.2 / spec「第二个弹框排队」：队首产生结果前不开下一个；
/// 队首回执恰一条，随后才轮到第二个。
#[app_core::tokio::test(crate = "app_core::tokio", flavor = "multi_thread", worker_threads = 2)]
async fn second_dialog_queues_until_head_resolves() {
    let dom = boot().await;
    let got = receipts();
    let port = recording_port(&got);

    let a = show(&dom, confirm("A"), Duration::from_secs(60), port.clone());
    let effs = wait_effects(&dom, |e| has_open(e, a)).await;
    assert_eq!(effs.len(), 1, "首框即开, 无多余效果: {effs:?}");

    let b = show(&dom, confirm("B"), Duration::from_secs(60), port.clone());
    settle(Duration::from_millis(80)).await;
    let more = dom.take_effects();
    assert!(
        more.is_empty(),
        "第二个弹框保持排队, 直至队首产生回执: {more:?}"
    );
    assert!(recorded(&got).is_empty(), "排队中零回执");

    assert!(dom.answer(a, Answer::Confirm(true)), "人答受理");
    let effs = wait_effects(&dom, |e| has_open(e, b)).await;
    assert!(has_close(&effs, a), "队首先关: {effs:?}");

    let r = wait_receipts(&got, 1).await;
    assert_eq!(r.len(), 1, "队首恰一条回执");
    assert_eq!(r[0].id, a);
    assert_eq!(r[0].answer, Answer::Confirm(true), "人工答复原样回执");
}

/// task 2.2 / spec「排队期间不计时」：排队中的框**不起超时钟** ——
/// 直投超时消息不产生回执；开框后自己的钟才开始走并兜底。
#[app_core::tokio::test(crate = "app_core::tokio", flavor = "multi_thread", worker_threads = 2)]
async fn queued_dialog_clock_starts_only_on_open() {
    let dom = boot().await;
    let got = receipts();
    let port = recording_port(&got);

    // 队首: 长超时 (自己不会兜底, 保证观察窗干净)
    let a = show(&dom, confirm("A"), Duration::from_secs(60), port.clone());
    wait_effects(&dom, |e| has_open(e, a)).await;

    // 排队: 短超时 —— 若在发起时起钟, 下面的观察窗内必然已兜底
    let b = show(&dom, confirm("B"), Duration::from_millis(40), port.clone());
    // spec: 队首未开框前投超时消息不产生回执
    dom.vm()
        .tell(Timeout(b))
        .try_send()
        .expect("超时消息注入");
    settle(Duration::from_millis(150)).await;
    assert!(
        recorded(&got).is_empty(),
        "排队期间不计时: 投超时消息不得产生回执"
    );
    assert!(
        dom.take_effects().is_empty(),
        "排队期间不开框也不关框"
    );

    // 队首结果 → B 开框 → **此刻**起钟 → 40ms 后兜底
    dom.answer(a, Answer::Confirm(true));
    wait_effects(&dom, |e| has_open(e, b)).await;
    let r = wait_receipts(&got, 2).await;
    assert_eq!(r[0].id, a, "队首回执先到");
    assert_eq!(r[1].id, b, "B 开框后自己的超时钟才兜底");
    assert_eq!(
        r[1].answer,
        Answer::Confirm(false),
        "按发起时指定的默认值回执 (spec: 超时兜底按默认反馈)"
    );
}

// ---------------- task 2.3: 单赢家裁决 ----------------

/// task 2.3 / spec「超时与人工竞争」：两种到达序各一次 —— 仅先到者产生
/// 回执与关框，后到者查表落空零动作。
#[app_core::tokio::test(crate = "app_core::tokio", flavor = "multi_thread", worker_threads = 2)]
async fn timeout_and_human_race_yields_single_winner() {
    for order in 0..2 {
        let dom = boot().await;
        let got = receipts();
        let port = recording_port(&got);
        let a = show(&dom, confirm("A"), Duration::from_secs(60), port);
        wait_effects(&dom, |e| has_open(e, a)).await;

        if order == 0 {
            // 人答先到 → 超时后到
            dom.answer(a, Answer::Confirm(true));
            dom.vm().tell(Timeout(a)).try_send().expect("超时注入");
        } else {
            // 超时先到 → 人答后到
            dom.vm().tell(Timeout(a)).try_send().expect("超时注入");
            dom.answer(a, Answer::Confirm(true));
        }
        settle(Duration::from_millis(120)).await;

        let r = recorded(&got);
        assert_eq!(r.len(), 1, "只产生一次回执 (order={order}): {r:?}");
        let expect = if order == 0 {
            Answer::Confirm(true) // 先到的人答赢
        } else {
            Answer::Confirm(false) // 先到的超时按默认值赢
        };
        assert_eq!(r[0].answer, expect, "先到者赢 (order={order})");

        let effs = dom.take_effects();
        let closes = effs
            .iter()
            .filter(|e| matches!(e, Effect::Close { .. }))
            .count();
        assert_eq!(closes, 1, "恰一次关框 (order={order}): {effs:?}");
        assert!(!has_open(&effs, a), "裁决后不得再开同一框");
    }
}

// ---------------- task 2.4: 撤旧 / 通知 dismiss / 回执失败 ----------------

/// task 2.4 / spec「同键覆盖撤旧」（VM 侧）：排队中的撤销 = 静默移除
/// （无效果）；开框中的撤销 = 关框出队；**撤旧无回执**。
#[app_core::tokio::test(crate = "app_core::tokio", flavor = "multi_thread", worker_threads = 2)]
async fn cancel_revokes_queued_and_open_without_receipt() {
    let dom = boot().await;
    let got = receipts();
    let port = recording_port(&got);

    let a = show(&dom, confirm("A"), Duration::from_secs(60), port.clone());
    wait_effects(&dom, |e| has_open(e, a)).await;
    let b = show(&dom, confirm("B"), Duration::from_secs(60), port);
    settle(Duration::from_millis(60)).await;
    assert!(dom.take_effects().is_empty(), "B 排队中");

    // 撤排队中的 B: 从未开框 ⇒ 无 Close 效果
    assert!(dom.cancel(b), "撤旧受理");
    settle(Duration::from_millis(60)).await;
    assert!(
        dom.take_effects().is_empty(),
        "撤排队中的框零效果 (从未开框)"
    );

    // 撤开框中的 A: 关框 + 出队 (B 已撤 ⇒ 队列空, 不开新框)
    assert!(dom.cancel(a), "撤旧受理");
    let effs = wait_effects(&dom, |e| has_close(e, a)).await;
    assert_eq!(effs.len(), 1, "只有关框: {effs:?}");
    settle(Duration::from_millis(60)).await;
    assert!(
        dom.take_effects().is_empty(),
        "队列已空, 不得再开框"
    );
    assert!(
        recorded(&got).is_empty(),
        "撤旧无回执 (task 2.4: Cancel 撤旧)"
    );
}

/// task 2.4 / spec「关闭通知即出队」：通知框无回执（`default_answer`
/// 恒 `None`），dismiss 即出队并呈现下一个；超时给长值保证观察窗内
/// 不被超时钟抢先（超时臂另测）。
#[app_core::tokio::test(crate = "app_core::tokio", flavor = "multi_thread", worker_threads = 2)]
async fn notice_dismiss_dequeues_without_receipt_or_clock() {
    let dom = boot().await;
    let got = receipts();
    let port = recording_port(&got);

    // 通知框给长超时 —— 观察窗内不会被超时钟抢先关掉；
    // 级别已退出 dialog 词汇（变体名 NoticeError 即级别）。
    let spec = DialogSpec::NoticeError {
        title: "t-N".into(),
        message: "m-N".into(),
    };
    let n = show(&dom, spec, Duration::from_secs(60), port.clone());
    let opened = wait_effects(&dom, |e| has_open(e, n)).await;
    match opened.first() {
        Some(Effect::Open { spec: got, .. }) => assert_eq!(
            *got,
            DialogSpec::NoticeError {
                title: "t-N".into(),
                message: "m-N".into(),
            },
            "开框效果携带该通知框规格 (spec)"
        ),
        other => panic!("应为开框效果: {other:?}"),
    }
    let q = show(&dom, confirm("Q"), Duration::from_secs(60), port);
    settle(Duration::from_millis(80)).await;
    assert!(
        recorded(&got).is_empty(),
        "通知框无回执 (spec: 通知框无回执)"
    );
    assert!(
        !has_open(&dom.take_effects(), q),
        "Q 仍排队"
    );

    // dismiss → 立即出队并开下一个
    assert!(dom.cancel(n), "dismiss 受理");
    let effs = wait_effects(&dom, |e| has_open(e, q)).await;
    assert!(has_close(&effs, n), "先关通知框: {effs:?}");
    settle(Duration::from_millis(60)).await;
    assert!(
        recorded(&got).is_empty(),
        "通知框全程零回执"
    );
}

/// change `retire-notice-merge-dialog` / spec「通知超时自动关闭」：
/// 通知框呈现后超时 → 关框出队、**不铸回执**，队列中下一个立即呈现。
#[app_core::tokio::test(crate = "app_core::tokio", flavor = "multi_thread", worker_threads = 2)]
async fn notice_timeout_closes_and_dequeues_without_receipt() {
    let dom = boot().await;
    let got = receipts();
    let port = recording_port(&got);

    let n = show(&dom, notice_error("N"), Duration::from_millis(40), port.clone());
    wait_effects(&dom, |e| has_open(e, n)).await;
    let q = show(&dom, confirm("Q"), Duration::from_secs(60), port);

    // 超时 → 关通知框 + 开下一个 (出队即推进)
    let effs = wait_effects(&dom, |e| has_open(e, q)).await;
    assert!(has_close(&effs, n), "超时关通知框: {effs:?}");
    settle(Duration::from_millis(80)).await;
    assert!(
        recorded(&got).is_empty(),
        "通知超时不铸回执 (spec: 用户关闭与超时出队不可区分)"
    );
}

/// change `retire-notice-merge-dialog` / spec「通知排队期间不计时」：
/// 通知框在队列中等待时不起超时钟 —— 呈现前不会被自动关掉。
#[app_core::tokio::test(crate = "app_core::tokio", flavor = "multi_thread", worker_threads = 2)]
async fn queued_notice_clock_starts_only_on_open() {
    let dom = boot().await;
    let got = receipts();
    let port = recording_port(&got);

    // 队首: 长超时 (自己不会兕底, 观察窗干净)
    let a = show(&dom, confirm("A"), Duration::from_secs(60), port.clone());
    wait_effects(&dom, |e| has_open(e, a)).await;

    // 排队的通知框: 短超时 —— 若在发起时起钟, 观察窗内必已关掉
    let n = show(&dom, notice_error("N"), Duration::from_millis(40), port);
    settle(Duration::from_millis(150)).await;
    assert!(
        dom.take_effects().is_empty(),
        "排队期间不计时: 未呈现的通知框不关不换"
    );
    assert!(recorded(&got).is_empty(), "全程零回执");

    // 队首结果 → 通知框开框 → **此刻**起钟 → 短时限后自动关 (队列已空)
    dom.answer(a, Answer::Confirm(true));
    let effs = wait_effects(&dom, |e| has_close(e, n)).await;
    assert!(has_open(&effs, n), "通知框开框: {effs:?}");
    assert!(has_close(&effs, a), "队首先关: {effs:?}");
    // 恰一条回执 = 队首 A 自己的 (通知框超时不铸回执)
    let r = wait_receipts(&got, 1).await;
    assert_eq!(r.len(), 1, "只有队首的回执: {r:?}");
    assert_eq!(r[0].id, a, "回执点名队首");
    settle(Duration::from_millis(80)).await;
    assert!(
        recorded(&got).len() == 1,
        "通知框超时出队不铸回执"
    );
    assert!(dom.take_effects().is_empty(), "队列已空, 不得再开框");
}

/// task 2.4 / spec「回执投递失败不阻塞队列」：发起方已停止 → 回执丢弃，
/// 队列照常推进（下一个弹框照常开框）。
#[app_core::tokio::test(crate = "app_core::tokio", flavor = "multi_thread", worker_threads = 2)]
async fn receipt_delivery_failure_does_not_block_queue() {
    let dom = boot().await;
    let (probe, got) = spawn_probe();
    let mut client = DialogClient::new(dom.vm(), probe.clone(), wrap());

    let a = client
        .show(K::Demo("a"), confirm("A"), Duration::from_secs(60))
        .expect("发起受理");
    wait_effects(&dom, |e| has_open(e, a)).await;
    let b = client
        .show(K::Demo("b"), confirm("B"), Duration::from_secs(60))
        .expect("发起受理");
    settle(Duration::from_millis(60)).await;

    // 发起方已停止
    probe.kill();
    let deadline = Instant::now() + Duration::from_secs(2);
    while probe.is_alive() {
        assert!(Instant::now() < deadline, "探针应已停");
        settle(Duration::from_millis(5)).await;
    }

    assert!(dom.answer(a, Answer::Confirm(true)), "人答受理");
    let effs = wait_effects(&dom, |e| has_open(e, b)).await;
    assert!(has_close(&effs, a), "队首照常关框: {effs:?}");
    settle(Duration::from_millis(60)).await;
    assert!(
        recorded(&got).is_empty(),
        "回执送达失败即丢弃 (发起方已停)"
    );
}

// ---------------- 起法 (align-dialog-crate D4/D5) ----------------

/// 起法验收：句柄可用（消息往返）、正常停后**无回执投递** fail-fast
/// （`answer/cancel` 返回 `false`）—— 纯内存域无 crash 上报面，崩溃与正常
/// 停在发起方看来同为"不可达"（client 侧静默失败 + 留日志）。
#[app_core::tokio::test(crate = "app_core::tokio", flavor = "multi_thread", worker_threads = 2)]
async fn spawn_starts_usable_and_stopped_vm_fails_fast() {
    let handle = app_core::tokio::runtime::Handle::current();
    let dom = DialogDomain::spawn(&handle);
    let id = show(&dom, confirm("X"), Duration::from_secs(60), recording_port(&receipts()));
    wait_effects(&dom, |e| has_open(e, id)).await; // 句柄可用: 消息往返
    dom.vm().kill();
    settle(Duration::from_millis(80)).await;
    assert!(
        !dom.answer(id, Answer::Confirm(true)),
        "已停 VM: 人答投递 fail-fast (返回 false)"
    );
    assert!(!dom.cancel(id), "已停 VM: 撤销投递 fail-fast (返回 false)");
}

/// 单选 dialog 取消与超时默认反馈（change `iterate-handoff-forward-dialog`
/// 2.3）：超时无人操作与人工取消都回 `{Cancel, 无标识}`，两者不可区分。
#[app_core::tokio::test(crate = "app_core::tokio", flavor = "multi_thread", worker_threads = 2)]
async fn select_timeout_and_cancel_share_default_receipt() {
    let dom = boot().await;
    let select_spec = || DialogSpec::Select {
        title: "选目标".into(),
        message: "m".into(),
        options: vec![crate::contract::DialogOption {
            id: "hidden-1".into(),
            label: "A".into(),
        }],
    };
    let expected = Answer::Select {
        decision: crate::contract::InputDecision::Cancel,
        id: None,
    };

    // ① 超时兜底
    let got_timeout = receipts();
    let port = recording_port(&got_timeout);
    show(&dom, select_spec(), Duration::from_millis(40), port);
    let r = wait_receipts(&got_timeout, 1).await;
    assert_eq!(r[0].answer, expected, "超时默认 = {{取消, 无标识}}");

    // ② 人工取消（GUI 送 default answer 经同一回执通路）
    let got_cancel = receipts();
    let port = recording_port(&got_cancel);
    let id = show(&dom, select_spec(), Duration::from_secs(60), port);
    wait_effects(&dom, |effs| has_open(effs, id)).await;
    assert!(dom.answer(id, expected.clone()), "取消回投");
    let r2 = wait_receipts(&got_cancel, 1).await;
    assert_eq!(r2[0].answer, expected, "人工取消同一默认反馈");
    assert_eq!(r[0].answer, r2[0].answer, "取消与超时不可区分");
}
