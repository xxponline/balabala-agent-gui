//! `NoticeVM` 行为验收（change `add-notice-module` tasks 2.1–2.3）：双通道
//! 容量与排队、上屏才起算的超时钟、超时/点击同一出队口、反馈恰一次、
//! 起法（无服务注册表登记、崩溃后句柄 fail-fast）。
//!
//! **虚拟时钟驱动**（`start_paused`）：`app_core::tokio::time` 暂停后由运行时空闲时
//! 自动推进 —— 「上屏 5s/10s」的语义用按条覆盖的短时限等价缩放，顺序断言
//! 确定性成立。全程零原生窗口：观察面 = 共享效果队列 + 反馈记录器。

use std::time::{Duration, Instant};

use super::*;
use crate::testkit::{Feedbacks, feedbacks, recorded, recording_port};

// ---------------- 样板 ----------------

async fn boot() -> NoticeDomain {
    let handle = app_core::tokio::runtime::Handle::current();
    NoticeDomain::spawn(&handle)
}

/// 直投一条 `Show`（不经脚手架 —— 本组测 VM 行为）。
fn show(dom: &NoticeDomain, spec: NoticeSpec, reply: NoticePort) -> NoticeId {
    let id = NoticeId::next();
    dom.vm()
        .tell(Show {
            id,
            spec,
            reply,
        })
        .try_send()
        .expect("show 受理");
    id
}

async fn settle(d: Duration) {
    app_core::tokio::time::sleep(d).await;
}

/// 长时限（观察窗内不会被超时钟抢先）。
fn long() -> Duration {
    Duration::from_secs(60)
}

/// 轮询取件直到效果序列满足谓词（取走的全部保留 —— 跨拍累积断言）。
async fn wait_effects<F: Fn(&[Effect]) -> bool>(dom: &NoticeDomain, pred: F) -> Vec<Effect> {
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

/// 轮询反馈记录器直到条数达标。
async fn wait_feedbacks(got: &Feedbacks, n: usize) -> Vec<NoticeFeedback> {
    let deadline = Instant::now() + Duration::from_secs(5);
    loop {
        let r = recorded(got);
        if r.len() >= n {
            return r;
        }
        assert!(Instant::now() < deadline, "反馈未达 {n} 条: {r:?}");
        app_core::tokio::time::sleep(Duration::from_millis(3)).await;
    }
}

fn has_show(effs: &[Effect], id: NoticeId) -> bool {
    effs
        .iter()
        .any(|e| matches!(e, Effect::Show { id: x, .. } if *x == id))
}

fn has_close(effs: &[Effect], id: NoticeId) -> bool {
    effs.iter().any(|e| matches!(e, Effect::Close { id: x } if *x == id))
}

fn info(tag: &str, timeout: Duration) -> NoticeSpec {
    NoticeSpec::with_timeout(NoticeLevel::Info, format!("m-{tag}"), timeout)
}

fn error(tag: &str, timeout: Duration) -> NoticeSpec {
    NoticeSpec::with_timeout(NoticeLevel::Error, format!("m-{tag}"), timeout)
}

/// 把 `n` 条 info 顶满同屏槽位（返回各自 id）。
async fn fill_info(dom: &NoticeDomain, reply: &NoticePort, n: usize) -> Vec<NoticeId> {
    let mut ids = Vec::new();
    for i in 0..n {
        ids.push(show(dom, info(&format!("fill-{i}"), long()), reply.clone()));
    }
    wait_effects(dom, |e| ids.iter().all(|id| has_show(e, *id))).await;
    ids
}

// ---------------- task 2.1: 双通道容量与排队 ----------------

/// spec「error 满位时排队等待」：error 通道同屏 2 条满位后第 3 条不上屏，
/// 任一屏内 error 消亡出空位后按入队顺序补位。
#[app_core::tokio::test(crate = "app_core::tokio", start_paused = true)]
async fn error_full_new_notice_waits_for_slot() {
    let dom = boot().await;
    let got = feedbacks();
    let port = recording_port(&got);

    let e1 = show(&dom, error("1", long()), port.clone());
    let e2 = show(&dom, error("2", long()), port.clone());
    wait_effects(&dom, |e| has_show(e, e1) && has_show(e, e2)).await;

    // 第 3 条: 满位 → 排队, 不上屏
    let e3 = show(&dom, error("3", long()), port.clone());
    settle(Duration::from_millis(60)).await;
    assert!(
        dom.take_effects().is_empty(),
        "error 满位 (2/2): 第 3 条不上屏"
    );
    assert_eq!(dom.pending_effects(), 0, "排队中零效果积压");

    // 队首出空位 → 第 3 条立即补位
    assert!(dom.click(e1), "点击受理");
    let effs = wait_effects(&dom, |e| has_show(e, e3)).await;
    assert!(has_close(&effs, e1), "先出槽: {effs:?}");
    assert!(
        !has_show(&effs, e2),
        "只有补位的第 3 条, 已在屏的第 2 条不重开: {effs:?}"
    );
}

/// spec「通道互不争位」：info/warning 通道满 4 条不影响 error 通道 ——
/// error 通知直接占据 error 通道空位上屏。
#[app_core::tokio::test(crate = "app_core::tokio", start_paused = true)]
async fn info_warning_full_does_not_block_error_lane() {
    let dom = boot().await;
    let got = feedbacks();
    let port = recording_port(&got);

    let _full = fill_info(&dom, &port, INFO_WARNING_SLOTS).await;
    let err = show(&dom, error("独立", long()), port.clone());

    let effs = wait_effects(&dom, |e| has_show(e, err)).await;
    assert_eq!(
        effs.iter()
            .filter(|e| matches!(e, Effect::Show { .. }))
            .count(),
        1,
        "只有 error 那条新上屏 (info/warning 已全取走): {effs:?}"
    );

    // error 通道 2 槽: 再来第 2 条照常上屏, 第 3 条才排队
    let err2 = show(&dom, error("独立2", long()), port);
    wait_effects(&dom, |e| has_show(e, err2)).await;
    let err3 = show(&dom, error("独立3", long()), recording_port(&feedbacks()));
    settle(Duration::from_millis(60)).await;
    assert!(
        !has_show(&dom.take_effects(), err3),
        "error 通道 2 槽满 → 第 3 条排队"
    );
}

/// spec「满位后队列按入队顺序出队」：同通道已有 2 条排队中的通知，屏上
/// 出现 1 个空位 → 先入队的上屏，后入队的继续等待。
#[app_core::tokio::test(crate = "app_core::tokio", start_paused = true)]
async fn queued_promotes_in_fifo_order() {
    let dom = boot().await;
    let got = feedbacks();
    let port = recording_port(&got);

    let on_screen = fill_info(&dom, &port, INFO_WARNING_SLOTS).await;
    let q1 = show(&dom, info("q1", long()), port.clone());
    let q2 = show(&dom, info("q2", long()), port.clone());
    settle(Duration::from_millis(60)).await;
    assert!(
        dom.take_effects().is_empty(),
        "满位 + 2 条排队: 零新效果"
    );

    // 第 1 个空位 → 先入队的 q1 上屏, q2 继续等
    assert!(dom.click(on_screen[0]), "点击受理");
    let effs = wait_effects(&dom, |e| has_show(e, q1)).await;
    assert!(has_close(&effs, on_screen[0]), "队首先出槽: {effs:?}");
    settle(Duration::from_millis(60)).await;
    assert!(
        !has_show(&dom.take_effects(), q2),
        "q2 后入队, 继续等待"
    );

    // 第 2 个空位 → q2 上屏
    assert!(dom.click(on_screen[1]), "点击受理");
    wait_effects(&dom, |e| has_show(e, q2)).await;
}

// ---------------- task 2.2: 上屏才起算的超时钟 + 同一出队口 ----------------

/// spec「排队不计时」：入队时同屏已满、等待远超其时限后才上屏的提示条，
/// 上屏后才走完自己的时限 —— 不因排队时长被提前关闭。
#[app_core::tokio::test(crate = "app_core::tokio", start_paused = true)]
async fn queued_notice_clock_starts_only_on_screen() {
    let dom = boot().await;
    let got = feedbacks();
    let port = recording_port(&got);

    let on_screen = fill_info(&dom, &port, INFO_WARNING_SLOTS).await;
    // 排队条: 时限 40ms —— 若在发起时起钟, 下面 150ms 观察窗内必已消亡
    let q = show(&dom, info("排队", Duration::from_millis(40)), port.clone());
    settle(Duration::from_millis(150)).await;
    assert!(
        dom.take_effects().is_empty(),
        "排队期间不计时: 不关不换、零效果"
    );
    assert!(
        recorded(&got).is_empty(),
        "排队期间不产生任何反馈"
    );

    // 出空位 → 上屏 → **此刻**起钟 → 40ms 后消亡
    assert!(dom.click(on_screen[0]), "点击受理");
    let effs = wait_effects(&dom, |e| has_close(e, q)).await;
    assert!(has_show(&effs, q), "排队者上屏: {effs:?}");
    // 首条反馈 = 点击那条的 Clicked; 等第二条 = q 的 Expired
    let r = wait_feedbacks(&got, 2).await;
    let for_q: Vec<_> = r.iter().filter(|f| f.id == q).collect();
    assert_eq!(for_q.len(), 1, "q 恰一次反馈: {r:?}");
    assert_eq!(
        for_q[0].kind,
        NoticeFeedbackKind::Expired,
        "上屏后走完自己的时限才消亡"
    );
}

/// spec「超时自动消亡并补位」：上屏的短时限 info 通知消亡时，同通道队列
/// 中的等待者立即上屏补位。
#[app_core::tokio::test(crate = "app_core::tokio", start_paused = true)]
async fn timeout_expires_and_promotes_waiter() {
    let dom = boot().await;
    let got = feedbacks();
    let port = recording_port(&got);

    // 首条短时限 + 顶满其余 3 槽 → 第 5 条只能排队
    let a = show(&dom, info("短命", Duration::from_millis(40)), port.clone());
    wait_effects(&dom, |e| has_show(e, a)).await;
    let others = fill_info(&dom, &port, INFO_WARNING_SLOTS - 1).await;
    let q = show(&dom, info("等待", long()), port.clone());
    settle(Duration::from_millis(20)).await;
    assert!(
        dom.take_effects().is_empty(),
        "q 排队中 (4/4 满): 零新效果"
    );

    let effs = wait_effects(&dom, |e| has_close(e, a) && has_show(e, q)).await;
    assert!(
        has_close(&effs, a) && has_show(&effs, q),
        "超时出槽 + 等待者立即补位: {effs:?}"
    );
    assert!(
        !others.iter().any(|id| has_close(&effs, *id)),
        "其余屏内条目不受影响"
    );
    assert_eq!(recorded(&got).len(), 1, "该条恰一条反馈");
    assert_eq!(recorded(&got)[0].kind, NoticeFeedbackKind::Expired);
}

/// spec「点击立即出槽」（VM 臂）：点击屏上通知 → 立即出槽，同通道队首
/// 等待者立即补位（与超时走同一出队口）。
#[app_core::tokio::test(crate = "app_core::tokio", start_paused = true)]
async fn click_discharges_immediately_and_promotes() {
    let dom = boot().await;
    let got = feedbacks();
    let port = recording_port(&got);

    let a = show(&dom, info("被点", long()), port.clone());
    wait_effects(&dom, |e| has_show(e, a)).await;
    let others = fill_info(&dom, &port, INFO_WARNING_SLOTS - 1).await;
    let q = show(&dom, info("补位", long()), port.clone());
    settle(Duration::from_millis(20)).await;
    assert!(
        dom.take_effects().is_empty(),
        "q 排队中 (4/4 满): 零新效果"
    );

    assert!(dom.click(a), "点击受理");
    let effs = wait_effects(&dom, |e| has_close(e, a) && has_show(e, q)).await;
    assert!(has_close(&effs, a), "点击立即出槽: {effs:?}");
    assert!(has_show(&effs, q), "队首等待者补位: {effs:?}");
    assert!(
        !others.iter().any(|id| has_close(&effs, *id)),
        "只出槽被点的那条"
    );
}

/// spec「超时反馈为 Expired」：时限届满自动消亡 → 发起方收到一次 `Expired`，
/// **且恰此一次**（重复/迟到的超时消息查表落空零动作）。
#[app_core::tokio::test(crate = "app_core::tokio", start_paused = true)]
async fn expiry_delivers_expired_feedback_exactly_once() {
    let dom = boot().await;
    let got = feedbacks();
    let port = recording_port(&got);

    let a = show(&dom, info("短命", Duration::from_millis(40)), port);
    wait_effects(&dom, |e| has_show(e, a)).await;
    // 迟到的超时消息（同 id 重复投递）: 查表落空, 不产生第二次反馈
    dom.vm().tell(Timeout(a)).try_send().expect("超时注入");
    dom.vm().tell(Timeout(a)).try_send().expect("超时注入");

    let r = wait_feedbacks(&got, 1).await;
    assert_eq!(r[0].kind, NoticeFeedbackKind::Expired, "自然消亡 = Expired");
    assert_eq!(r[0].id, a, "反馈点名该条");
    settle(Duration::from_millis(80)).await;
    let r = recorded(&got);
    assert_eq!(r.len(), 1, "重复/迟到的超时消息零动作, 恰一次反馈: {r:?}");
}

/// spec「点击反馈为 Clicked」：用户点击使其消失 → 发起方收到一次
/// `Clicked`，**且恰此一次**（重复点击同一条零动作）。
#[app_core::tokio::test(crate = "app_core::tokio", start_paused = true)]
async fn click_delivers_clicked_feedback_exactly_once() {
    let dom = boot().await;
    let got = feedbacks();
    let port = recording_port(&got);

    let a = show(&dom, info("被点", long()), port);
    wait_effects(&dom, |e| has_show(e, a)).await;

    assert!(dom.click(a), "点击受理");
    let r = wait_feedbacks(&got, 1).await;
    assert_eq!(r[0].kind, NoticeFeedbackKind::Clicked, "点击消亡 = Clicked");
    assert_eq!(r[0].id, a, "反馈点名该条");
    let effs = dom.take_effects();
    assert!(has_close(&effs, a), "出槽效果先于反馈落地: {effs:?}");

    // 重复点击已消亡的那条: 投递受理, 但 VM 查表落空 → 零动作
    assert!(dom.click(a), "投递受理 (对象已出槽, VM 查表落空)");
    settle(Duration::from_millis(60)).await;
    let r = recorded(&got);
    assert_eq!(r.len(), 1, "恰一次反馈: {r:?}");
    assert!(
        dom.take_effects().is_empty(),
        "重复点击不产生第二次出槽效果"
    );
}

/// spec「忽略反馈不影响呈现」：发起方不处理反馈（反馈口空转）时，通知
/// 照常呈现、消亡与补位，队列推进不受影响。
#[app_core::tokio::test(crate = "app_core::tokio", start_paused = true)]
async fn ignored_feedback_does_not_affect_queue() {
    let dom = boot().await;
    // 发起方完全不接反馈 (空转口)
    let silent: NoticePort = Arc::new(crate::contract::FnNoticeSink(|_fb: NoticeFeedback| {}));

    let a = show(&dom, info("短命", Duration::from_millis(40)), silent.clone());
    wait_effects(&dom, |e| has_show(e, a)).await;
    let _others = fill_info(&dom, &silent, INFO_WARNING_SLOTS - 1).await;
    let q = show(&dom, info("等待", long()), silent.clone());
    settle(Duration::from_millis(20)).await;
    assert!(dom.take_effects().is_empty(), "q 排队中: 零新效果");

    // 照常消亡 + 补位 (无人读反馈)
    let effs = wait_effects(&dom, |e| has_close(e, a) && has_show(e, q)).await;
    assert!(
        has_close(&effs, a) && has_show(&effs, q),
        "反馈被忽略也照常呈现与补位: {effs:?}"
    );
    settle(Duration::from_millis(60)).await;
    assert!(
        !has_show(&dom.take_effects(), q),
        "q 仍在屏, 无重复上屏"
    );

    // 队列继续推进: 点击 q 也正常出槽
    assert!(dom.click(q), "点击受理");
    wait_effects(&dom, |e| has_close(e, q)).await;
}

// ---------------- task 2.3: 起法 + 效果队列读口 ----------------

/// task 2.3：效果队列取件与 `pending_effects` 计数 —— 入队 → 计数 → 取件
/// → 取空；`peek_effects` 非破坏。
#[app_core::tokio::test(crate = "app_core::tokio", start_paused = true)]
async fn effect_queue_take_and_pending_count() {
    let dom = boot().await;
    let got = feedbacks();
    let port = recording_port(&got);

    assert_eq!(dom.pending_effects(), 0, "起点零积压");
    assert!(dom.take_effects().is_empty(), "起点取空");

    let a = show(&dom, info("a", long()), port);
    wait_effects(&dom, |e| has_show(e, a)).await; // 取走 = 泵消费
    assert_eq!(dom.pending_effects(), 0, "取走后积压归零");

    let b = show(&dom, info("b", long()), recording_port(&feedbacks()));
    let deadline = Instant::now() + Duration::from_secs(5);
    while dom.pending_effects() == 0 {
        assert!(Instant::now() < deadline, "Show 效果未入队");
        app_core::tokio::time::sleep(Duration::from_millis(3)).await;
    }
    assert_eq!(dom.pending_effects(), 1, "入队后计数 1");
    assert_eq!(dom.peek_effects().len(), 1, "窥视非破坏");
    assert_eq!(dom.pending_effects(), 1, "窥视不取走");
    let effs = dom.take_effects();
    assert!(has_show(&effs, b), "取件拿到该条: {effs:?}");
    assert_eq!(dom.pending_effects(), 0, "取空");
}

/// task 2.3：起法 —— 句柄可用（消息往返），正常停后点击回投 fail-fast
/// （返回 `false`）；纯内存域无 crash 上报面。
#[app_core::tokio::test(crate = "app_core::tokio", start_paused = true)]
async fn spawn_starts_usable_and_stopped_vm_fails_fast() {
    let dom = boot().await;
    let port = recording_port(&feedbacks());
    let a = show(&dom, info("x", long()), port);
    wait_effects(&dom, |e| has_show(e, a)).await; // 句柄可用: 消息往返

    dom.vm().kill();
    settle(Duration::from_millis(80)).await;
    assert!(
        !dom.click(a),
        "已停 VM: 点击回投 fail-fast (返回 false)"
    );
}
