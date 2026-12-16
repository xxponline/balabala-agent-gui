//! 转发交付流水线（change add-handoff-to-implement design D5/D6）：与
//! `answer.rs` 同构的 **送达先行、记录第二** —— 路由（D8 重建比较）→
//! 存活闸 → **IDLE 二次闸** → outbox 注入 → 记录三连（`UpdateReq` 改写
//! 收件人 → `Complete`），三结局 `Delivered` / `Failed` / `Dead` 复用
//! [`answer::Delivery`]。
//!
//! 与回答流**刻意分叉**的一点：非 IDLE **不排队**（spec: Forward delivery
//! requires an idle target）—— 探测不过即 `Failed`（零记录、书信留 `new`
//! 可重试），绝不 `followUp` 把交接硬塞给忙会话。
//!
//! 记录形态（D6）：只流转**原书信**（`to` 改写为目标复合身份、`new →
//! PhaseDone`），不建后继、不自动收口；`Complete` 撞 `IllegalTransition`
//! = 对方已记（双投容忍）。死路照记 + 未送达红条（`AnswerNotices` 传送带
//! 复用）。

use crate::vm::answer::{AnswerNotices, AnswerOutbox, Delivery, chain_of, op_call};
use crate::vm::ask_tool::{display_name, find_session};
use agent_service::contract::{IsIdle, SessionStatus};
use agent_service::service::AgentService;
use agent_service::vm::SessionsDomain;
use kameo::actor::ActorRef;
use missive_service::contract::{
    Actor, ActorType, CompleteReq, OpError, Status, UpdateReq,
};
use missive_service::ops::ParsedRequest;
use missive_service::service::MissiveService;
use serde_json::{Value, json};

/// 注入载荷（spec: The delivered prompt carries the correlated handoff）：
/// `[交付 <书信id>]` + `\n` + 正文原文 —— **无引导语**（镜像
/// `feedback_payload` 形态，仅前缀与分隔不同）。`followUp`：闲开新轮。
///
/// 输入: forward_id — 交接书信 id; content — 书信正文原文
/// 输出: prompt 注入载荷（测试钉精确 JSON）
pub fn handoff_payload(forward_id: i64, content: &str) -> Value {
    json!({
        "type": "prompt",
        "message": format!("[交付 {forward_id}]\n{content}"),
        "streamingBehavior": "followUp",
    })
}

/// 送达一步（spec: Forwarding delivers first and records second 的**前一半**）。
///
/// 顺序：链读取正文（只读、零发布）→ 投影路由 + 存活闸（找不到 / `Exited`
/// = **Dead**）→ **IDLE 二次闸**（新鲜投影复查 + `IsIdle` RPC 精查）→
/// outbox 取通道 → 注入。任何 `Failed` 都发生在记录之前（调用方不记任何
/// 东西，书信留 `new` 可重试）。
pub async fn deliver_first(
    outbox: &AnswerOutbox,
    sessions: &SessionsDomain,
    agent: &ActorRef<AgentService>,
    missive: &ActorRef<MissiveService>,
    forward_id: i64,
    target_id: &str,
) -> Delivery {
    // 1) 取交接书信的正文（链读；失败 = 通道问题，可重试）
    let chain = match chain_of(missive, forward_id).await {
        Ok(chain) => chain,
        Err(reason) => return Delivery::Failed(reason),
    };
    let Some(handoff) = chain.into_iter().find(|m| m.id == forward_id) else {
        return Delivery::Failed(format!("书信 #{forward_id} 不存在"));
    };

    // 2) 路由（D8 重建比较）+ 存活闸：找不到 / Exited = Dead（照记路径）
    let snap = sessions.snapshot();
    let Some(view) = &snap.sessions_view else {
        return Delivery::Dead {
            session: display_name(target_id).to_string(),
        };
    };
    let Some(target) = find_session(&view.sessions, target_id) else {
        return Delivery::Dead {
            session: display_name(target_id).to_string(),
        };
    };
    if target.status == SessionStatus::Exited {
        return Delivery::Dead {
            session: target.label().to_string(),
        };
    }
    let session_id = target.id;
    let name = target.label().to_string();

    // 3) IDLE 二次闸（spec: fresh evidence / not idle ⇒ fail before any
    //    record change）：新鲜投影复查 —— 消失或已退出 = 不再活（Dead）；
    //    非 Running / busy = 活但不闲（Failed，零记录不排队）。
    let fresh_snap = sessions.snapshot();
    let Some(fresh_view) = &fresh_snap.sessions_view else {
        return Delivery::Dead {
            session: name,
        };
    };
    let Some(fresh) = find_session(&fresh_view.sessions, target_id) else {
        return Delivery::Dead {
            session: display_name(target_id).to_string(),
        };
    };
    if fresh.status == SessionStatus::Exited {
        return Delivery::Dead {
            session: fresh.label().to_string(),
        };
    }
    if fresh.status != SessionStatus::Running || fresh.busy {
        return Delivery::Failed(format!(
            "会话 {} 非空闲（{}），转发未投递",
            fresh.label(),
            if fresh.busy { "busy" } else { "not running" }
        ));
    }
    // `IsIdle` RPC 精查：`false` / `None`（不可答）/ 超时一律折 Failed。
    match tokio::time::timeout(
        agent_service::session::IDLE_TIMEOUT,
        agent.ask(IsIdle(session_id)),
    )
    .await
    {
        Ok(Ok(Some(true))) => {}
        Ok(Ok(Some(false))) => {
            return Delivery::Failed(format!("会话 {name} 正忙，转发未投递"));
        }
        Ok(Ok(None)) => {
            return Delivery::Failed(format!("会话 {name} 的空闲状态不可答，转发未投递"));
        }
        Ok(Err(_)) => {
            return Delivery::Failed(format!("会话 {name} 空闲探测失败（服务不可达）"));
        }
        Err(_) => {
            return Delivery::Failed(format!("会话 {name} 空闲探测超时"));
        }
    }

    // 4) 工厂期登记的通道（投影把关之后，陈旧条目到不了这里）
    let Some(sink) = outbox.get(target_id) else {
        return Delivery::Failed(format!("会话 {name} 注入通道缺失"));
    };

    // 5) 注入（失败零记录，行留 `new` 可重试）
    match sink.deliver(handoff_payload(forward_id, &handoff.content)) {
        Ok(()) => Delivery::Delivered,
        Err(reason) => Delivery::Failed(reason),
    }
}

/// 记录一步（design D6）：`UpdateReq(H, to = 目标复合身份)` → `Complete(H)`
/// （`new → PhaseDone`）。**不建后继书信、不 finalize**。
///
/// 重试收敛：`Complete` 撞 `IllegalTransition { from: PhaseDone }` = 对方
/// 已记（双投容忍），视为成功。
pub async fn record_forward(
    missive: &ActorRef<MissiveService>,
    forward_id: i64,
    target_id: &str,
) -> Result<(), String> {
    // 1) 收件人改写为目标会话（先改 to：状态机是终步）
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

    // 2) new → PhaseDone（双投容忍）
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
        Err(e) => Err(format!("完成交接失败：{e}")),
    }
}

/// 宿主转发口（与 `answer::HostAnswerPort` 同构）：送达 → 记录 → 死路红条。
#[derive(Clone)]
pub struct HostForwardPort {
    outbox: AnswerOutbox,
    sessions: SessionsDomain,
    agent: ActorRef<AgentService>,
    missive: ActorRef<MissiveService>,
    notices: AnswerNotices,
    runtime: tokio::runtime::Handle,
}

impl HostForwardPort {
    pub fn new(
        outbox: AnswerOutbox,
        sessions: SessionsDomain,
        agent: ActorRef<AgentService>,
        missive: ActorRef<MissiveService>,
        notices: AnswerNotices,
        runtime: tokio::runtime::Handle,
    ) -> Self {
        Self {
            outbox,
            sessions,
            agent,
            missive,
            notices,
            runtime,
        }
    }

    /// 流水线（spec: deliver first / failed forward records nothing /
    /// dead target still records with an undelivered notice）。
    pub async fn run(&self, forward_id: i64, target_id: &str) -> Result<(), String> {
        match deliver_first(
            &self.outbox,
            &self.sessions,
            &self.agent,
            &self.missive,
            forward_id,
            target_id,
        )
        .await
        {
            Delivery::Delivered => record_forward(&self.missive, forward_id, target_id).await,
            Delivery::Dead { session } => {
                // 死路：照记（记录是承诺）→ 红条点名未送达（送达是尽力）。
                record_forward(&self.missive, forward_id, target_id).await?;
                self.notices.push(format!(
                    "书信 #{forward_id} 的交接已记录，但会话 {session} 已关闭 — 未送达"
                ));
                Ok(())
            }
            Delivery::Failed(reason) => Err(reason),
        }
    }

    /// fire-and-forget 提交（面板 `转发` 选中即一次 dispatch；行状态随
    /// 快照回来，失败红条点名原因）。
    pub fn submit(&self, forward_id: i64, target_id: String) {
        let port = self.clone();
        self.runtime.spawn(async move {
            if let Err(reason) = port.run(forward_id, &target_id).await {
                port.notices.push(format!(
                    "转发书信 #{forward_id} 失败：{reason}"
                ));
            }
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::vm::answer::FeedbackSink;
    use agent_service::contract::{
        Create, CreateOk, LaunchTrust, SessionId, SessionInfo, SessionView,
    };
    use agent_service::session::{LaunchOpts, Liveness, SessionFactory, SessionIo};
    use missive_service::contract::{
        GetState, MissiveInfo, MissiveType, OpCall, PushPort, SetWorkspaceReq,
    };
    use std::path::{Path, PathBuf};
    use std::sync::{Arc, Mutex};
    use std::time::{Duration, Instant};

    const ROOT: &str = "/repos/a/foo";
    const NAME: &str = "foo/pi-1";

    fn composite() -> String {
        crate::vm::ask_tool::composite_id(Path::new(ROOT), NAME)
    }

    /// 每测独立工作区（进程内原子序 —— 与 answer.rs 同款防撞名）。
    fn bound_missive_dir() -> PathBuf {
        static SEQ: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
        let n = SEQ.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        let dir = std::env::temp_dir().join(format!("handoff-deliver-{}-{n}", std::process::id()));
        std::fs::create_dir_all(&dir).expect("temp ws");
        dir
    }

    /// 起真 missive 服务 + 绑定临时工作区。
    async fn bound_missive() -> (ActorRef<MissiveService>, PathBuf) {
        let svc = missive_service::service::spawn_service(
            &tokio::runtime::Handle::current(),
            || {},
        )
        .expect("spawn missive");
        let dir = bound_missive_dir();
        svc.tell(SetWorkspaceReq {
            workspace_dir: dir.clone(),
        })
        .try_send()
        .expect("bind tell");
        (svc, dir)
    }

    /// 发 create 并取新 id（NoWorkspace = 绑定在途，短暂重试）。
    async fn send_create(svc: &ActorRef<MissiveService>, req: missive_service::contract::CreateReq) -> i64 {
        let deadline = Instant::now() + Duration::from_secs(5);
        loop {
            let (tx, rx) = tokio::sync::oneshot::channel();
            svc.tell(OpCall {
                op: ParsedRequest::Create(req.clone()),
                reply: tx,
            })
            .try_send()
            .expect("create tell");
            let result = tokio::time::timeout(Duration::from_secs(5), rx)
                .await
                .expect("回执在截止内")
                .expect("回执通道在");
            match result {
                Ok(snap) => return snap.missives.last().expect("new 可见").id,
                Err(OpError::NoWorkspace) if Instant::now() < deadline => {
                    tokio::time::sleep(Duration::from_millis(20)).await;
                }
                Err(e) => panic!("create rejected: {e}"),
            }
        }
    }

    /// 造一封 `handoff_to_implement` 交接书信（带 project，与工具面同口径）。
    async fn create_handoff(svc: &ActorRef<MissiveService>, content: &str) -> i64 {
        send_create(
            svc,
            missive_service::contract::CreateReq {
                title: "交接：转发闭环".into(),
                content: content.to_string(),
                missive_type: MissiveType::HandoffToImplement,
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
                project: Some(workspace_service::contract::project_node_id(
                    Path::new(ROOT),
                )),
                prev: None,
            },
        )
        .await
    }

    /// 发布面记录器（与面板同源的读面）。
    struct Recorder(Mutex<Vec<missive_service::contract::MissiveSnapshot>>);
    impl PushPort for Recorder {
        fn push(&self, event: missive_service::contract::MissivesChanged) {
            self.0.lock().expect("recorder").push(event.0);
        }
    }

    /// 订阅发布快照（测试收敛等待用）。
    async fn watch(svc: &ActorRef<MissiveService>) -> Arc<Recorder> {
        let recorder = Arc::new(Recorder(Mutex::new(Vec::new())));
        svc.tell(missive_service::contract::WatchReq {
            vm: missive_service::contract::VmHandle(recorder.clone()),
        })
        .try_send()
        .expect("watch 必达");
        recorder
    }

    /// 读全量（两面合并）。
    async fn all_missives(svc: &ActorRef<MissiveService>) -> Vec<MissiveInfo> {
        let snap = svc.ask(GetState).await.expect("ask 直答");
        let mut all = snap.missives;
        all.extend(snap.finished);
        all
    }

    /// 单封读（状态断言）。
    async fn handoff_of(svc: &ActorRef<MissiveService>, id: i64) -> MissiveInfo {
        all_missives(svc)
            .await
            .into_iter()
            .find(|m| m.id == id)
            .expect("交接书信必须在")
    }

    // ---- 会话侧桩：投影 + agent 注册表（IsIdle 精查） ----

    /// 记录型通道：捕获注入载荷。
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

    /// 失败型通道：注入恒 Err。
    struct FailingSink;

    impl FeedbackSink for FailingSink {
        fn deliver(&self, _payload: Value) -> Result<(), String> {
            Err("transport gone".to_string())
        }
    }

    /// 会话桩剧本（agent 注册表侧）：活性 / 忙闲 / idle 应答。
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
                    saw_event: true, // 插入即 Running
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

    /// 起带目标会话注册表的 agent 服务（root/name 与投影一致）。
    async fn spawn_agent(script: Script) -> ActorRef<AgentService> {
        let factory: SessionFactory = Arc::new(move |_name, _opts: LaunchOpts| {
            Ok(Box::new(TestSession(script.clone())) as Box<dyn SessionIo>)
        });
        let agent = agent_service::service::spawn_service_with(
            &tokio::runtime::Handle::current(),
            || {},
            factory,
            None, // dialog 域不在本用例装配 (handoff 链不碰弹框)
        )
        .expect("spawn agent");
        let created = agent
            .ask(Create {
                root: PathBuf::from(ROOT),
                trust: LaunchTrust::Default,
            })
            .await
            .expect("create ask");
        let CreateOk(id) = created;
        // 投影 helper 假定注册表 id 从 1 起、每个用例只建一个会话 ——
        // 变了就在这里大声失败，而不是静默 `IsIdle` 打空。
        assert_eq!(id, SessionId(1), "注册表首个会话 id = 1");
        agent
    }

    /// 会话投影（Running；root/name 与复合身份匹配）。
    ///
    /// `id` 用注册表实值（`SessionId(1)`，由 `spawn_agent` 钉死）——
    /// `IsIdle` 精查按投影 id 打到注册表，两处必须同串。
    async fn project(sessions: &SessionsDomain, status: SessionStatus, busy: bool) {
        let view = SessionView {
            sessions: std::sync::Arc::from(vec![SessionInfo {
                id: SessionId(1),
                name: NAME.to_string(),
                display_name: None,
                project_root: PathBuf::from(ROOT),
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
            tokio::time::sleep(Duration::from_millis(5)).await;
        }
    }

    /// 空投影（目标不在表 = unknown）。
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
            tokio::time::sleep(Duration::from_millis(5)).await;
        }
    }

    /// task 4.1 (spec: The delivered prompt carries the correlated handoff)：
    /// 载荷形态 —— `[交付 <id>]` + `\n` + 原文，prompt + followUp，无引导语。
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
        assert_eq!(
            payload["message"],
            format!("[交付 42]\n{md}"),
            "无额外引导语"
        );
    }

    /// task 4.2：活且 idle 的目标 → Delivered，注入**精确**载荷一次。
    #[tokio::test]
    async fn delivers_exact_payload_to_an_idle_target() {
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
        assert_eq!(outcome, Delivery::Delivered, "{outcome:?}");

        let payloads = recording.payloads();
        assert_eq!(payloads.len(), 1, "恰好注入一次: {payloads:?}");
        assert_eq!(payloads[0], handoff_payload(id, md), "载荷精确");
        // 送达先行：此刻书信仍 `new`（记录还没做）。
        assert_eq!(
            handoff_of(&svc, id).await.status,
            Status::New,
            "送达后、记录前仍 new"
        );
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// task 4.2 (spec: A busy target rejects the delivery / An unestablishable
    /// idleness rejects the delivery)：非 IDLE 一律 Failed —— 投影 busy、
    /// `IsIdle` 报 false、`IsIdle` 不可答，三条臂都**零记录、不排队、不触
    /// 通道**（行留 `new` 可重试）。
    #[tokio::test]
    async fn non_idle_target_fails_before_any_record_change() {
        let (svc, dir) = bound_missive().await;
        let id = create_handoff(&svc, "# 任务").await;

        // 臂1：新鲜投影复查 —— busy
        {
            let sessions = SessionsDomain::spawn(None);
            project(&sessions, SessionStatus::Running, true).await;
            let agent = spawn_agent(Script::default()).await;
            let recording = RecordingSink::handle();
            let outbox = AnswerOutbox::new();
            outbox.register(composite(), recording.clone());
            let outcome = deliver_first(&outbox, &sessions, &agent, &svc, id, &composite()).await;
            assert!(
                matches!(&outcome, Delivery::Failed(reason) if reason.contains("非空闲")),
                "{outcome:?}"
            );
            assert!(recording.payloads().is_empty(), "非 IDLE 不得触通道（不排队）");
            assert_eq!(handoff_of(&svc, id).await.status, Status::New, "零记录");
        }

        // 臂2：投影 Running且不 busy，但 `IsIdle` 精查报 false
        {
            let sessions = SessionsDomain::spawn(None);
            project(&sessions, SessionStatus::Running, false).await;
            let script = Script::default();
            script.inner.lock().expect("script").idle = Some(false);
            let agent = spawn_agent(script).await;
            let recording = RecordingSink::handle();
            let outbox = AnswerOutbox::new();
            outbox.register(composite(), recording.clone());
            let outcome = deliver_first(&outbox, &sessions, &agent, &svc, id, &composite()).await;
            assert!(
                matches!(&outcome, Delivery::Failed(reason) if reason.contains("正忙")),
                "{outcome:?}"
            );
            assert!(recording.payloads().is_empty(), "不排队");
            assert_eq!(handoff_of(&svc, id).await.status, Status::New, "零记录");
        }

        // 臂3：`IsIdle` 不可答（None = 超时/断链同途）→ Failed
        {
            let sessions = SessionsDomain::spawn(None);
            project(&sessions, SessionStatus::Running, false).await;
            let script = Script::default();
            script.inner.lock().expect("script").idle = None;
            let agent = spawn_agent(script).await;
            let recording = RecordingSink::handle();
            let outbox = AnswerOutbox::new();
            outbox.register(composite(), recording.clone());
            let outcome = deliver_first(&outbox, &sessions, &agent, &svc, id, &composite()).await;
            assert!(
                matches!(&outcome, Delivery::Failed(reason) if reason.contains("不可答")),
                "{outcome:?}"
            );
            assert!(recording.payloads().is_empty());
            assert_eq!(handoff_of(&svc, id).await.status, Status::New, "零记录");
        }

        // 臂4：活会话但通道缺失 → Failed 同上
        {
            let sessions = SessionsDomain::spawn(None);
            project(&sessions, SessionStatus::Running, false).await;
            let agent = spawn_agent(Script::default()).await;
            let outbox = AnswerOutbox::new(); // 未登记
            let outcome = deliver_first(&outbox, &sessions, &agent, &svc, id, &composite()).await;
            assert!(
                matches!(&outcome, Delivery::Failed(reason) if reason.contains("注入通道缺失")),
                "{outcome:?}"
            );
            assert_eq!(handoff_of(&svc, id).await.status, Status::New, "零记录");
        }

        let _ = std::fs::remove_dir_all(&dir);
    }

    /// task 4.2 (spec: A failed injection keeps the handoff retryable)：
    /// 通道在场但注入失败 → Failed、零记录、行留 `new` 可重试。
    #[tokio::test]
    async fn injection_failure_records_nothing_and_stays_retryable() {
        let (svc, dir) = bound_missive().await;
        let id = create_handoff(&svc, "# 任务").await;

        let sessions = SessionsDomain::spawn(None);
        project(&sessions, SessionStatus::Running, false).await;
        let agent = spawn_agent(Script::default()).await;
        let outbox = AnswerOutbox::new();
        outbox.register(composite(), Arc::new(FailingSink));

        let outcome = deliver_first(&outbox, &sessions, &agent, &svc, id, &composite()).await;
        assert!(
            matches!(&outcome, Delivery::Failed(reason) if reason.contains("transport gone")),
            "{outcome:?}"
        );
        assert_eq!(
            handoff_of(&svc, id).await.status,
            Status::New,
            "注入失败零记录、可重试"
        );
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// task 4.2：死路两臂 —— 找不到会话与 `Exited` 都走 Dead 且**不触通道**。
    #[tokio::test]
    async fn unknown_or_exited_target_is_dead_and_untouched() {
        let (svc, dir) = bound_missive().await;
        let id = create_handoff(&svc, "# 任务").await;

        let recording = RecordingSink::handle();
        let outbox = AnswerOutbox::new();
        outbox.register(composite(), recording.clone());
        let agent = spawn_agent(Script::default()).await;

        // 臂1：投影里没有这个会话（unknown）
        let sessions = SessionsDomain::spawn(None);
        project_empty(&sessions).await;
        let outcome = deliver_first(&outbox, &sessions, &agent, &svc, id, &composite()).await;
        assert_eq!(
            outcome,
            Delivery::Dead {
                session: NAME.to_string()
            },
            "{outcome:?}"
        );

        // 臂2：会话 Exited
        let sessions = SessionsDomain::spawn(None);
        project(&sessions, SessionStatus::Exited, false).await;
        let outcome = deliver_first(&outbox, &sessions, &agent, &svc, id, &composite()).await;
        assert_eq!(
            outcome,
            Delivery::Dead {
                session: NAME.to_string()
            },
            "{outcome:?}"
        );

        assert!(recording.payloads().is_empty(), "死路不得触通道");
        assert_eq!(
            handoff_of(&svc, id).await.status,
            Status::New,
            "死路零记录（记录在 port 层做）"
        );
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// task 4.3 (spec: A successful forward closes the handoff)：记录落
    /// `to` 改写 + `new → PhaseDone`，**无后继书信、不 finalize**。
    #[tokio::test]
    async fn record_rewrites_recipient_and_completes_without_successor() {
        let (svc, dir) = bound_missive().await;
        let id = create_handoff(&svc, "# 任务").await;
        let recorder = watch(&svc).await;

        record_forward(&svc, id, &composite())
            .await
            .expect("记录成功");

        let all = all_missives(&svc).await;
        assert_eq!(all.len(), 1, "恰好一封（不建后继）: {all:?}");
        let h = &all[0];
        assert_eq!(h.status, Status::PhaseDone, "new → PhaseDone");
        assert_eq!(h.to.kind, ActorType::Agent, "收件人改为会话");
        assert_eq!(h.to.id, composite(), "to = 目标复合身份");
        assert_eq!(
            h.from.id,
            composite(),
            "发起方不动（仍是交接会话）"
        );
        assert_eq!(h.prev, None, "无前驱");
        assert_eq!(h.missive_type, MissiveType::HandoffToImplement, "体裁不动");
        assert_eq!(h.content, "# 任务", "正文不动");
        assert_ne!(h.status, Status::Done, "不自动收口（finalize 不触发）");

        // 发布面：活跃侧回空、已完成侧带这封（面板据此收行）。
        let deadline = Instant::now() + Duration::from_secs(5);
        loop {
            let frames = recorder.0.lock().expect("recorder").clone();
            if let Some(snap) = frames.last()
                && snap.missives.is_empty()
                && snap.finished.iter().any(|m| m.id == id && m.status == Status::PhaseDone)
            {
                break;
            }
            assert!(Instant::now() < deadline, "发布面必须收敛");
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// task 4.3 (spec: Racing forwards record exactly one handoff)：双投
    /// 单记录 —— 第二次 `Complete` 撞 `IllegalTransition` 被容忍为已记。
    #[tokio::test]
    async fn racing_second_forward_records_exactly_one() {
        let (svc, dir) = bound_missive().await;
        let id = create_handoff(&svc, "# 任务").await;

        record_forward(&svc, id, &composite())
            .await
            .expect("第一笔");
        record_forward(&svc, id, &composite())
            .await
            .expect("第二笔容忍为已记");

        let all = all_missives(&svc).await;
        assert_eq!(all.len(), 1, "双投只留一条记录: {all:?}");
        assert_eq!(all[0].status, Status::PhaseDone, "状态机只走一次");
        assert_eq!(all[0].to.id, composite(), "收件人改写一次");
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// task 4.3 (spec: A dead target still records with an undelivered
    /// notice)：死路全链 —— 不触通道、照记、红条点名会话与未送达。
    #[tokio::test]
    async fn dead_target_records_and_notices_without_send() {
        let (svc, dir) = bound_missive().await;
        let id = create_handoff(&svc, "# 任务").await;

        let sessions = SessionsDomain::spawn(None);
        project(&sessions, SessionStatus::Exited, false).await;
        let agent = spawn_agent(Script::default()).await;
        let recording = RecordingSink::handle();
        let outbox = AnswerOutbox::new();
        outbox.register(composite(), recording.clone());
        let notices = AnswerNotices::default();
        let port = HostForwardPort::new(
            outbox,
            sessions,
            agent,
            svc.clone(),
            notices.clone(),
            tokio::runtime::Handle::current(),
        );

        let outcome = port.run(id, &composite()).await.expect("死路回执 Ok");
        assert_eq!(outcome, (), "死路回执 Ok（记录已完成）");
        assert!(recording.payloads().is_empty(), "死路不触通道");

        let taken = notices.take();
        assert_eq!(taken.len(), 1, "恰好一条红条: {taken:?}");
        let text = &taken[0].1;
        assert!(text.contains(NAME), "点名会话: {text}");
        assert!(text.contains("未送达"), "点明未送达: {text}");
        assert!(text.contains(&format!("#{id}")), "点名书信: {text}");

        let h = handoff_of(&svc, id).await;
        assert_eq!(h.status, Status::PhaseDone, "死路也照记");
        assert_eq!(h.to.id, composite(), "收件人改写为目标会话");
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// task 4.3 (spec: A failed forward records nothing)：失败回执 Err、
    /// 零记录、零红条（行留 `new` 可重试）。
    #[tokio::test]
    async fn failed_forward_records_nothing_and_notifies_nothing() {
        let (svc, dir) = bound_missive().await;
        let id = create_handoff(&svc, "# 任务").await;

        let sessions = SessionsDomain::spawn(None);
        project(&sessions, SessionStatus::Running, true).await; // busy
        let agent = spawn_agent(Script::default()).await;
        let outbox = AnswerOutbox::new();
        let notices = AnswerNotices::default();
        let port = HostForwardPort::new(
            outbox,
            sessions,
            agent,
            svc.clone(),
            notices.clone(),
            tokio::runtime::Handle::current(),
        );

        let err = port
            .run(id, &composite())
            .await
            .expect_err("非 idle 必须失败");
        assert!(err.contains("非空闲"), "点名原因: {err}");
        assert_eq!(handoff_of(&svc, id).await.status, Status::New, "零记录");
        assert!(notices.take().is_empty(), "失败不产红条（行自可见 retryable）");
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// task 4.3：送达全链 —— 注入一次、记录成对、零红条（成功路径对照）。
    #[tokio::test]
    async fn delivered_flow_records_without_notice() {
        let (svc, dir) = bound_missive().await;
        let md = "# 任务\n\n正文";
        let id = create_handoff(&svc, md).await;

        let sessions = SessionsDomain::spawn(None);
        project(&sessions, SessionStatus::Running, false).await;
        let agent = spawn_agent(Script::default()).await;
        let recording = RecordingSink::handle();
        let outbox = AnswerOutbox::new();
        outbox.register(composite(), recording.clone());
        let notices = AnswerNotices::default();
        let port = HostForwardPort::new(
            outbox,
            sessions,
            agent,
            svc.clone(),
            notices.clone(),
            tokio::runtime::Handle::current(),
        );

        port.run(id, &composite()).await.expect("成功回执 Ok");
        assert_eq!(recording.payloads().len(), 1, "送达恰好一次");
        assert_eq!(recording.payloads()[0], handoff_payload(id, md));
        assert!(notices.take().is_empty(), "送达不产红条");

        let h = handoff_of(&svc, id).await;
        assert_eq!(h.status, Status::PhaseDone, "记录成对");
        assert_eq!(h.to.id, composite(), "收件人改写");
        let _ = std::fs::remove_dir_all(&dir);
    }
}
