//! actor 通路验证（clean-batch 组 4 的钉子）：fail-fast 有界信箱 +
//! 嵌入式回执通道（搜索 ask 不阻塞信箱）。

use std::time::{Duration, Instant};

use crate::contract::{GetState, SearchCall};
use crate::service::{CppIndexService, Fill, Gate};
use app_core::kameo::actor::PreparedActor;
use app_core::kameo::mailbox;

/// 信箱满 → 即刻失败（不背压等待）；消息带回；放行后恢复。
#[app_core::tokio::test(crate = "app_core::tokio")]
async fn bounded_mailbox_fails_fast_when_full() {
    let (tx, rx) = app_core::tokio::sync::oneshot::channel();
    let pair = mailbox::bounded::<CppIndexService>(4);
    let prepared = PreparedActor::new(pair);
    let me = prepared.actor_ref().clone();
    let svc = CppIndexService::new().with_gate(rx);
    let _join = prepared.spawn(svc);

    me.tell(Gate).try_send().expect("首条必达");
    app_core::tokio::time::sleep(Duration::from_millis(20)).await;

    let start = Instant::now();
    let mut accepted = 0u32;
    let err = loop {
        match me.tell(Fill(accepted)).try_send() {
            Ok(()) => {
                accepted += 1;
                assert!(accepted < 64, "有界信箱必须很快拒绝 (cap=4)");
            }
            Err(e) => break e,
        }
    };
    assert!(
        start.elapsed() < Duration::from_millis(50),
        "满信箱不得等待"
    );
    assert!(accepted >= 2, "容量内收得下");
    drop(err.msg().expect("MailboxFull 带回消息"));

    drop(tx);
    let mut recovered = false;
    for _ in 0..200 {
        if app_core::tokio::time::timeout(Duration::from_millis(50), me.ask(GetState))
            .await
            .is_ok_and(|r| r.is_ok())
        {
            recovered = true;
            break;
        }
    }
    assert!(recovered, "放行后 ask 恢复");
    assert!(me.is_alive(), "fail-fast 不杀 actor");
}

/// 嵌入式回执通道：无进程时搜索立即直答空表（handler 不 await 进程）。
#[app_core::tokio::test(crate = "app_core::tokio", flavor = "multi_thread", worker_threads = 2)]
async fn search_without_process_answers_immediately() {
    let me = CppIndexService::spawn_bridged(None);
    let (tx, rx) = app_core::tokio::sync::oneshot::channel();
    me.tell(SearchCall {
        query: "q".into(),
        reply: tx,
    })
    .try_send()
    .expect("必达");
    let start = Instant::now();
    let hits = app_core::tokio::time::timeout(Duration::from_secs(2), rx)
        .await
        .expect("立即直答")
        .expect("通道在");
    assert!(
        start.elapsed() < Duration::from_millis(500),
        "无进程搜索不阻塞"
    );
    assert_eq!(hits.query, "q");
    assert!(hits.hits.is_empty());
}
