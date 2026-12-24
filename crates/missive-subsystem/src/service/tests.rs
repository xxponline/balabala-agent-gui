//! 服务状态机测试（change add-missive-subsystem 3.1–3.5；clean-batch 改
//! **纯核直驱**形态）：真实 SQLite 内存库 + 内联落地缝（`self_ref` 缺位
//! ⇒ 存储工作内联跑、结果直接落地 —— 状态机语义与 actor 通路逐字一致）。
//!
//! "喂消息、断状态"：操作经 `on_op` + oneshot 回执，推送经捕获型推口，
//! 工作区经 `on_set_workspace`。慢存储不阻塞信箱 / fail-fast 的钉在
//! `actor_tests`（真 actor）上验。

use std::sync::{Arc, Mutex};

use app_core::vocab::ExecutedBy;

use crate::contract::{
    ACTION_OPEN, Actor, ActorType, ClaimReq, CompleteReq, CreateReq, DeleteReq, FinalizeReq,
    MissiveEvents, MissiveSnapshot, MissiveType, MissivesChanged, OpError, OpResult,
    SetWorkspaceReq, Status, UpdateReq,
};
use crate::ops::ParsedRequest;
use crate::service::MissiveService;
use crate::store::sqlite::SqliteStore;

/// 捕获型推口（同步断言面）。
#[derive(Clone, Default)]
struct PushCapture(Arc<Mutex<Vec<MissivesChanged>>>);

impl MissiveEvents for PushCapture {
    fn push_missives(&self, event: MissivesChanged) {
        self.0.lock().expect("capture poisoned").push(event);
    }
}

impl PushCapture {
    fn take(&self) -> Vec<MissivesChanged> {
        std::mem::take(&mut *self.0.lock().expect("capture poisoned"))
    }
    fn clear(&self) {
        self.0.lock().expect("capture poisoned").clear();
    }
}

fn service() -> (MissiveService, PushCapture) {
    let mut svc = MissiveService::new();
    svc.install_store(Box::new(SqliteStore::open_in_memory().expect("memory db")));
    (svc, PushCapture::default())
}

fn watch(svc: &mut MissiveService, cap: &PushCapture) {
    svc.on_watch(Arc::new(cap.clone()));
}

/// 发一个操作并取回执（内联缝：落地同步完成，oneshot 必有值）。
fn op(svc: &mut MissiveService, req: ParsedRequest) -> OpResult {
    let (tx, mut rx) = app_core::tokio::sync::oneshot::channel();
    svc.on_op(req, Some(tx));
    rx.try_recv().expect("纯核内联落地必有回执")
}

fn get_state(svc: &MissiveService) -> MissiveSnapshot {
    svc.snapshot()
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
        missive_type: Default::default(),
        from_session: None,
        to_session: None,
        from: actor(ActorType::Agent, "agent-1"),
        to: actor(ActorType::User, "opaque user#1"),
        solution: Some("solution:///tmp/s".into()),
        project: Some("project:///tmp/p".into()),
        prev,
    }
}

fn create(svc: &mut MissiveService, prev: Option<i64>) -> OpResult {
    op(svc, ParsedRequest::Create(create_req(prev)))
}

/// 创建并返回新书信 id（创建后该书信可见）。
fn create_id(svc: &mut MissiveService, prev: Option<i64>) -> i64 {
    let snapshot = create(svc, prev).expect("create accepted");
    snapshot.missives.last().expect("new missive visible").id
}

fn complete(svc: &mut MissiveService, id: i64) -> OpResult {
    op(svc, ParsedRequest::Complete(CompleteReq { id }))
}

fn finalize(svc: &mut MissiveService, id: i64) -> OpResult {
    op(svc, ParsedRequest::Finalize(FinalizeReq { id }))
}

/// 把一条链条推成 `PhaseDone` 尾（a→b→c），返回各 id。
fn completed_chain(svc: &mut MissiveService) -> (i64, i64, i64) {
    let a = create_id(svc, None);
    complete(svc, a).expect("a phase done");
    let b = create_id(svc, Some(a));
    complete(svc, b).expect("b phase done");
    let c = create_id(svc, Some(b));
    complete(svc, c).expect("c phase done");
    (a, b, c)
}

// ---------- add-structured-ask-questions 1.4: content 按体裁校验收口 ----------

/// 1.4: 合法 ask payload 创建被收下（体裁 + 会话对落地，spec 场景
/// "A well-formed questions payload is accepted"）。
#[test]
fn create_accepts_well_formed_ask_payload() {
    let (mut svc, _cap) = service();
    let mut req = create_req(None);
    req.missive_type = MissiveType::AskQuestions;
    req.content = r#"{"questions":[{"title":"用哪个方案？","content":"正文"}]}"#.into();
    req.from_session = Some("project:///p\x1fmain".into());
    let snapshot = op(&mut svc, ParsedRequest::Create(req)).expect("well-formed ask accepted");
    let created = snapshot.missives.last().expect("visible");
    assert_eq!(created.missive_type, MissiveType::AskQuestions);
    assert_eq!(
        created.from_session.as_deref(),
        Some("project:///p\x1fmain")
    );
    assert!(created.content.contains("用哪个方案？"), "payload 落地");
}

/// 1.4: 非法 ask content → 点名拒绝且不落库（spec 场景
/// "Typed content failing its schema is rejected"）。
#[test]
fn create_rejects_malformed_ask_content_without_storing() {
    let (mut svc, _cap) = service();
    let mut req = create_req(None);
    req.missive_type = MissiveType::AskQuestions;
    req.content = r#"{"questions":[{"content":"缺标题"}]}"#.into();
    let err = op(&mut svc, ParsedRequest::Create(req)).expect_err("rejected");
    assert!(matches!(err, OpError::InvalidContent(_)), "{err:?}");
    assert!(
        err.to_string().contains("questions[0].title"),
        "点名违规处: {err}"
    );
    let snapshot = get_state(&svc);
    assert!(snapshot.missives.is_empty(), "nothing stored");
    assert!(snapshot.finished.is_empty(), "nothing stored");
}

/// 1.4: 内容 update 按现记录体裁校验 —— ack 记录的坏 content 被拒且
/// 记录不变（spec 场景 "A typed content update is rejected on the same rule"）。
#[test]
fn content_update_rejects_invalid_ack_and_keeps_record() {
    let (mut svc, _cap) = service();
    let mut req = create_req(None);
    req.missive_type = MissiveType::AckQuestions;
    req.content = "[1] 用哪个方案？\n方案 A".into();
    let original = req.content.clone();
    let snapshot = op(&mut svc, ParsedRequest::Create(req)).expect("valid ack accepted");
    let id = snapshot.missives.last().expect("visible").id;

    let update = UpdateReq {
        id,
        title: None,
        content: Some("没有题头的裸文本".into()),
        from: None,
        to: None,
        solution: None,
        project: None,
    };
    let err = op(&mut svc, ParsedRequest::Update(update)).expect_err("rejected");
    assert!(matches!(err, OpError::InvalidContent(_)), "{err:?}");
    assert!(err.to_string().contains("question header"), "点名: {err}");

    let snapshot = get_state(&svc);
    let kept = snapshot.missives.first().expect("record still there");
    assert_eq!(kept.id, id);
    assert_eq!(kept.content, original, "content unchanged");
}

// ---------- 3.1 create 的前驱位置 ----------

/// 3.1: PhaseDone 且无后继的前驱 → 接受，链完整；其余字段原样落地。
#[test]
fn create_accepts_phase_done_predecessor_without_successor() {
    let (mut svc, _cap) = service();
    let a = create_id(&mut svc, None);
    complete(&mut svc, a).expect("complete a");
    let snapshot = create(&mut svc, Some(a)).expect("successor accepted");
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
    let (mut svc, _cap) = service();
    let a = create_id(&mut svc, None);
    let error = create(&mut svc, Some(a)).expect_err("rejected");
    assert_eq!(
        error,
        OpError::PredecessorNotPhaseDone {
            id: a,
            status: Status::New
        }
    );
    let snapshot = get_state(&svc);
    assert_eq!(
        snapshot.missives.len(),
        1,
        "only the original missive exists"
    );
}

/// 3.1: 前驱已有后继 → 拒绝（链条保持线性）。
#[test]
fn create_rejects_predecessor_with_successor() {
    let (mut svc, _cap) = service();
    let a = create_id(&mut svc, None);
    complete(&mut svc, a).expect("complete a");
    create_id(&mut svc, Some(a));
    let error = create(&mut svc, Some(a)).expect_err("second successor rejected");
    assert_eq!(error, OpError::PredecessorHasSuccessor(a));
}

/// 3.1: 未知前驱 → 拒绝且不落库。
#[test]
fn create_rejects_unknown_predecessor() {
    let (mut svc, _cap) = service();
    let before = get_state(&svc);
    let error = create(&mut svc, Some(4242)).expect_err("unknown predecessor");
    assert_eq!(error, OpError::PredecessorMissing(4242));
    let after = get_state(&svc);
    assert_eq!(after.missives, before.missives, "nothing stored");
}

// ---------- 3.2 前向状态机 ----------

/// 3.2: claim 把 new 推到 processing（仍可见）。
#[test]
fn claim_moves_new_to_processing() {
    let (mut svc, _cap) = service();
    let a = create_id(&mut svc, None);
    let snapshot = op(&mut svc, ParsedRequest::Claim(ClaimReq { id: a })).expect("claim");
    assert_eq!(snapshot.missives[0].status, Status::Processing);
}

/// 3.2: 人类路径 complete 从 new 直接到 PhaseDone（跳过 processing）。
#[test]
fn complete_skips_processing_on_human_path() {
    let (mut svc, _cap) = service();
    let a = create_id(&mut svc, None);
    let snapshot = complete(&mut svc, a).expect("complete from new");
    assert!(snapshot.missives.is_empty(), "PhaseDone leaves the view");
}

/// 3.2: 后退转移被拒绝（claim 已完成的书信）。
#[test]
fn claim_on_finished_missive_is_rejected() {
    let (mut svc, _cap) = service();
    let a = create_id(&mut svc, None);
    complete(&mut svc, a).expect("complete");
    let error = op(&mut svc, ParsedRequest::Claim(ClaimReq { id: a })).expect_err("backward");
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
    let (mut svc, _cap) = service();
    let a = create_id(&mut svc, None);
    complete(&mut svc, a).expect("a done");
    create_id(&mut svc, Some(a));
    let error = finalize(&mut svc, a).expect_err("not tail");
    assert_eq!(error, OpError::NotTail(a));
}

/// 3.2: finalize 拒绝非 PhaseDone 书信。
#[test]
fn finalize_rejects_non_phase_done_missive() {
    let (mut svc, _cap) = service();
    let a = create_id(&mut svc, None);
    let error = finalize(&mut svc, a).expect_err("still new");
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
    let (mut svc, _cap) = service();
    let (a, b, c) = completed_chain(&mut svc);
    finalize(&mut svc, c).expect("finalize tail");
    op(&mut svc, ParsedRequest::Delete(DeleteReq { id: c })).expect("delete cascade");
    // 所有节点已不存在：拿任意旧 id 作前驱必须报 missing（且顺着 a 也查不到）。
    for id in [a, b, c] {
        let error = create(&mut svc, Some(id)).expect_err("chain gone");
        assert_eq!(error, OpError::PredecessorMissing(id));
    }
}

/// 3.2: 非 Done 书信不能删（PhaseDone 也拒绝）。
#[test]
fn delete_rejects_non_done_missive() {
    let (mut svc, _cap) = service();
    let a = create_id(&mut svc, None);
    complete(&mut svc, a).expect("phase done");
    let error = op(&mut svc, ParsedRequest::Delete(DeleteReq { id: a })).expect_err("not done");
    assert_eq!(error, OpError::NotDone(a));
    // 链条未被破坏：a 仍可作前驱。
    create(&mut svc, Some(a)).expect("still there");
}

// ---------- 3.4 watch / 发布 ----------

/// 3.4: 订阅握手先给当前快照；create 推送含新书信；冷启动可读。
#[test]
fn watch_publishes_snapshot_after_create() {
    let (mut svc, cap) = service();
    watch(&mut svc, &cap);
    let handshake = cap.take();
    assert_eq!(handshake.len(), 1, "handshake emits the current snapshot");

    let id = create_id(&mut svc, None);
    let events = cap.take();
    assert_eq!(events.len(), 1, "one snapshot-carrying event");
    assert_eq!(events[0].0.missives.len(), 1);
    assert_eq!(events[0].0.missives[0].id, id);

    let state = get_state(&svc);
    assert_eq!(state.missives[0].id, id);
}

/// 3.4/8.x: 收口把链条从活跃面移到历史面并推状态变化；真正无变化的
/// 操作不推消息。
#[test]
fn finalize_moves_chain_to_history_and_identical_operation_publishes_nothing() {
    let (mut svc, cap) = service();
    watch(&mut svc, &cap);
    cap.take();

    let (a, _b, c) = completed_chain(&mut svc);
    // complete 已把三张移出可见集 —— 最后一次 complete 后必须推过事件。
    let after_complete = cap.take();
    assert!(!after_complete.is_empty(), "completing removes rows");

    // 收口改变历史面状态（PhaseDone → Done）→ 必须推一次。
    cap.clear();
    finalize(&mut svc, c).expect("finalize");
    let events = cap.take();
    assert_eq!(events.len(), 1, "finalize publishes the history change");
    assert!(events[0].0.missives.is_empty(), "active side is empty");
    assert_eq!(
        events[0]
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
        ParsedRequest::Update(UpdateReq {
            id: a,
            title: None,
            content: None,
            from: None,
            to: None,
            solution: None,
            project: None,
        }),
    )
    .expect("no-op update");
    assert!(
        cap.take().is_empty(),
        "identical snapshot publishes nothing"
    );

    let state = get_state(&svc);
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
    let (mut svc, _cap) = service();
    let (a, b, c) = completed_chain(&mut svc);
    finalize(&mut svc, c).expect("finalize");
    let state = get_state(&svc);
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

/// change missive-row-context-menu 1.3（spec: Published missive rows declare
/// an open action / Chain reads carry the descriptor from the same source）：
/// 发布快照的活跃侧与已完成侧每行**恰带一条**描述符 —— id `open`、label
/// `打开`、`ExecutedBy::View`；链读回执经同一收口（D2 `From<Missive>`）
/// 同源携带（两面混态成员齐）。
#[test]
fn published_rows_carry_exactly_one_open_descriptor() {
    fn assert_open_descriptor(row: &crate::contract::MissiveInfo, side: &str) {
        assert_eq!(row.actions.len(), 1, "{side} 行 {} 恰带一条描述符", row.id);
        let desc = &row.actions[0];
        assert_eq!(desc.id, ACTION_OPEN, "动作 id = open（按 id 路由）");
        assert_eq!(desc.label, "打开", "label 归服务");
        assert_eq!(
            desc.execution,
            ExecutedBy::View,
            "view-executed ⇒ 零 invoke"
        );
        assert!(desc.checked.is_none(), "非开关项");
        assert!(desc.children.is_empty(), "平铺单项，无子菜单");
    }

    let (mut svc, _cap) = service();
    // A(PhaseDone) → B(new)：活跃侧与已完成侧同帧非空。用 `ask_questions`
    // 体裁（恒只带 `打开` 一条），避开 common-new 的 转发/完成 附加项。
    let typed = |prev: Option<i64>| {
        let mut req = create_req(prev);
        req.missive_type = MissiveType::AskQuestions;
        req.content = r#"{"questions":[{"title":"t","content":"c"}]}"#.into();
        ParsedRequest::Create(req)
    };
    let a = op(&mut svc, typed(None))
        .expect("create accepted")
        .missives
        .last()
        .expect("new missive visible")
        .id;
    complete(&mut svc, a).expect("a phase done");
    let b = op(&mut svc, typed(Some(a)))
        .expect("create accepted")
        .missives
        .last()
        .expect("new missive visible")
        .id;

    let state = get_state(&svc);
    assert_eq!(state.missives.len(), 1, "活跃侧一行");
    assert_eq!(state.finished.len(), 1, "已完成侧一行");
    assert_eq!(state.missives[0].id, b, "活跃侧 = 尾节点");
    assert_eq!(state.finished[0].id, a, "已完成侧 = 前驱");
    for row in &state.missives {
        assert_open_descriptor(row, "活跃侧");
    }
    for row in &state.finished {
        assert_open_descriptor(row, "已完成侧");
    }

    // 链读回执同源（D2 单一收口）：head→tail 两面混态成员各自携带。
    let store = svc.store.as_ref().expect("store installed").clone();
    let mut guard = store.lock().expect("store lock");
    let chain = super::walk_chain(guard.as_mut(), b).expect("chain read");
    drop(guard);
    assert_eq!(
        chain.iter().map(|m| m.id).collect::<Vec<_>>(),
        vec![a, b],
        "链读 head→tail 有序"
    );
    for row in &chain {
        assert_open_descriptor(row, "链读回执");
    }
}

/// 3.5: 切换工作区 → 视图切换存储；切回 → 原工作区书信仍在。
#[test]
fn workspace_switch_changes_the_missive_set() {
    let ws_a = temp_ws("a");
    let ws_b = temp_ws("b");
    let (mut svc, _cap) = service();
    svc.on_set_workspace(SetWorkspaceReq {
        workspace_dir: ws_a.clone(),
    });
    let a = create_id(&mut svc, None);
    complete(&mut svc, a).expect("a phase done");
    let b = create_id(&mut svc, Some(a));

    svc.on_set_workspace(SetWorkspaceReq {
        workspace_dir: ws_b.clone(),
    });
    let empty = get_state(&svc);
    assert!(empty.missives.is_empty(), "workspace B has no missives");

    svc.on_set_workspace(SetWorkspaceReq {
        workspace_dir: ws_a.clone(),
    });
    let back = get_state(&svc);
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
    complete(&mut svc, b).expect("a is still PhaseDone after reopening the db");

    let _ = std::fs::remove_file(crate::store::store_path(&ws_a));
    let _ = std::fs::remove_dir_all(&ws_a);
    let _ = std::fs::remove_dir_all(&ws_b);
}

/// 3.5: 未绑定时写操作立即回 `NoWorkspace`（不落库、不阻塞）。
#[test]
fn write_before_workspace_is_rejected() {
    let mut svc = MissiveService::new();
    let error = create(&mut svc, None).expect_err("no workspace");
    assert_eq!(error, OpError::NoWorkspace);
}

/// 工作区切换 supersede 在途操作：旧代结果不落地，调用方得到明确错误
/// （而非等 timeout）—— 纯核缝下直接模拟代数前进 + 旧代回投。
#[test]
fn stale_store_done_is_rejected_with_named_error() {
    let (mut svc, cap) = service();
    watch(&mut svc, &cap);
    cap.take();
    let stale_seq = svc.seq;
    svc.seq += 1; // 模拟工作区切换使代数前进
    let (tx, mut rx) = app_core::tokio::sync::oneshot::channel();
    svc.on_store_done(crate::service::StoreDone {
        seq: stale_seq,
        result: Ok(MissiveSnapshot::default()),
        reply: Some(tx),
    });
    let result = rx.try_recv().expect("旧代回投必有明确错误");
    assert!(
        matches!(result, Err(OpError::Store(ref m)) if m.contains("workspace changed")),
        "superseded 操作点名错误: {result:?}"
    );
    assert!(cap.take().is_empty(), "旧代结果不得发布");
}
