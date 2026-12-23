//! 转发交付流水线与确认后二次校验（change `iterate-handoff-forward-dialog`
//! D4：自 bin `src/vm/handoff.rs` 迁入 missive-subsystem）。
//!
//! **送达先行、记录第二**：新鲜读 missive 必须仍是可转发的 `new` 书信
//! （`handoff_to_implement` 或 `common`；change add-common-missive 2.2）→
//! 目标会话二次有效性验证（新鲜投影 + `IsIdle` 精查 + outbox 注入通道）→
//! 注入 `[交付 <id>]\n<正文>` → 记录（`UpdateReq(to = 目标)` →
//! `Complete`：`new → PhaseDone`）。
//!
//! **无效目标零变更**（spec: An invalid target changes nothing）：任何一步
//! 不成立都返回 `Err(reason)` 且零注入、零记录、无用户可见通知，调用方
//! 只记日志；书信留在 `new` 可重试。不建后继书信、不 finalize。

use crate::contract::{
    Actor, ActorType, CompleteReq, GetState, MissiveInfo, MissiveType, OpCall, OpError, Status,
    UpdateReq,
};
use crate::ops::ParsedRequest;
use crate::service::MissiveService;
use crate::vm::VM_ASK_TIMEOUT;
use app_core::contract::agent::{AgentServicePort, IDLE_TIMEOUT, SessionsVm};
use app_core::contract::answers::AnswerOutbox;
use app_core::kameo::actor::ActorRef;
use app_core::serde_json::{Value, json};
use app_core::vocab::ID_SEPARATOR;
use app_core::vocab::{SessionInfo, SessionStatus};

/// 注入载荷（spec: The delivered prompt carries the correlated handoff）：
/// `[交付 <书信id>]` + `\n` + 正文原文 —— **无引导语**；`followUp`：闲开新轮。
pub fn handoff_payload(forward_id: i64, content: &str) -> Value {
    json!({
        "type": "prompt",
        "message": format!("[交付 {forward_id}]\n{content}"),
        "streamingBehavior": "followUp",
    })
}

/// 展示分段（仅日志/错误文案用）：取复合身份最后一段会话名。
fn display_name(composite: &str) -> &str {
    composite
        .rsplit_once(ID_SEPARATOR)
        .map(|(_, name)| name)
        .unwrap_or(composite)
}

/// 按复合身份找归属会话（**重建比较**，不拆串判定）。
fn find_session<'a>(sessions: &'a [SessionInfo], composite: &str) -> Option<&'a SessionInfo> {
    sessions
        .iter()
        .find(|s| app_core::vocab::composite_id(s.working_dir(), &s.name) == composite)
}

/// 单次结构化操作（tell + oneshot + 截止；与 bin `answer::op_call` 同款）。
async fn op_call(
    svc: &ActorRef<MissiveService>,
    op: ParsedRequest,
) -> Result<crate::contract::MissiveSnapshot, OpError> {
    let (tx, rx) = app_core::tokio::sync::oneshot::channel();
    if svc.tell(OpCall { op, reply: tx }).try_send().is_err() {
        return Err(OpError::Store("missive service unreachable".to_string()));
    }
    match app_core::tokio::time::timeout(VM_ASK_TIMEOUT, rx).await {
        Ok(Ok(result)) => result,
        Ok(Err(_)) => Err(OpError::Store("missive service stopped".to_string())),
        Err(_) => Err(OpError::Store("missive operation timed out".to_string())),
    }
}

/// 确认后的二次校验 + 取信：新鲜读 missive（`GetState`），仅当仍是
/// `new` 且体裁为 `handoff_to_implement` 或 `common` 时返回 `Some`；否则
/// `None`（零动作）。
pub async fn fresh_new_forwardable(
    missive: &ActorRef<MissiveService>,
    forward_id: i64,
) -> Result<Option<MissiveInfo>, String> {
    let snapshot = app_core::tokio::time::timeout(VM_ASK_TIMEOUT, missive.ask(GetState))
        .await
        .map_err(|_| "读取书信状态超时".to_string())?
        .map_err(|_| "书信服务不可达".to_string())?;
    let found = snapshot
        .missives
        .into_iter()
        .chain(snapshot.finished)
        .find(|m| m.id == forward_id);
    Ok(found.filter(|m| {
        m.status == Status::New
            && matches!(
                m.missive_type,
                MissiveType::Common | MissiveType::HandoffToImplement
            )
    }))
}

/// 送达一步（spec: Forwarding delivers first and records second 的**前一半**）。
///
/// 顺序：二次读 missive（必须仍 `new` 且体裁可转发）→ 投影路由 + 存活闸 →
/// 新鲜投影 + `IsIdle` 精查 → outbox 取通道 → 注入。任何一步失败返回
/// `Err(reason)`，零记录、零注入（调用方只记日志）。
pub async fn deliver_first(
    outbox: &AnswerOutbox,
    sessions: &dyn SessionsVm,
    agent: &dyn AgentServicePort,
    missive: &ActorRef<MissiveService>,
    forward_id: i64,
    target_id: &str,
) -> Result<(), String> {
    // 1) 二次读 missive：必须仍是可转发的 new 书信（否则零动作）
    let Some(handoff) = fresh_new_forwardable(missive, forward_id).await? else {
        return Err(format!("书信 #{forward_id} 已不是 new 可转发书信，未转发"));
    };

    // 2) 路由 + 存活闸：找不到 / Exited = 无效目标（零变更）
    let Some(view) = sessions.sessions_view() else {
        return Err(format!(
            "会话 {} 不在会话投影中，未转发",
            display_name(target_id)
        ));
    };
    let Some(target) = find_session(&view.sessions, target_id) else {
        return Err(format!(
            "会话 {} 不在会话投影中，未转发",
            display_name(target_id)
        ));
    };
    if target.status == SessionStatus::Exited {
        return Err(format!("会话 {} 已退出，未转发", target.label()));
    }
    let session_id = target.id;
    let name = target.label().to_string();

    // 3) 新鲜投影 + IDLE 精查（spec: fresh evidence / invalid ⇒ 零变更）
    let Some(fresh_view) = sessions.sessions_view() else {
        return Err(format!("会话 {name} 不在会话投影中，未转发"));
    };
    let Some(fresh) = find_session(&fresh_view.sessions, target_id) else {
        return Err(format!(
            "会话 {} 不在会话投影中，未转发",
            display_name(target_id)
        ));
    };
    if fresh.status == SessionStatus::Exited {
        return Err(format!("会话 {} 已退出，未转发", fresh.label()));
    }
    if fresh.status != SessionStatus::Running || fresh.busy {
        return Err(format!(
            "会话 {} 非空闲（{}），未转发",
            fresh.label(),
            if fresh.busy { "busy" } else { "not running" }
        ));
    }
    match app_core::tokio::time::timeout(IDLE_TIMEOUT, agent.is_idle(session_id)).await {
        Ok(Some(true)) => {}
        Ok(Some(false)) => {
            return Err(format!("会话 {name} 正忙，未转发"));
        }
        Ok(None) => {
            return Err(format!("会话 {name} 的空闲状态不可答，未转发"));
        }
        Err(_) => {
            return Err(format!("会话 {name} 空闲探测超时"));
        }
    }

    // 4) 注入通道（缺失 = 无效目标，零变更）
    let Some(sink) = outbox.get(target_id) else {
        return Err(format!("会话 {name} 注入通道缺失，未转发"));
    };

    // 5) 注入（失败零记录，行留 new 可重试）
    sink.deliver(handoff_payload(forward_id, &handoff.content))
        .map_err(|reason| format!("会话 {name} 注入失败：{reason}"))
}

/// 记录一步：`UpdateReq(H, to = 目标复合身份)` → `Complete(H)`
/// （`new → PhaseDone`）。**不建后继书信、不 finalize**。
///
/// 重试收敛：`Complete` 撞 `IllegalTransition { from: PhaseDone }` = 对方
/// 已记（双投容忍），视为成功。
pub async fn record_forward(
    missive: &ActorRef<MissiveService>,
    forward_id: i64,
    target_id: &str,
) -> Result<(), String> {
    op_call(
        missive,
        ParsedRequest::Update(UpdateReq {
            id: forward_id,
            title: None,
            content: None,
            from: None,
            to: Some(Actor {
                kind: ActorType::Agent,
                id: target_id.to_string(),
            }),
            solution: None,
            project: None,
        }),
    )
    .await
    .map_err(|e| format!("改写收件人失败：{e}"))?;

    match op_call(
        missive,
        ParsedRequest::Complete(CompleteReq { id: forward_id }),
    )
    .await
    {
        Ok(_) => Ok(()),
        Err(OpError::IllegalTransition {
            from: Status::PhaseDone,
            ..
        }) => Ok(()),
        Err(e) => Err(format!("完成书信失败：{e}")),
    }
}

/// 确认回执后的整条流水线：二次校验 + 送达先行 + 记录第二。
/// 返回 `Err(reason)` 时保证零注入、零记录（调用方只记日志）。
pub async fn forward_confirmed(
    outbox: &AnswerOutbox,
    sessions: &dyn SessionsVm,
    agent: &dyn AgentServicePort,
    missive: &ActorRef<MissiveService>,
    forward_id: i64,
    target_id: &str,
) -> Result<(), String> {
    deliver_first(outbox, sessions, agent, missive, forward_id, target_id).await?;
    record_forward(missive, forward_id, target_id).await
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::contract::{CreateReq, OpCall, SetWorkspaceReq};
    use agent_subsystem::contract::{Create, CreateOk, SessionId, SessionView, TemplateId};
    use agent_subsystem::inject::FeedbackSink;
    use agent_subsystem::service::AgentServiceAdapter;
    use agent_subsystem::session::{LaunchOpts, Liveness, SessionFactory, SessionIo};
    use agent_subsystem::vm::SessionsDomain;
    use std::path::{Path, PathBuf};
    use std::sync::{Arc, Mutex};
    use std::time::{Duration, Instant};

    const ROOT: &str = "/repos/a/foo";
    const NAME: &str = "foo/pi-1";

    fn composite() -> String {
        app_core::vocab::composite_id(Path::new(ROOT), NAME)
    }

    fn bound_missive_dir() -> PathBuf {
        static SEQ: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
        let n = SEQ.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        let dir = std::env::temp_dir().join(format!("handoff-forward-{}-{n}", std::process::id()));
        std::fs::create_dir_all(&dir).expect("temp ws");
        dir
    }

    async fn bound_missive() -> (ActorRef<MissiveService>, PathBuf) {
        let svc =
            crate::service::spawn_service(&app_core::tokio::runtime::Handle::current(), || {})
                .expect("spawn missive");
        let dir = bound_missive_dir();
        svc.tell(SetWorkspaceReq {
            workspace_dir: dir.clone(),
        })
        .try_send()
        .expect("bind tell");
        (svc, dir)
    }

    async fn send_create(svc: &ActorRef<MissiveService>, req: CreateReq) -> i64 {
        let deadline = Instant::now() + Duration::from_secs(5);
        loop {
            let (tx, rx) = app_core::tokio::sync::oneshot::channel();
            svc.tell(OpCall {
                op: ParsedRequest::Create(req.clone()),
                reply: tx,
            })
            .try_send()
            .expect("create tell");
            let result = app_core::tokio::time::timeout(Duration::from_secs(5), rx)
                .await
                .expect("回执在截止内")
                .expect("回执通道在");
            match result {
                Ok(snap) => return snap.missives.last().expect("new 可见").id,
                Err(OpError::NoWorkspace) if Instant::now() < deadline => {
                    app_core::tokio::time::sleep(Duration::from_millis(20)).await;
                }
                Err(e) => panic!("create rejected: {e}"),
            }
        }
    }

    async fn create_handoff(svc: &ActorRef<MissiveService>, content: &str) -> i64 {
        create_typed(
            svc,
            MissiveType::HandoffToImplement,
            "交接：转发闭环",
            content,
        )
        .await
    }

    async fn create_common(svc: &ActorRef<MissiveService>, content: &str) -> i64 {
        create_typed(svc, MissiveType::Common, "普通书信", content).await
    }

    async fn create_typed(
        svc: &ActorRef<MissiveService>,
        missive_type: MissiveType,
        title: &str,
        content: &str,
    ) -> i64 {
        send_create(
            svc,
            CreateReq {
                title: title.into(),
                content: content.to_string(),
                missive_type,
                from_session: Some(composite()),
                to_session: None,
                from: Actor {
                    kind: ActorType::Agent,
                    id: composite(),
                },
                to: Actor {
                    kind: ActorType::User,
                    id: "operator".into(),
                },
                solution: None,
                project: Some(app_core::vocab::project_node_id(Path::new(ROOT))),
                prev: None,
            },
        )
        .await
    }

    async fn all_missives(svc: &ActorRef<MissiveService>) -> Vec<MissiveInfo> {
        let snap = svc.ask(GetState).await.expect("ask 直答");
        let mut all = snap.missives;
        all.extend(snap.finished);
        all
    }

    async fn handoff_of(svc: &ActorRef<MissiveService>, id: i64) -> MissiveInfo {
        all_missives(svc)
            .await
            .into_iter()
            .find(|m| m.id == id)
            .expect("交接书信必须在")
    }

    struct RecordingSink(Mutex<Vec<Value>>);

    impl RecordingSink {
        fn handle() -> Arc<Self> {
            Arc::new(RecordingSink(Mutex::new(Vec::new())))
        }
        fn payloads(&self) -> Vec<Value> {
            self.0.lock().expect("recording sink").clone()
        }
    }

    impl FeedbackSink for RecordingSink {
        fn deliver(&self, payload: Value) -> Result<(), String> {
            self.0.lock().expect("recording sink").push(payload);
            Ok(())
        }
    }

    struct FailingSink;

    impl FeedbackSink for FailingSink {
        fn deliver(&self, _payload: Value) -> Result<(), String> {
            Err("transport gone".to_string())
        }
    }

    #[derive(Clone)]
    struct Script {
        inner: Arc<Mutex<ScriptInner>>,
    }

    #[derive(Clone)]
    struct ScriptInner {
        saw_event: bool,
        alive: bool,
        busy: bool,
        idle: Option<bool>,
    }

    impl Default for Script {
        fn default() -> Self {
            Self {
                inner: Arc::new(Mutex::new(ScriptInner {
                    saw_event: true,
                    alive: true,
                    busy: false,
                    idle: Some(true),
                })),
            }
        }
    }

    struct TestSession(Script);

    impl SessionIo for TestSession {
        fn liveness(&self) -> Liveness {
            let s = self.0.inner.lock().expect("script");
            Liveness {
                process_alive: s.alive,
                saw_event: s.saw_event,
                closed: false,
            }
        }
        fn shutdown(&mut self) {}
        fn idle(&self) -> Option<bool> {
            self.0.inner.lock().expect("script").idle
        }
        fn busy(&self) -> bool {
            self.0.inner.lock().expect("script").busy
        }
        fn as_any(&self) -> &dyn std::any::Any {
            self
        }
    }

    async fn spawn_agent(script: Script) -> AgentServiceAdapter {
        let factory: SessionFactory = Arc::new(move |_name, _opts: LaunchOpts| {
            Ok(Box::new(TestSession(script.clone())) as Box<dyn SessionIo>)
        });
        let agent = agent_subsystem::service::spawn_service_with(
            &app_core::tokio::runtime::Handle::current(),
            || {},
            factory,
            None,
            None,
            None,
        )
        .expect("spawn agent");
        let created = agent
            .ask(Create {
                root: PathBuf::from(ROOT),
                template_id: TemplateId::DEFAULT,
                location: agent_subsystem::contract::SessionLocation::from_working_dir(
                    PathBuf::from(ROOT),
                ),
            })
            .await
            .expect("create ask");
        let CreateOk(id) = created;
        assert_eq!(id, SessionId(1), "注册表首个会话 id = 1");
        AgentServiceAdapter(agent)
    }

    async fn project(sessions: &SessionsDomain, status: SessionStatus, busy: bool) {
        let view = SessionView {
            sessions: std::sync::Arc::from(vec![SessionInfo {
                id: SessionId(1),
                name: NAME.to_string(),
                display_name: None,
                location: agent_subsystem::contract::SessionLocation::from_working_dir(
                    PathBuf::from(ROOT),
                ),
                status,
                busy,
            }]),
            active: None,
        };
        assert!(sessions.push_projection(view), "投影投递必达");
        let deadline = Instant::now() + Duration::from_secs(5);
        loop {
            if sessions.snapshot().sessions_view.is_some() {
                return;
            }
            assert!(Instant::now() < deadline, "投影必须落地");
            app_core::tokio::time::sleep(Duration::from_millis(5)).await;
        }
    }

    async fn project_empty(sessions: &SessionsDomain) {
        assert!(
            sessions.push_projection(SessionView {
                sessions: std::sync::Arc::from([]),
                active: None,
            }),
            "投影投递必达"
        );
        let deadline = Instant::now() + Duration::from_secs(5);
        loop {
            if sessions.snapshot().sessions_view.is_some() {
                return;
            }
            assert!(Instant::now() < deadline, "投影必须落地");
            app_core::tokio::time::sleep(Duration::from_millis(5)).await;
        }
    }

    #[test]
    fn handoff_payload_carries_correlated_prefix_verbatim() {
        let md = "# 任务\n\n- [ ] 第一步";
        let payload = handoff_payload(42, md);
        assert_eq!(
            payload,
            json!({
                "type": "prompt",
                "message": format!("[交付 42]\n{md}"),
                "streamingBehavior": "followUp",
            }),
            "载荷必须逐字节精确"
        );
    }

    #[app_core::tokio::test(crate = "app_core::tokio")]
    async fn delivers_exact_payload_to_idle_target_and_records() {
        let (svc, dir) = bound_missive().await;
        let md = "# 任务\n\n正文";
        let id = create_handoff(&svc, md).await;

        let sessions = SessionsDomain::spawn(None);
        project(&sessions, SessionStatus::Running, false).await;
        let agent = spawn_agent(Script::default()).await;
        let recording = RecordingSink::handle();
        let outbox = AnswerOutbox::new();
        outbox.register(composite(), recording.clone());

        let outcome = deliver_first(&outbox, &sessions, &agent, &svc, id, &composite()).await;
        assert_eq!(outcome, Ok(()), "送达成功");
        let payloads = recording.payloads();
        assert_eq!(payloads.len(), 1);
        assert_eq!(payloads[0], handoff_payload(id, md), "载荷精确");
        assert_eq!(
            handoff_of(&svc, id).await.status,
            Status::New,
            "送达先行：记录前仍 new"
        );

        record_forward(&svc, id, &composite())
            .await
            .expect("记录成功");
        let all = all_missives(&svc).await;
        assert_eq!(all.len(), 1, "恰好一封（不建后继）");
        assert_eq!(all[0].status, Status::PhaseDone);
        assert_eq!(all[0].to.kind, ActorType::Agent);
        assert_eq!(all[0].to.id, composite());
        assert_ne!(all[0].status, Status::Done, "不自动收口");
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[app_core::tokio::test(crate = "app_core::tokio")]
    async fn invalid_target_changes_nothing() {
        let (svc, dir) = bound_missive().await;
        let id = create_handoff(&svc, "# 任务").await;
        let before = handoff_of(&svc, id).await;

        // 臂 1：投影 busy
        {
            let sessions = SessionsDomain::spawn(None);
            project(&sessions, SessionStatus::Running, true).await;
            let agent = spawn_agent(Script::default()).await;
            let recording = RecordingSink::handle();
            let outbox = AnswerOutbox::new();
            outbox.register(composite(), recording.clone());
            let err = forward_confirmed(&outbox, &sessions, &agent, &svc, id, &composite())
                .await
                .expect_err("busy 必须失败");
            assert!(err.contains("非空闲"), "{err}");
            assert!(recording.payloads().is_empty());
        }
        // 臂 2：IsIdle false
        {
            let sessions = SessionsDomain::spawn(None);
            project(&sessions, SessionStatus::Running, false).await;
            let script = Script::default();
            script.inner.lock().expect("script").idle = Some(false);
            let agent = spawn_agent(script).await;
            let recording = RecordingSink::handle();
            let outbox = AnswerOutbox::new();
            outbox.register(composite(), recording.clone());
            let err = forward_confirmed(&outbox, &sessions, &agent, &svc, id, &composite())
                .await
                .expect_err("IsIdle false 必须失败");
            assert!(err.contains("正忙"), "{err}");
            assert!(recording.payloads().is_empty());
        }
        // 臂 3：IsIdle 不可答
        {
            let sessions = SessionsDomain::spawn(None);
            project(&sessions, SessionStatus::Running, false).await;
            let script = Script::default();
            script.inner.lock().expect("script").idle = None;
            let agent = spawn_agent(script).await;
            let recording = RecordingSink::handle();
            let outbox = AnswerOutbox::new();
            outbox.register(composite(), recording.clone());
            let err = forward_confirmed(&outbox, &sessions, &agent, &svc, id, &composite())
                .await
                .expect_err("IsIdle None 必须失败");
            assert!(err.contains("不可答"), "{err}");
            assert!(recording.payloads().is_empty());
        }
        // 臂 4：通道缺失
        {
            let sessions = SessionsDomain::spawn(None);
            project(&sessions, SessionStatus::Running, false).await;
            let agent = spawn_agent(Script::default()).await;
            let outbox = AnswerOutbox::new();
            let err = forward_confirmed(&outbox, &sessions, &agent, &svc, id, &composite())
                .await
                .expect_err("通道缺失必须失败");
            assert!(err.contains("注入通道缺失"), "{err}");
        }
        // 臂 5：注入失败
        {
            let sessions = SessionsDomain::spawn(None);
            project(&sessions, SessionStatus::Running, false).await;
            let agent = spawn_agent(Script::default()).await;
            let outbox = AnswerOutbox::new();
            outbox.register(composite(), Arc::new(FailingSink));
            let err = forward_confirmed(&outbox, &sessions, &agent, &svc, id, &composite())
                .await
                .expect_err("注入失败必须失败");
            assert!(err.contains("transport gone"), "{err}");
        }
        // 臂 6：unknown（空投影）与 Exited
        {
            let agent = spawn_agent(Script::default()).await;
            let recording = RecordingSink::handle();
            let outbox = AnswerOutbox::new();
            outbox.register(composite(), recording.clone());
            let sessions = SessionsDomain::spawn(None);
            project_empty(&sessions).await;
            let err = forward_confirmed(&outbox, &sessions, &agent, &svc, id, &composite())
                .await
                .expect_err("unknown 必须失败");
            assert!(err.contains("不在会话投影"), "{err}");
            let sessions = SessionsDomain::spawn(None);
            project(&sessions, SessionStatus::Exited, false).await;
            let err = forward_confirmed(&outbox, &sessions, &agent, &svc, id, &composite())
                .await
                .expect_err("Exited 必须失败");
            assert!(err.contains("已退出"), "{err}");
            assert!(recording.payloads().is_empty());
        }

        // 所有无效臂：零记录（状态/收件人不变）
        let after = handoff_of(&svc, id).await;
        assert_eq!(after.status, before.status, "零状态变化");
        assert_eq!(after.to, before.to, "零收件人改写");
        assert_eq!(after.to.id, "operator", "仍为原收件人");
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[app_core::tokio::test(crate = "app_core::tokio")]
    async fn missive_no_longer_new_changes_nothing() {
        let (svc, dir) = bound_missive().await;
        let id = create_handoff(&svc, "# 任务").await;
        // 先把它完成（模拟确认期间已离开 new）
        record_forward(&svc, id, &composite())
            .await
            .expect("先记录");
        let before = handoff_of(&svc, id).await;
        assert_eq!(before.status, Status::PhaseDone);

        let sessions = SessionsDomain::spawn(None);
        project(&sessions, SessionStatus::Running, false).await;
        let agent = spawn_agent(Script::default()).await;
        let recording = RecordingSink::handle();
        let outbox = AnswerOutbox::new();
        outbox.register(composite(), recording.clone());

        let err = forward_confirmed(&outbox, &sessions, &agent, &svc, id, &composite())
            .await
            .expect_err("非 new 必须不动");
        assert!(err.contains("已不是 new"), "{err}");
        assert!(recording.payloads().is_empty(), "不注入");
        let after = handoff_of(&svc, id).await;
        assert_eq!(after.status, Status::PhaseDone, "状态不变");
        assert_eq!(after.to, before.to, "收件人不变");
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[app_core::tokio::test(crate = "app_core::tokio")]
    async fn racing_second_record_is_tolerated_with_single_record() {
        let (svc, dir) = bound_missive().await;
        let id = create_handoff(&svc, "# 任务").await;

        record_forward(&svc, id, &composite())
            .await
            .expect("第一笔");
        record_forward(&svc, id, &composite())
            .await
            .expect("第二笔容忍为已记");

        let all = all_missives(&svc).await;
        assert_eq!(all.len(), 1, "双投只留一条记录");
        assert_eq!(all[0].status, Status::PhaseDone, "状态机只走一次");
        assert_eq!(all[0].to.id, composite());
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// 新鲜读判定辅助（change add-common-missive 2.2）：new + handoff/common
    /// 返回 Some，其余（含 ask/ack 体裁、非 new）None。
    #[app_core::tokio::test(crate = "app_core::tokio")]
    async fn fresh_new_forwardable_only_matches_new_common_or_handoff() {
        let (svc, dir) = bound_missive().await;
        let handoff_id = create_handoff(&svc, "# 任务").await;
        assert!(
            fresh_new_forwardable(&svc, handoff_id)
                .await
                .expect("读")
                .is_some()
        );
        let common_id = create_common(&svc, "自由文本").await;
        assert!(
            fresh_new_forwardable(&svc, common_id)
                .await
                .expect("读")
                .is_some()
        );
        let ask_id = create_typed(
            &svc,
            MissiveType::AskQuestions,
            "问题",
            r#"{"questions":[{"title":"t","content":"c"}]}"#,
        )
        .await;
        assert!(
            fresh_new_forwardable(&svc, ask_id)
                .await
                .expect("读")
                .is_none(),
            "ask_questions 不可转发"
        );
        let ack_id = create_typed(&svc, MissiveType::AckQuestions, "对账", "[1] t\n答").await;
        assert!(
            fresh_new_forwardable(&svc, ack_id)
                .await
                .expect("读")
                .is_none(),
            "ack_questions 不可转发"
        );
        record_forward(&svc, common_id, &composite())
            .await
            .expect("记录");
        assert!(
            fresh_new_forwardable(&svc, common_id)
                .await
                .expect("读")
                .is_none(),
            "离开 new 后不可转发"
        );
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// change add-common-missive 2.2（spec: A new common missive can be
    /// forwarded to an agent）：common 正文原样送达 `[交付 <id>]` 前缀，
    /// 记录后收件人改为目标、状态 PhaseDone、恰好一封不建后继。
    #[app_core::tokio::test(crate = "app_core::tokio")]
    async fn common_missive_forwards_verbatim_and_records() {
        let (svc, dir) = bound_missive().await;
        let text = "# 说明\n\n- [ ] 一条待办\n正文原样 [1] 非题头";
        let id = create_common(&svc, text).await;

        let sessions = SessionsDomain::spawn(None);
        project(&sessions, SessionStatus::Running, false).await;
        let agent = spawn_agent(Script::default()).await;
        let recording = RecordingSink::handle();
        let outbox = AnswerOutbox::new();
        outbox.register(composite(), recording.clone());

        let outcome = deliver_first(&outbox, &sessions, &agent, &svc, id, &composite()).await;
        assert_eq!(outcome, Ok(()), "送达成功");
        let payloads = recording.payloads();
        assert_eq!(payloads.len(), 1);
        assert_eq!(payloads[0], handoff_payload(id, text), "前缀 + 正文原样");
        assert_eq!(handoff_of(&svc, id).await.status, Status::New, "送达先行");

        record_forward(&svc, id, &composite())
            .await
            .expect("记录成功");
        let all = all_missives(&svc).await;
        assert_eq!(all.len(), 1, "恰好一封（不建后继）");
        assert_eq!(all[0].status, Status::PhaseDone);
        assert_eq!(all[0].to.kind, ActorType::Agent);
        assert_eq!(all[0].to.id, composite());
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// change add-common-missive 2.2（spec: A failed forward leaves the
    /// common missive retryable）：目标非空闲 → 零注入、零记录，仍 new 且
    /// 收件人不变。
    #[app_core::tokio::test(crate = "app_core::tokio")]
    async fn failed_common_forward_leaves_it_new_and_unchanged() {
        let (svc, dir) = bound_missive().await;
        let id = create_common(&svc, "自由文本").await;
        let before = handoff_of(&svc, id).await;

        let sessions = SessionsDomain::spawn(None);
        project(&sessions, SessionStatus::Running, true).await;
        let agent = spawn_agent(Script::default()).await;
        let recording = RecordingSink::handle();
        let outbox = AnswerOutbox::new();
        outbox.register(composite(), recording.clone());

        let err = forward_confirmed(&outbox, &sessions, &agent, &svc, id, &composite())
            .await
            .expect_err("busy 必须失败");
        assert!(err.contains("非空闲"), "{err}");
        assert!(recording.payloads().is_empty(), "零注入");
        let after = handoff_of(&svc, id).await;
        assert_eq!(after.status, Status::New, "仍 new");
        assert_eq!(after.to, before.to, "收件人不变");
        let _ = std::fs::remove_dir_all(&dir);
    }
}
