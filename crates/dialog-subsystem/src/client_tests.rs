//! `DialogClient` 调用面验收（change `add-dialog-module` task 3.1）：
//! 成功发起 / `DialogVM` 不可达静默失败 / 陈旧回执 / 同键覆盖对账为空 /
//! `cancel`；末尾是 task 6.1 的**全链路一次性走通**。
//!
//! 全程零原生窗口：观察面 = 共享效果队列 + 回执记录器。

use std::time::{Duration, Instant};

use super::*;
use crate::contract::{DialogSpec, Effect};
use crate::vm::DialogDomain;
use crate::testkit::{K, Receipts, recorded, spawn_probe, wrap};

// ---------------- 样板 ----------------

async fn boot() -> DialogDomain {
    let handle = app_core::tokio::runtime::Handle::current();
    DialogDomain::spawn(&handle)
}

async fn settle(d: Duration) {
    app_core::tokio::time::sleep(d).await;
}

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

fn input(tag: &str, prefill: &str) -> DialogSpec {
    DialogSpec::Input {
        title: format!("t-{tag}"),
        message: format!("m-{tag}"),
        prefill: prefill.to_string(),
    }
}

fn has_open(effs: &[Effect], id: DialogId) -> bool {
    effs.iter().any(|e| matches!(e, Effect::Open { id: x, .. } if *x == id))
}

fn has_close(effs: &[Effect], id: DialogId) -> bool {
    effs.iter().any(|e| matches!(e, Effect::Close { id: x } if *x == id))
}

/// 起脚手架 + 探针（业务键 `K`）。
async fn wired() -> (DialogDomain, DialogClient<K>, Receipts) {
    let dom = boot().await;
    let (probe, got) = spawn_probe();
    let client = DialogClient::new(dom.vm(), probe, wrap());
    (dom, client, got)
}

// ---------------- task 3.1: 四个面 ----------------

/// 成功发起（spec「成功发起」）：分配唯一 id、登记待答簿记、请求送达 →
/// VM 落 `Open` 效果。
#[app_core::tokio::test(crate = "app_core::tokio", flavor = "multi_thread", worker_threads = 2)]
async fn show_registers_pending_and_opens() {
    let (dom, mut client, _got) = wired().await;
    let id = client
        .show(K::Demo("k"), confirm("X"), Duration::from_secs(60))
        .expect("成功发起");
    assert_eq!(
        client.pending_id(&K::Demo("k")),
        Some(id),
        "待答簿记已登记"
    );
    assert_eq!(client.pending_len(), 1);
    wait_effects(&dom, |e| has_open(e, id)).await;
}

/// `DialogVM` 不可达（spec「DialogVM 不可达」）：发起动作不产生回执、
/// 日志留痕、发起方不被阻塞，**且不留残簿记**。
#[app_core::tokio::test(crate = "app_core::tokio", flavor = "multi_thread", worker_threads = 2)]
async fn show_fails_silently_when_vm_unreachable() {
    let dom = boot().await;
    let (probe, _got) = spawn_probe();
    let mut client = DialogClient::new(dom.vm(), probe, wrap());

    dom.vm().kill();
    let deadline = Instant::now() + Duration::from_secs(2);
    while dom.vm().is_alive() {
        assert!(Instant::now() < deadline, "VM 应已停");
        settle(Duration::from_millis(5)).await;
    }

    let id = client.show(K::Demo("k"), confirm("X"), Duration::from_secs(60));
    assert!(id.is_none(), "不可达 → 发起静默失败返回 None");
    assert!(
        client.pending_id(&K::Demo("k")).is_none(),
        "失败不留残簿记"
    );
    assert_eq!(client.pending_len(), 0);
}

/// 陈旧回执（spec「陈旧回执」）：对不上任何在途记录 → 返回空，不触发业务。
#[app_core::tokio::test(crate = "app_core::tokio", flavor = "multi_thread", worker_threads = 2)]
async fn stale_feedback_reconciles_to_none() {
    let (_dom, mut client, _got) = wired().await;
    let stale = Feedback {
        id: DialogId::next(), // 全新、从未发起过的 id
        answer: Answer::Confirm(true),
    };
    assert!(
        client.received(&stale).is_none(),
        "陈旧回执对账返回空"
    );
    assert_eq!(client.pending_len(), 0, "陈旧回执不动簿记");
}

/// 同键覆盖撤旧（spec「同键重发」「旧框迟到回执」）：簿记换新、旧框被
/// 撤销、旧回执对账为空、新回执命中且**一次性出账**。
#[app_core::tokio::test(crate = "app_core::tokio", flavor = "multi_thread", worker_threads = 2)]
async fn supersede_revokes_old_and_drops_late_receipt() {
    let (dom, mut client, _got) = wired().await;

    let old = client
        .show(K::Demo("k"), confirm("1"), Duration::from_secs(60))
        .expect("发起");
    wait_effects(&dom, |e| has_open(e, old)).await;

    let new = client
        .show(K::Demo("k"), confirm("2"), Duration::from_secs(60))
        .expect("重发");
    assert_ne!(old, new, "同键重发分配新 id");
    assert_eq!(
        client.pending_id(&K::Demo("k")),
        Some(new),
        "簿记换到新框"
    );
    // 旧框被撤销 (Close 旧 + 新框接上)
    let effs = wait_effects(&dom, |e| has_close(e, old) && has_open(e, new)).await;
    assert!(
        has_close(&effs, old) && has_open(&effs, new),
        "旧弹框被撤销, 新弹框进入队列/呈现: {effs:?}"
    );

    // 旧框迟到回执 → 对账返回空
    let late = Feedback {
        id: old,
        answer: Answer::Confirm(true),
    };
    assert!(
        client.received(&late).is_none(),
        "已撤销弹框的迟到回执对账为空"
    );

    // 新框回执 → 命中 + 一次性出账
    let fresh = Feedback {
        id: new,
        answer: Answer::Confirm(true),
    };
    assert_eq!(
        client.received(&fresh),
        Some((K::Demo("k"), Answer::Confirm(true))),
        "正常对账返回业务键与答复"
    );
    assert!(
        client.received(&fresh).is_none(),
        "对账一次性: 同一回执不得二次命中"
    );
    assert_eq!(client.pending_len(), 0);
}

/// `cancel` 面：撤簿记 + 撤旧送达；无在途 → `false`。
#[app_core::tokio::test(crate = "app_core::tokio", flavor = "multi_thread", worker_threads = 2)]
async fn cancel_face_removes_pending_and_revokes() {
    let (dom, mut client, _got) = wired().await;
    let id = client
        .show(K::Demo("k"), confirm("X"), Duration::from_secs(60))
        .expect("发起");
    wait_effects(&dom, |e| has_open(e, id)).await;

    assert!(client.cancel(&K::Demo("k")), "有在途 → 受理");
    assert!(
        client.pending_id(&K::Demo("k")).is_none(),
        "簿记已清"
    );
    wait_effects(&dom, |e| has_close(e, id)).await;
    assert!(!client.cancel(&K::Demo("k")), "已无在途 → false");
}

// ---------------- task 6.1: 全链路一次性走通 ----------------

/// task 6.1：排队串行 + 超时兜底（开框起钟、default 回执与人工不可区分）
/// + 同键覆盖撤旧，在一条链上一次性走通（spec 对应 scenario 全覆盖）。
#[app_core::tokio::test(crate = "app_core::tokio", flavor = "multi_thread", worker_threads = 2)]
async fn full_chain_queue_timeout_supersede_in_one_pass() {
    let (dom, mut client, got) = wired().await;

    // ① K1 发起（Confirm, default=false, 长超时）→ 开框
    let a1 = client
        .show(K::Demo("k1"), confirm("1"), Duration::from_secs(60))
        .expect("发起");
    wait_effects(&dom, |e| has_open(e, a1)).await;

    // ② 同键覆盖撤旧：重发 K1 → 旧框撤销、新框接上
    let a2 = client
        .show(K::Demo("k1"), confirm("1b"), Duration::from_secs(60))
        .expect("重发");
    assert_ne!(a1, a2);
    assert_eq!(client.pending_id(&K::Demo("k1")), Some(a2), "簿记换新");
    wait_effects(&dom, |e| has_close(e, a1) && has_open(e, a2)).await;
    assert!(
        client
            .received(&Feedback {
                id: a1,
                answer: Answer::Confirm(true),
            })
            .is_none(),
        "旧框迟到回执对账为空"
    );

    // ③ 排队串行：K2 排在 a2 之后，不提前开框
    let spec2 = input("2", "orig");
    let k2 = client
        .show(K::Demo("k2"), spec2.clone(), Duration::from_millis(40))
        .expect("发起");
    settle(Duration::from_millis(120)).await;
    assert!(
        dom.take_effects().is_empty(),
        "K2 保持排队, 且排队期间不起钟 (40ms 早已过)"
    );
    assert!(
        recorded(&got).is_empty(),
        "排队期间零回执 (spec: 排队期间不计时)"
    );

    // ④ 人工答复 a2 → 对账返回业务键与答复；K2 此刻才开框
    assert!(dom.answer(a2, Answer::Confirm(true)), "人答受理");
    let r = wait_receipts(&got, 1).await;
    assert_eq!(
        client.received(&r[0]),
        Some((K::Demo("k1"), Answer::Confirm(true))),
        "回执经业务键对账"
    );
    wait_effects(&dom, |e| has_open(e, k2)).await;

    // ⑤ 超时兜底：K2 开框起钟 → 40ms 后按发起时指定的默认值回执，
    //    与"人工选默认值"不可区分（同值、同通路、发起方只见 Answer）。
    let r = wait_receipts(&got, 2).await;
    let (key, answer) = client.received(&r[1]).expect("兜底回执对账命中");
    assert_eq!(key, K::Demo("k2"));
    assert_eq!(
        answer,
        spec2.default_answer().expect("反馈框有默认值"),
        "超时按发起时指定的默认值回执, 与人工选默认值不可区分"
    );
    assert!(
        client.received(&r[1]).is_none(),
        "兜底回执同样一次性出账"
    );
    assert_eq!(client.pending_len(), 0, "全部出账");
    assert_eq!(recorded(&got).len(), 2, "全链恰两条回执");
}
