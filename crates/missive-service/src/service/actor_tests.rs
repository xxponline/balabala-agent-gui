//! actor 通路验证（clean-batch 组 2 的钉子，形态对齐 asset actor_tests）：
//!
//! - **慢存储不阻塞信箱**（spec: Message handler never blocks on storage /
//!   Slow storage does not stall other requests）：真 actor + 慢 SQLite，
//!   在途写期间无关 ask 立即直答。
//! - **fail-fast 有界信箱**：满即失败、不等待、消息带回；放行后积压照清。
//! - **typed 链路端到端**：watch 握手 → OpCall（嵌入式回执）→ 事件落推口。
//! - **工作区绑定 offload**：真 actor 上开库落地 + 切换清场。

use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use crate::contract::{
    Actor, ActorType, CompleteReq, CreateReq, GetState, MissivesChanged, OpCall,
    OpError, PushPort, SetWorkspaceReq, VmHandle, WatchReq,
};
use crate::ops::ParsedRequest;
use crate::service::{Fill, Gate, MissiveService, SERVICE_MAILBOX_BOUND};
use crate::store::{
    Missive, MissivePatch, MissiveStore, NewMissive, StoreError, sqlite::SqliteStore,
};
use kameo::actor::{ActorRef, PreparedActor};
use kameo::mailbox;

/// 捕获型推口（同步断言面）。
struct Probe(Mutex<Vec<MissivesChanged>>);

impl PushPort for Probe {
    fn push(&self, event: MissivesChanged) {
        self.0.lock().expect("probe poisoned").push(event);
    }
}

fn probe() -> Arc<Probe> {
    Arc::new(Probe(Mutex::new(Vec::new())))
}

fn probe_count(p: &Probe) -> usize {
    p.0.lock().expect("probe poisoned").len()
}

/// 真实起一个已装存储的 actor（工厂同款裸 prepare + 自身引用接线）。
fn spawn_with(store: Box<dyn MissiveStore>) -> ActorRef<MissiveService> {
    let pair = mailbox::bounded::<MissiveService>(SERVICE_MAILBOX_BOUND);
    let prepared = PreparedActor::new(pair);
    let me = prepared.actor_ref().clone();
    let mut svc = MissiveService::new().with_self_ref(me.clone());
    svc.install_store(store);
    let _join = prepared.spawn(svc);
    me
}

fn create_req(title: &str) -> CreateReq {
    CreateReq {
        title: title.into(),
        content: "c".into(),
        from: Actor {
            kind: ActorType::Agent,
            id: "agent-1".into(),
        },
        to: Actor {
            kind: ActorType::User,
            id: "operator".into(),
        },
        solution: None,
        project: None,
        prev: None,
    }
}

/// 发一个操作（tell + 嵌入式回执通道），返回执据。
fn call_op(
    me: &ActorRef<MissiveService>,
    req: ParsedRequest,
) -> tokio::sync::oneshot::Receiver<crate::contract::OpResult> {
    let (tx, rx) = tokio::sync::oneshot::channel();
    me.tell(OpCall { op: req, reply: tx })
        .try_send()
        .expect("空信箱必达");
    rx
}

/// 轮询断言（上限即失败, 不挂死）。
async fn wait_until(mut cond: impl FnMut() -> bool, secs: u64) -> bool {
    let deadline = Instant::now() + Duration::from_secs(secs);
    loop {
        if cond() {
            return true;
        }
        if Instant::now() >= deadline {
            return false;
        }
        tokio::time::sleep(Duration::from_millis(5)).await;
    }
}

// ---------------- 慢存储不阻塞信箱（spec 场景） ----------------

/// 慢存储：create 的同步写不在 actor 执行流上 —— 在途期间无关 ask
/// 立即直答（信箱没被 SQLite 独占）。
struct SlowStore {
    inner: Box<dyn MissiveStore>,
    delay: Duration,
}

impl MissiveStore for SlowStore {
    fn create(&mut self, missive: NewMissive) -> Result<Missive, StoreError> {
        std::thread::sleep(self.delay);
        self.inner.create(missive)
    }
    fn get(&mut self, id: i64) -> Result<Option<Missive>, StoreError> {
        self.inner.get(id)
    }
    fn list_active(&mut self) -> Result<Vec<Missive>, StoreError> {
        self.inner.list_active()
    }
    fn list_finished(&mut self) -> Result<Vec<Missive>, StoreError> {
        self.inner.list_finished()
    }
    fn update(&mut self, id: i64, patch: MissivePatch) -> Result<Option<Missive>, StoreError> {
        self.inner.update(id, patch)
    }
    fn set_status(&mut self, id: i64, to: crate::contract::Status) -> Result<(), StoreError> {
        self.inner.set_status(id, to)
    }
    fn successor_of(&mut self, id: i64) -> Result<Option<i64>, StoreError> {
        self.inner.successor_of(id)
    }
    fn delete_chain(&mut self, tail: i64) -> Result<usize, StoreError> {
        self.inner.delete_chain(tail)
    }
}

/// spec: Slow storage does not stall other requests —— 慢写在途时
/// get_state 立即直答；慢写最终落地并回执。
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn slow_storage_does_not_stall_other_requests() {
    let me = spawn_with(Box::new(SlowStore {
        inner: Box::new(SqliteStore::open_in_memory().expect("memory db")),
        delay: Duration::from_millis(300),
    }));

    let create_rx = call_op(&me, ParsedRequest::Create(create_req("slow")));
    // 让 create handler 先跑（offload 已起、写还在睡）。
    tokio::time::sleep(Duration::from_millis(50)).await;

    // 无关 ask 在慢写完成前立即直答（handler 没被同步 SQLite 独占）。
    let start = Instant::now();
    let state = me.ask(GetState).await.expect("get_state 立即直答");
    assert!(
        start.elapsed() < Duration::from_millis(200),
        "get_state 不得等慢写: {:?}",
        start.elapsed()
    );
    assert!(state.missives.is_empty(), "slow create has not landed yet");

    // 慢写最终落地并回执。
    let result = tokio::time::timeout(Duration::from_secs(5), create_rx)
        .await
        .expect("create 回执在截止内")
        .expect("回执通道在");
    let snapshot = result.expect("create accepted");
    assert_eq!(snapshot.missives.len(), 1);
}

// ---------------- fail-fast 有界信箱 ----------------

/// 信箱满 → 即刻失败（不背压等待）；消息带回可重试；放行后积压照清。
#[tokio::test]
async fn bounded_mailbox_fails_fast_when_full() {
    let (tx, rx) = tokio::sync::oneshot::channel();
    let pair = mailbox::bounded::<MissiveService>(4);
    let prepared = PreparedActor::new(pair);
    let me = prepared.actor_ref().clone();
    let svc = MissiveService::new().with_gate(rx);
    let _join = prepared.spawn(svc);

    // handler park 在 Gate 上 → 后续消息全部积压。
    me.tell(Gate).try_send().expect("首条必达");
    tokio::time::sleep(Duration::from_millis(20)).await;

    let start = Instant::now();
    let mut accepted = 0u32;
    let err = loop {
        match me.tell(Fill(accepted)).try_send() {
            Ok(()) => {
                accepted += 1;
                assert!(accepted < 64, "有界信箱必须很快拒绝（cap=4）");
            }
            Err(e) => break e,
        }
    };
    let waited = start.elapsed();
    assert!(
        waited < Duration::from_millis(50),
        "满信箱不得等待: {waited:?} (fail-fast)"
    );
    assert!(accepted >= 2, "容量内必须收得下 (cap=4 实际收 {accepted})");
    let msg = err.msg().expect("MailboxFull 把消息带回（观测面可重试）");
    drop(msg);

    // 放行 gate: 积压清空、actor 存活、后续可达。
    drop(tx);
    let mut recovered = false;
    for _ in 0..200 {
        if tokio::time::timeout(Duration::from_millis(50), me.ask(GetState))
            .await
            .is_ok_and(|r| r.is_ok())
        {
            recovered = true;
            break;
        }
    }
    assert!(recovered, "放行后 ask 恢复");
    assert!(me.is_alive(), "fail-fast 不得杀死 actor");
}

// ---------------- typed 链路端到端 ----------------

/// watch 握手先推当前快照；OpCall create → 回执直答 + 事件落推口；
/// complete 把行移出活跃面再推一帧。
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn watch_op_push_end_to_end() {
    let me = spawn_with(Box::new(SqliteStore::open_in_memory().expect("memory db")));
    let p = probe();
    me.tell(WatchReq {
        vm: VmHandle(p.clone()),
    })
    .try_send()
    .expect("握手必达");
    assert!(wait_until(|| probe_count(&p) >= 1, 5).await, "握手先推当前快照");

    let rx = call_op(&me, ParsedRequest::Create(create_req("e2e")));
    let result = tokio::time::timeout(Duration::from_secs(5), rx)
        .await
        .expect("回执在截止内")
        .expect("通道在");
    let snap = result.expect("create accepted");
    assert_eq!(snap.missives.len(), 1);
    let id = snap.missives[0].id;
    assert!(
        wait_until(|| probe_count(&p) >= 2, 5).await,
        "create 落地必推一帧"
    );

    let rx = call_op(&me, ParsedRequest::Complete(CompleteReq { id }));
    let result = tokio::time::timeout(Duration::from_secs(5), rx)
        .await
        .expect("回执在截止内")
        .expect("通道在");
    let snap = result.expect("complete accepted");
    assert!(snap.missives.is_empty(), "PhaseDone leaves the active side");
    assert_eq!(snap.finished.len(), 1);
}

/// 未绑定工作区：操作立即回 NoWorkspace（不阻塞、不落库）。
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn op_before_workspace_rejects_immediately() {
    let pair = mailbox::bounded::<MissiveService>(SERVICE_MAILBOX_BOUND);
    let prepared = PreparedActor::new(pair);
    let me = prepared.actor_ref().clone();
    let svc = MissiveService::new().with_self_ref(me.clone());
    let _join = prepared.spawn(svc);

    let rx = call_op(&me, ParsedRequest::Create(create_req("no ws")));
    let result = tokio::time::timeout(Duration::from_secs(5), rx)
        .await
        .expect("立即回执")
        .expect("通道在");
    assert_eq!(result.expect_err("rejected"), OpError::NoWorkspace);
}

/// 工作区绑定 offload：真 actor 上开库落地（空库清场帧 + 绑定完成帧），
/// 随后操作落在新库。
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn workspace_bind_offload_lands() {
    let dir = std::env::temp_dir().join(format!(
        "missive-actor-ws-{}-{}",
        std::process::id(),
        crate::store::now_ms()
    ));
    std::fs::create_dir_all(&dir).expect("temp ws");
    let me = spawn_with(Box::new(SqliteStore::open_in_memory().expect("memory db")));
    let p = probe();
    me.tell(WatchReq {
        vm: VmHandle(p.clone()),
    })
    .try_send()
    .expect("握手必达");

    me.tell(SetWorkspaceReq {
        workspace_dir: dir.clone(),
    })
    .try_send()
    .expect("绑定必达");

    // 等绑定落地（握手帧 + 清场帧 + 开库完成帧）再操作 —— 否则操作会
    // 落在清场后的空存储位（NoWorkspace）。
    assert!(wait_until(|| probe_count(&p) >= 3, 5).await, "绑定 offload 必落地");

    // 绑定完成后操作落在新库（内存库被替换）。
    let rx = call_op(&me, ParsedRequest::Create(create_req("bound")));
    let result = tokio::time::timeout(Duration::from_secs(5), rx)
        .await
        .expect("回执在截止内")
        .expect("通道在");
    let snap = result.expect("create accepted");
    assert_eq!(snap.missives.len(), 1, "操作落在绑定后的库");
    assert!(std::path::Path::new(&crate::store::store_path(&dir)).exists());

    let _ = std::fs::remove_file(crate::store::store_path(&dir));
    let _ = std::fs::remove_dir_all(&dir);
}