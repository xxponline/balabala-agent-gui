//! `NoticeClient` 调用面验收（change `add-notice-module` task 3.1）：发起
//! 即忘 / 通知域不可达静默失败 / 反馈直达发起方 mailbox。
//!
//! 全程零原生窗口：观察面 = 共享效果队列 + 反馈记录器；**虚拟时钟驱动**
//! （`start_paused`）。

use std::time::{Duration, Instant};

use super::*;
use crate::contract::{Effect, NoticeFeedbackKind, NoticeLevel};
use crate::testkit::{Feedbacks, recorded, spawn_probe, wrap};
use crate::vm::NoticeDomain;

// ---------------- 样板 ----------------

async fn boot() -> NoticeDomain {
    let handle = app_core::tokio::runtime::Handle::current();
    NoticeDomain::spawn(&handle)
}

async fn settle(d: Duration) {
    app_core::tokio::time::sleep(d).await;
}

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

/// 起脚手架 + 探针（发起方 mailbox = 探针）。
async fn wired() -> (NoticeDomain, NoticeClient, Feedbacks) {
    let dom = boot().await;
    let (probe, got) = spawn_probe();
    let client = NoticeClient::new(dom.vm(), probe, wrap());
    (dom, client, got)
}

// ---------------- task 3.1: 发起即忘 / 域不可达 ----------------

/// spec「发起即忘」：调用返回标识后发起方无需跟踪该条的后续状态 —— 上屏、
/// 消亡与反馈全部在域内推进，反馈自己到发起方 mailbox；连发互不影响。
#[app_core::tokio::test(crate = "app_core::tokio", start_paused = true)]
async fn notify_is_fire_and_forget() {
    let (dom, client, got) = wired().await;

    let id = client
        .notify(NoticeSpec::with_timeout(
            NoticeLevel::Info,
            "查询完成",
            Duration::from_millis(40),
        ))
        .expect("发起受理");
    // 调用即返回: 无需任何簿记/跟踪动作
    assert!(has_show(&wait_effects(&dom, |e| has_show(e, id)).await, id));

    // 消亡反馈自己送达发起方 mailbox (发起方全程未回访域)
    let r = wait_feedbacks(&got, 1).await;
    assert_eq!(r[0].id, id, "反馈点名该条");
    assert_eq!(r[0].kind, NoticeFeedbackKind::Expired, "自然消亡 = Expired");

    // 再次发起不受影响 (无在途状态可残留)
    let id2 = client
        .notify(NoticeSpec::new(NoticeLevel::Info, "再来一条"))
        .expect("再次发起");
    assert_ne!(id, id2, "每条分配新标识");
    wait_effects(&dom, |e| has_show(e, id2)).await;
}

/// spec「通知域不可达」：域不可达时发起动作静默失败并留日志，不阻塞、
/// 不 panic，后续发起不受影响。
#[app_core::tokio::test(crate = "app_core::tokio", start_paused = true)]
async fn notify_fails_silently_when_domain_unreachable() {
    let dom = boot().await;
    let (probe, _got) = spawn_probe();
    let client = NoticeClient::new(dom.vm(), probe, wrap());

    dom.vm().kill();
    let deadline = Instant::now() + Duration::from_secs(2);
    while dom.vm().is_alive() {
        assert!(Instant::now() < deadline, "VM 应已停");
        settle(Duration::from_millis(5)).await;
    }

    let first = client.notify(NoticeSpec::new(NoticeLevel::Error, "保存失败"));
    assert!(first.is_none(), "不可达 → 发起静默失败返回 None");
    assert_eq!(dom.pending_effects(), 0, "失败不落效果");

    // 后续发起同样静默失败, 不阻塞不 panic
    let second = client.notify(NoticeSpec::new(NoticeLevel::Info, "再试"));
    assert!(second.is_none(), "后续发起不受影响 (同样静默)");
    assert_eq!(dom.pending_effects(), 0);
}

/// 反馈通路端到端：发起 → 上屏 → 点击出槽 → `Clicked` 直达发起方 mailbox
/// （design D7: 通路先通、行为后置）。
#[app_core::tokio::test(crate = "app_core::tokio", start_paused = true)]
async fn click_feedback_reaches_initiator_mailbox() {
    let (dom, client, got) = wired().await;
    let id = client
        .notify(NoticeSpec::new(NoticeLevel::Warning, "注意"))
        .expect("发起受理");
    wait_effects(&dom, |e| has_show(e, id)).await;

    assert!(dom.click(id), "点击受理");
    let r = wait_feedbacks(&got, 1).await;
    assert_eq!(r[0].id, id);
    assert_eq!(r[0].kind, NoticeFeedbackKind::Clicked, "点击消亡 = Clicked");
    settle(Duration::from_millis(60)).await;
    assert_eq!(recorded(&got).len(), 1, "恰一次反馈");
}
