//! 服务状态机测试（change add-missive-service 3.1–3.5）：真实 SQLite 内存库
//! + 测试驱动阻塞池回投。
//!
//! `TestMessaging::run_spawned` 真跑 `spawn_blocking`，随后把
//! `missive.store_done` / `missive.workspace_opened` 喂回服务。

use std::sync::Arc;
use std::time::Duration;

use service_core::{Envelope, Service};

use crate::contract::{
    Actor, ActorType, ClaimReq, CompleteReq, CreateReq, DeleteReq, FinalizeReq, KIND_CHANGED,
    KIND_CLAIM, KIND_COMPLETE, KIND_CREATE, KIND_DELETE, KIND_FINALIZE, KIND_GET_STATE,
    KIND_OP_REPLY, KIND_SET_WORKSPACE, KIND_STORE_DONE, KIND_UPDATE, KIND_WATCH,
    KIND_WORKSPACE_OPENED, MissiveSnapshot, OpError, OpResult, SetWorkspaceReq, Status, UpdateReq,
    WatchReq,
};
use crate::service::MissiveService;
use crate::store::{
    Missive, MissivePatch, MissiveStore, NewMissive, StoreError, sqlite::SqliteStore,
};
use crate::testkit::{TestMessaging, ask_env, tell_env, test_ctx};

fn service() -> (MissiveService, Arc<TestMessaging>) {
    let (ctx, msg) = test_ctx(1);
    let mut svc = MissiveService::new(ctx);
    svc.install_store(Box::new(SqliteStore::open_in_memory().expect("memory db")));
    (svc, msg)
}

fn drive(svc: &mut MissiveService, env: Envelope) {
    drop(svc.handle(env));
}

/// 驱动阻塞池任务并把回投信封喂回服务（自愈到静默）。
fn settle(svc: &mut MissiveService, msg: &TestMessaging) {
    for _ in 0..8 {
        let ran = msg.run_spawned();
        let tells = msg.take_kinds(&[KIND_STORE_DONE, KIND_WORKSPACE_OPENED]);
        if tells.is_empty() && ran == 0 {
            break;
        }
        for env in tells {
            drive(svc, env);
        }
    }
}

/// 发一个 ask 并取回执（先 settle 再取唯一一条 `missive.op_reply`）。
fn op<T: std::any::Any + Send + Sync>(
    svc: &mut MissiveService,
    msg: &TestMessaging,
    kind: &'static str,
    req: T,
) -> OpResult {
    msg.take_kinds(&[KIND_OP_REPLY]);
    drive(svc, ask_env(kind, req));
    settle(svc, msg);
    let replies = msg.take_kinds(&[KIND_OP_REPLY]);
    assert_eq!(replies.len(), 1, "每次 ask 恰一条回执: {replies:?}");
    replies[0]
        .downcast::<OpResult>()
        .expect("reply payload = OpResult")
        .clone()
}

fn actor(kind: ActorType, id: &str) -> Actor {
    Actor {
        kind,
        id: id.to_string(),
    }
}

fn create_req(prev: Option<i64>) -> CreateReq {
    CreateReq {
        title: "a missive".into(),
        content: "please review".into(),
        from: actor(ActorType::Agent, "agent-1"),
        to: actor(ActorType::User, "opaque user#1"),
        solution: Some("solution:///tmp/s".into()),
        project: Some("project:///tmp/p".into()),
        prev,
    }
}

fn create(svc: &mut MissiveService, msg: &TestMessaging, prev: Option<i64>) -> OpResult {
    op(svc, msg, KIND_CREATE, create_req(prev))
}

/// 创建并返回新书信 id（创建后该书信可见）。
fn create_id(svc: &mut MissiveService, msg: &TestMessaging, prev: Option<i64>) -> i64 {
    let snapshot = create(svc, msg, prev).expect("create accepted");
    snapshot.missives.last().expect("new missive visible").id
}

fn complete(svc: &mut MissiveService, msg: &TestMessaging, id: i64) -> OpResult {
    op(svc, msg, KIND_COMPLETE, CompleteReq { id })
}

fn finalize(svc: &mut MissiveService, msg: &TestMessaging, id: i64) -> OpResult {
    op(svc, msg, KIND_FINALIZE, FinalizeReq { id })
}

/// 把一条链条推成 `PhaseDone` 尾（a→b→c），返回各 id。
fn completed_chain(svc: &mut MissiveService, msg: &TestMessaging) -> (i64, i64, i64) {
    let a = create_id(svc, msg, None);
    complete(svc, msg, a).expect("a phase done");
    let b = create_id(svc, msg, Some(a));
    complete(svc, msg, b).expect("b phase done");
    let c = create_id(svc, msg, Some(b));
    complete(svc, msg, c).expect("c phase done");
    (a, b, c)
}

// ---------- 3.1 create 的前驱位置 ----------

/// 3.1: PhaseDone 且无后继的前驱 → 接受，链完整；其余字段原样落地。
#[test]
fn create_accepts_phase_done_predecessor_without_successor() {
    let (mut svc, msg) = service();
    let a = create_id(&mut svc, &msg, None);
    complete(&mut svc, &msg, a).expect("complete a");
    let snapshot = create(&mut svc, &msg, Some(a)).expect("successor accepted");
    let b = snapshot.missives.last().expect("b visible");
    assert_eq!(b.prev, Some(a), "predecessor link intact");
    assert_eq!(b.status, Status::New);
    assert_eq!(b.from.id, "agent-1");
    assert_eq!(b.to.id, "opaque user#1", "opaque id stored verbatim");
    assert_eq!(b.solution.as_deref(), Some("solution:///tmp/s"));
}

/// 3.1: 前驱仍在 `new` → 拒绝且不落库。
#[test]
fn create_rejects_predecessor_in_new() {
    let (mut svc, msg) = service();
    let a = create_id(&mut svc, &msg, None);
    let error = create(&mut svc, &msg, Some(a)).expect_err("rejected");
    assert_eq!(
        error,
        OpError::PredecessorNotPhaseDone {
            id: a,
            status: Status::New
        }
    );
    let state = op(&mut svc, &msg, KIND_GET_STATE, ());
    let snapshot = state.expect("state");
    assert_eq!(
        snapshot.missives.len(),
        1,
        "only the original missive exists"
    );
}

/// 3.1: 前驱已有后继 → 拒绝（链条保持线性）。
#[test]
fn create_rejects_predecessor_with_successor() {
    let (mut svc, msg) = service();
    let a = create_id(&mut svc, &msg, None);
    complete(&mut svc, &msg, a).expect("complete a");
    create_id(&mut svc, &msg, Some(a));
    let error = create(&mut svc, &msg, Some(a)).expect_err("second successor rejected");
    assert_eq!(error, OpError::PredecessorHasSuccessor(a));
}

/// 3.1: 未知前驱 → 拒绝且不落库。
#[test]
fn create_rejects_unknown_predecessor() {
    let (mut svc, msg) = service();
    let before = op(&mut svc, &msg, KIND_GET_STATE, ());
    let error = create(&mut svc, &msg, Some(4242)).expect_err("unknown predecessor");
    assert_eq!(error, OpError::PredecessorMissing(4242));
    let after = op(&mut svc, &msg, KIND_GET_STATE, ()).expect("state");
    assert_eq!(
        after.missives,
        before.expect("state before").missives,
        "nothing stored"
    );
}

// ---------- 3.2 前向状态机 ----------

/// 3.2: claim 把 new 推到 processing（仍可见）。
#[test]
fn claim_moves_new_to_processing() {
    let (mut svc, msg) = service();
    let a = create_id(&mut svc, &msg, None);
    let snapshot = op(&mut svc, &msg, KIND_CLAIM, ClaimReq { id: a }).expect("claim");
    assert_eq!(snapshot.missives[0].status, Status::Processing);
}

/// 3.2: 人类路径 complete 从 new 直接到 PhaseDone（跳过 processing）。
#[test]
fn complete_skips_processing_on_human_path() {
    let (mut svc, msg) = service();
    let a = create_id(&mut svc, &msg, None);
    let snapshot = complete(&mut svc, &msg, a).expect("complete from new");
    assert!(snapshot.missives.is_empty(), "PhaseDone leaves the view");
}

/// 3.2: 后退转移被拒绝（claim 已完成的书信）。
#[test]
fn claim_on_finished_missive_is_rejected() {
    let (mut svc, msg) = service();
    let a = create_id(&mut svc, &msg, None);
    complete(&mut svc, &msg, a).expect("complete");
    let error = op(&mut svc, &msg, KIND_CLAIM, ClaimReq { id: a }).expect_err("backward");
    assert_eq!(
        error,
        OpError::IllegalTransition {
            id: a,
            from: Status::PhaseDone,
            to: Status::Processing
        }
    );
}

/// 3.2: finalize 拒绝有后继的书信（只能收口尾节点）。
#[test]
fn finalize_rejects_missive_with_successor() {
    let (mut svc, msg) = service();
    let a = create_id(&mut svc, &msg, None);
    complete(&mut svc, &msg, a).expect("a done");
    create_id(&mut svc, &msg, Some(a));
    let error = finalize(&mut svc, &msg, a).expect_err("not tail");
    assert_eq!(error, OpError::NotTail(a));
}

/// 3.2: finalize 拒绝非 PhaseDone 书信。
#[test]
fn finalize_rejects_non_phase_done_missive() {
    let (mut svc, msg) = service();
    let a = create_id(&mut svc, &msg, None);
    let error = finalize(&mut svc, &msg, a).expect_err("still new");
    assert_eq!(
        error,
        OpError::IllegalTransition {
            id: a,
            from: Status::New,
            to: Status::Done
        }
    );
}

/// 3.2: 三张链条收口后删除尾 → 三张全消失（用前驱缺失反证已删）。
#[test]
fn delete_done_tail_removes_whole_chain() {
    let (mut svc, msg) = service();
    let (a, b, c) = completed_chain(&mut svc, &msg);
    finalize(&mut svc, &msg, c).expect("finalize tail");
    op(&mut svc, &msg, KIND_DELETE, DeleteReq { id: c }).expect("delete cascade");
    // 所有节点已不存在：拿任意旧 id 作前驱必须报 missing（且顺着 a 也查不到）。
    for id in [a, b, c] {
        let error = create(&mut svc, &msg, Some(id)).expect_err("chain gone");
        assert_eq!(error, OpError::PredecessorMissing(id));
    }
}

/// 3.2: 非 Done 书信不能删（PhaseDone 也拒绝）。
#[test]
fn delete_rejects_non_done_missive() {
    let (mut svc, msg) = service();
    let a = create_id(&mut svc, &msg, None);
    complete(&mut svc, &msg, a).expect("phase done");
    let error = op(&mut svc, &msg, KIND_DELETE, DeleteReq { id: a }).expect_err("not done");
    assert_eq!(error, OpError::NotDone(a));
    // 链条未被破坏：a 仍可作前驱。
    create(&mut svc, &msg, Some(a)).expect("still there");
}

// ---------- 3.4 watch / 发布 ----------

/// 3.4: 订阅握手先给当前快照；create 推送含新书信；get_state 冷启动可读。
#[test]
fn watch_publishes_snapshot_after_create() {
    let (mut svc, msg) = service();
    drive(&mut svc, tell_env(KIND_WATCH, WatchReq));
    let handshake = msg.take_kinds(&[KIND_CHANGED]);
    assert_eq!(handshake.len(), 1, "handshake emits the current snapshot");

    let id = create_id(&mut svc, &msg, None);
    let events = msg.take_kinds(&[KIND_CHANGED]);
    assert_eq!(events.len(), 1, "one snapshot-carrying event");
    let changed = events[0]
        .downcast::<crate::contract::MissivesChanged>()
        .expect("MissivesChanged");
    assert_eq!(changed.0.missives.len(), 1);
    assert_eq!(changed.0.missives[0].id, id);

    let state = op(&mut svc, &msg, KIND_GET_STATE, ()).expect("cold read");
    assert_eq!(state.missives[0].id, id);
}

/// 3.4/8.x: 收口把链条从活跃面移到历史面并推状态变化；真正无变化的
/// 操作不推消息。
#[test]
fn finalize_moves_chain_to_history_and_identical_operation_publishes_nothing() {
    let (mut svc, msg) = service();
    drive(&mut svc, tell_env(KIND_WATCH, WatchReq));
    msg.take_kinds(&[KIND_CHANGED]);

    let (a, _b, c) = completed_chain(&mut svc, &msg);
    // complete 已把三张移出可见集 —— 最后一次 complete 后必须推过事件。
    let after_complete = msg.take_kinds(&[KIND_CHANGED]);
    assert!(!after_complete.is_empty(), "completing removes rows");

    // 收口改变历史面状态（PhaseDone → Done）→ 必须推一次。
    msg.clear();
    finalize(&mut svc, &msg, c).expect("finalize");
    let events = msg.take_kinds(&[KIND_CHANGED]);
    assert_eq!(events.len(), 1, "finalize publishes the history change");
    let changed = events[0]
        .downcast::<crate::contract::MissivesChanged>()
        .expect("MissivesChanged");
    assert!(changed.0.missives.is_empty(), "active side is empty");
    assert_eq!(
        changed
            .0
            .finished
            .iter()
            .find(|t| t.id == c)
            .map(|t| t.status),
        Some(Status::Done),
        "tail finalized in the history side"
    );

    // 真正无变化的操作（空内容补丁）→ 不推。
    op(
        &mut svc,
        &msg,
        KIND_UPDATE,
        UpdateReq {
            id: a,
            title: None,
            content: None,
            from: None,
            to: None,
            solution: None,
            project: None,
        },
    )
    .expect("no-op update");
    assert!(
        msg.take_kinds(&[KIND_CHANGED]).is_empty(),
        "identical snapshot publishes nothing"
    );

    let state = op(&mut svc, &msg, KIND_GET_STATE, ()).expect("state");
    assert!(
        state.missives.is_empty(),
        "no missive of the chain remains active"
    );
    assert_eq!(
        state.finished.len(),
        3,
        "whole chain kept in the history side"
    );
}

// ---------- 3.5 工作区作用域 ----------

fn temp_ws(tag: &str) -> std::path::PathBuf {
    let dir = std::env::temp_dir().join(format!(
        "missives-ws-{tag}-{}-{}",
        std::process::id(),
        crate::store::now_ms()
    ));
    std::fs::create_dir_all(&dir).expect("temp workspace");
    dir
}

/// 8.x: 历史面按状态收录 PhaseDone/Done，排序稳定。
#[test]
fn finished_side_carries_completed_missives() {
    let (mut svc, msg) = service();
    let (a, b, c) = completed_chain(&mut svc, &msg);
    finalize(&mut svc, &msg, c).expect("finalize");
    let state = op(&mut svc, &msg, KIND_GET_STATE, ()).expect("state");
    assert!(state.missives.is_empty(), "nothing active");
    let statuses: Vec<(i64, Status)> = state.finished.iter().map(|t| (t.id, t.status)).collect();
    assert_eq!(
        statuses,
        vec![
            (a, Status::PhaseDone),
            (b, Status::PhaseDone),
            (c, Status::Done)
        ],
        "history side ordered by id with final statuses"
    );
}

/// 3.5: 切换工作区 → 视图切换存储；切回 → 原工作区书信仍在。
#[test]
fn workspace_switch_changes_the_missive_set() {
    let ws_a = temp_ws("a");
    let ws_b = temp_ws("b");
    let (mut svc, msg) = service();
    drive(
        &mut svc,
        tell_env(
            KIND_SET_WORKSPACE,
            SetWorkspaceReq {
                workspace_dir: ws_a.clone(),
            },
        ),
    );
    settle(&mut svc, &msg);
    let a = create_id(&mut svc, &msg, None);
    complete(&mut svc, &msg, a).expect("a phase done");
    let b = create_id(&mut svc, &msg, Some(a));

    drive(
        &mut svc,
        tell_env(
            KIND_SET_WORKSPACE,
            SetWorkspaceReq {
                workspace_dir: ws_b.clone(),
            },
        ),
    );
    settle(&mut svc, &msg);
    let empty = op(&mut svc, &msg, KIND_GET_STATE, ()).expect("state b");
    assert!(empty.missives.is_empty(), "workspace B has no missives");

    drive(
        &mut svc,
        tell_env(
            KIND_SET_WORKSPACE,
            SetWorkspaceReq {
                workspace_dir: ws_a.clone(),
            },
        ),
    );
    settle(&mut svc, &msg);
    let back = op(&mut svc, &msg, KIND_GET_STATE, ()).expect("state a");
    assert_eq!(
        back.missives.len(),
        1,
        "workspace A active missives restored"
    );
    assert_eq!(back.missives[0].id, b, "the successor is the active row");
    assert_eq!(back.missives[0].prev, Some(a), "predecessor link intact");
    assert_eq!(back.missives[0].status, Status::New, "status intact");
    assert_eq!(back.finished.len(), 1, "history side restored too");
    assert_eq!(back.finished[0].id, a);
    assert_eq!(back.finished[0].status, Status::PhaseDone);
    // 前驱状态同样持久：完成 b 要求 a 已 PhaseDone（隐含读的是重启后的库）。
    complete(&mut svc, &msg, b).expect("a is still PhaseDone after reopening the db");

    let _ = std::fs::remove_file(crate::store::store_path(&ws_a));
    let _ = std::fs::remove_dir_all(&ws_a);
    let _ = std::fs::remove_dir_all(&ws_b);
}

/// 3.5: 未绑定时写操作立即回 `NoWorkspace`（不落库、不阻塞）。
#[test]
fn write_before_workspace_is_rejected() {
    let (ctx, msg) = test_ctx(2);
    let mut svc = MissiveService::new(ctx);
    let error = create(&mut svc, &msg, None).expect_err("no workspace");
    assert_eq!(error, OpError::NoWorkspace);
}

// ---------- 3.3 阻塞池纪律 ----------

/// 慢存储：证明 create 的同步写不在 handler 线程上。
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
    fn set_status(&mut self, id: i64, to: Status) -> Result<(), StoreError> {
        self.inner.set_status(id, to)
    }
    fn successor_of(&mut self, id: i64) -> Result<Option<i64>, StoreError> {
        self.inner.successor_of(id)
    }
    fn delete_chain(&mut self, tail: i64) -> Result<usize, StoreError> {
        self.inner.delete_chain(tail)
    }
}

/// 3.3: 慢写不阻塞 handler —— 中间到达的无关请求立即得到回执。
#[test]
fn slow_storage_does_not_stall_other_requests() {
    let (ctx, msg) = test_ctx(3);
    let mut svc = MissiveService::new(ctx);
    svc.install_store(Box::new(SlowStore {
        inner: Box::new(SqliteStore::open_in_memory().expect("memory db")),
        delay: Duration::from_millis(200),
    }));

    msg.take_kinds(&[KIND_OP_REPLY]);
    drive(&mut svc, ask_env(KIND_CREATE, create_req(None)));
    assert!(
        msg.take_kinds(&[KIND_OP_REPLY]).is_empty(),
        "create is still in the blocking pool, not completed inline"
    );

    // 无关请求在慢写完成前得到回执（handler 没被同步 SQLite 独占）。
    drive(&mut svc, ask_env(KIND_GET_STATE, ()));
    let replies = msg.take_kinds(&[KIND_OP_REPLY]);
    assert_eq!(replies.len(), 1, "get_state answered immediately");
    let state = replies[0]
        .downcast::<OpResult>()
        .expect("OpResult")
        .clone()
        .expect("ok");
    assert!(state.missives.is_empty(), "slow create has not landed yet");

    // 慢写最终落地并回执。
    settle(&mut svc, &msg);
    let replies = msg.take_kinds(&[KIND_OP_REPLY]);
    assert_eq!(replies.len(), 1, "create reply arrives after the write");
    let snapshot: MissiveSnapshot = replies[0]
        .downcast::<OpResult>()
        .expect("OpResult")
        .clone()
        .expect("ok");
    assert_eq!(snapshot.missives.len(), 1);
}
