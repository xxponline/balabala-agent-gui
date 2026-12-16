//! 回答宿主半边（change add-agent-ask-tool design D6，含实现期修订）：
//! **送达先行** —— 路由（D8 重建比较）→ 存活判定 → 工厂期登记的 outbox
//! 取注入通道 → `[反馈]` prompt。记录三连与死路红条在 task 3.3 接续。
//!
//! 为何不问服务要 `Attach` 句柄（D6 修订锚）：`Attach` 是**挂载期一次性**
//! 登记 —— 配对表对活配对一律拒绝（`pairing.rs` 三路径），而每个活会话
//! 都已被控制台 attach 过；查询式 Attach 永远拿不到句柄。改为工厂在
//! spawn 后 `attach_handles()` **纯读**登记（不动配对表）。

use crate::vm::ask_tool::{OPERATOR_ID, display_name, find_session, newest_id};
use agent_service::contract::SessionStatus;
use agent_service::vm::SessionsDomain;
use kameo::actor::ActorRef;
use missive_service::contract::{
    ActorType, CompleteReq, CreateReq, GetChain, MissiveInfo, MissiveType, OpCall, OpError, Status,
};
use missive_service::ops::ParsedRequest;
use missive_service::service::MissiveService;
use pi_shell_rs::rpc::{CommandSender, ResponsePolicy};
use serde_json::{Value, json};
use std::collections::HashMap;
use std::sync::{Arc, Mutex, RwLock};
use std::time::Duration;

/// 注入超时（对齐 missive `VM_ASK_TIMEOUT` 口径；`followUp` 排队语义下
/// 超时 = transport 故障，不是"对方忙"）。仅生产装配面消费。
#[cfg_attr(test, allow(dead_code))] // spawn_pi_session 是 cfg(not(test))
pub const DELIVER_TIMEOUT: Duration = Duration::from_secs(15);

/// 注入通道（生产 = [`CommanderSink`]；测试 = 记录/失败桩）。
pub trait FeedbackSink: Send + Sync + 'static {
    /// 注入一帧 prompt 载荷；`Err` = 注入失败（可重试，零记录）。
    fn deliver(&self, payload: Value) -> Result<(), String>;
}

/// 生产通道：pi RPC prompt 注入（`followUp` = 忙排队、闲开新轮）。
/// 仅生产装配面（工厂登记）消费 —— 测试构建无 spawn_pi_session。
#[cfg_attr(test, allow(dead_code))]
pub struct CommanderSink(CommandSender);

#[cfg_attr(test, allow(dead_code))]
impl CommanderSink {
    pub fn new(commander: CommandSender) -> Self {
        Self(commander)
    }
}

impl FeedbackSink for CommanderSink {
    fn deliver(&self, payload: Value) -> Result<(), String> {
        self.0
            .send_command(payload, DELIVER_TIMEOUT, ResponsePolicy::RequireSuccess)
            .map(|_| ())
            .map_err(|e| format!("注入失败: {e}"))
    }
}

/// 工厂期登记的回答注入通道表（design D6 修订：`composite → FeedbackSink`）。
///
/// 登记点 = 会话创建（工厂 spawn 后 `attach_handles()` 纯读）；读点 =
/// 送达（**投影把关之后** —— 陈旧条目永远轮不到用，见 design Risks）。
#[derive(Clone, Default)]
pub struct AnswerOutbox {
    sinks: Arc<RwLock<HashMap<String, Arc<dyn FeedbackSink>>>>,
}

impl AnswerOutbox {
    pub fn new() -> Self {
        Self::default()
    }

    /// 登记（会话创建时；键 = D8 复合身份，与 `from.id` 同串）。
    pub fn register(&self, composite: String, sink: Arc<dyn FeedbackSink>) {
        self.sinks
            .write()
            .expect("answer outbox poisoned")
            .insert(composite, sink);
    }

    /// 取注入通道（路由与存活判定之后调用）。
    pub fn get(&self, composite: &str) -> Option<Arc<dyn FeedbackSink>> {
        self.sinks
            .read()
            .expect("answer outbox poisoned")
            .get(composite)
            .cloned()
    }
}

/// 注入载荷（spec: The reply is injected as correlated feedback）：
/// `[反馈 <问题id>] 正文` + `followUp`。纯函数 —— 测试钉精确 JSON。
pub fn feedback_payload(question_id: i64, text: &str) -> Value {
    json!({
        "type": "prompt",
        "message": pi_shell_rs::wait::feedback_message(&question_id.to_string(), text),
        "streamingBehavior": "followUp",
    })
}

/// 送达结局（design D6 分支）。
#[derive(Debug, Clone, PartialEq)]
pub enum Delivery {
    /// 已注入（`followUp`：忙排队、闲开新轮）。
    Delivered,
    /// 死路：发送方不是活会话（找不到 / `Exited`）→ task 3.3 照记 + 未送达红条。
    Dead { session: String },
    /// 活会话但通道缺失 / 注入失败 / 链读失败 → 中止可重试（零记录）。
    Failed(String),
}

/// 送达一步（spec: deliver first, record second 的**前一半**）。
///
/// 顺序：链读取 `from`（只读、零发布）→ 投影路由 + 存活闸 → outbox 取
/// 通道 → 注入。任何 `Failed` 都发生在记录之前（调用方不记任何东西）。
pub async fn deliver(
    outbox: &AnswerOutbox,
    sessions: &SessionsDomain,
    missive: &ActorRef<MissiveService>,
    question_id: i64,
    text: &str,
) -> Delivery {
    // 1) 取问题的发送方（链读；失败 = 通道问题，可重试）
    let chain = match chain_of(missive, question_id).await {
        Ok(chain) => chain,
        Err(reason) => return Delivery::Failed(reason),
    };
    let Some(from) = chain
        .into_iter()
        .find(|m| m.id == question_id)
        .map(|m| m.from)
    else {
        return Delivery::Failed(format!("missive {question_id} not found"));
    };

    // 2) 路由（D8 重建比较；仅 agent 发送方有会话）+ 存活闸
    let snap = sessions.snapshot();
    let Some(view) = &snap.sessions_view else {
        return Delivery::Dead {
            session: display_name(&from.id).to_string(),
        };
    };
    let target = (from.kind == ActorType::Agent)
        .then(|| find_session(&view.sessions, &from.id))
        .flatten();
    let Some(target) = target else {
        return Delivery::Dead {
            session: display_name(&from.id).to_string(),
        };
    };
    if target.status == SessionStatus::Exited {
        return Delivery::Dead {
            session: target.label().to_string(),
        };
    }

    // 3) 工厂期登记的通道（投影把关之后，陈旧条目到不了这里）
    let Some(sink) = outbox.get(&from.id) else {
        return Delivery::Failed(format!("会话 {} 注入通道缺失", target.label()));
    };

    // 4) 注入（失败零记录，框留文本可重试）
    match sink.deliver(feedback_payload(question_id, text)) {
        Ok(()) => Delivery::Delivered,
        Err(reason) => Delivery::Failed(reason),
    }
}

/// 链读（镜像 detail-content `ask_chain` 的回执形状；零发布）。
/// change add-handoff-to-implement：转发流水线（`handoff.rs`）同用。
pub(crate) async fn chain_of(
    svc: &ActorRef<MissiveService>,
    id: i64,
) -> Result<Vec<MissiveInfo>, String> {
    match tokio::time::timeout(
        missive_service::vm::VM_ASK_TIMEOUT,
        svc.ask(GetChain { id }),
    )
    .await
    {
        Ok(Ok(result)) => result.map_err(chain_failure_reason),
        Ok(Err(_)) => Err("书信服务不可达".to_string()),
        Err(_) => Err("书信服务超时".to_string()),
    }
}

/// `OpError` → 点名文案（detail-content `chain_failure_reason` 同款口径）。
fn chain_failure_reason(error: OpError) -> String {
    match error {
        OpError::NotFound(id) => format!("书信 #{id} 不存在"),
        OpError::NoWorkspace => "工作区未绑定".to_string(),
        other => format!("取链失败：{other}"),
    }
}

/// 单次结构化操作（tell + oneshot + 截止；MissiveVM `pump_op` 同款）。
/// change add-handoff-to-implement：转发记录（`UpdateReq` → `Complete`）同用。
pub(crate) async fn op_call(
    svc: &ActorRef<MissiveService>,
    op: ParsedRequest,
) -> Result<missive_service::contract::MissiveSnapshot, OpError> {
    let (tx, rx) = tokio::sync::oneshot::channel();
    if svc
        .tell(OpCall { op, reply: tx })
        .try_send()
        .is_err()
    {
        return Err(OpError::Store("missive service unreachable".to_string()));
    }
    match tokio::time::timeout(missive_service::vm::VM_ASK_TIMEOUT, rx).await {
        Ok(Ok(result)) => result,
        Ok(Err(_)) => Err(OpError::Store("missive service stopped".to_string())),
        Err(_) => Err(OpError::Store("missive operation timed out".to_string())),
    }
}

/// 记录三连（design D6 step 4）：`Complete(Q)` → `Create(A, prev=Q)` →
/// `Complete(A)`。`A.to = Q.from`（答复送回发送方）、`A.from =
/// user:operator`、标题 `Re: <Q 标题>`、solution/project 随 Q。
///
/// 重试收敛：Q 已 `PhaseDone` 视为第一步已满足（双击被域侧单飞拦下，
/// 这里的容忍只服务"第一步成功、第二步失败"的续跑）。
/// 调用前提：送达已成功或死路已跳过（spec: deliver first, record second）。
pub async fn record_answer(
    missive: &ActorRef<MissiveService>,
    question_id: i64,
    text: &str,
) -> Result<(), String> {
    // 题面：标题与发送方（answer.to = Q.from）
    let chain = chain_of(missive, question_id).await?;
    let Some(q) = chain.into_iter().find(|m| m.id == question_id) else {
        return Err(format!("书信 #{question_id} 不存在"));
    };

    // 1) Complete(Q)：new → PhaseDone（已完成 = 满足，容忍续跑）
    match op_call(
        missive,
        ParsedRequest::Complete(CompleteReq { id: question_id }),
    )
    .await
    {
        Ok(_) => {}
        Err(OpError::IllegalTransition {
            from: Status::PhaseDone,
            ..
        }) => {}
        Err(e) => return Err(format!("完成问题失败：{e}")),
    }

    // 2) Create(A)：user → agent、前驱 = Q
    let create = CreateReq {
        title: format!("Re: {}", q.title),
        content: text.to_string(),
        // 答案体裁由问题派生（spec: type mirroring）：ask_questions → 对账
        // 平铺文本；default → 原文照存。会话对：操作者不是会话，接收方 =
        // 提问会话（复合身份，仅记录）。
        missive_type: match q.missive_type {
            MissiveType::AskQuestions => MissiveType::AckQuestions,
            other => other,
        },
        from_session: None,
        to_session: (q.from.kind == ActorType::Agent).then(|| q.from.id.clone()),
        from: missive_service::contract::Actor {
            kind: ActorType::User,
            id: OPERATOR_ID.to_string(),
        },
        to: q.from,
        solution: q.solution,
        project: q.project,
        prev: Some(question_id),
    };
    let snap = op_call(missive, ParsedRequest::Create(create))
        .await
        .map_err(|e| format!("记录回答失败：{e}"))?;
    let answer_id = newest_id(&snap).ok_or_else(|| "回答快照为空".to_string())?;

    // 3) Complete(A)：建成即完成（人类路径免 processing，进已完成面）
    op_call(
        missive,
        ParsedRequest::Complete(CompleteReq { id: answer_id }),
    )
    .await
    .map_err(|e| format!("完成回答失败：{e}"))?;
    Ok(())
}

/// 未送达红条的入站队列（`QueueOpener` 同款传送带：answer port 的后台
/// 任务入队，app 泵拍 [`crate::vm::Domains::dispatch`] 出队回灌 notice
/// 域 —— `Entity` 只能主线程改，design D9）。
#[derive(Clone, Default)]
pub struct AnswerNotices {
    queue: Arc<Mutex<Vec<crate::view::shell::notices::Notice>>>,
}

impl AnswerNotices {
    /// 入队（后台线程安全）。
    pub fn push(&self, text: String) {
        self.queue
            .lock()
            .expect("answer notices poisoned")
            .push((None, text));
    }

    /// 排水（泵拍调用；空队零成本）。
    pub fn take(&self) -> Vec<crate::view::shell::notices::Notice> {
        std::mem::take(&mut *self.queue.lock().expect("answer notices poisoned"))
    }
}

/// 宿主回答口（`detail_content::AnswerPort` 实现；bootstrap 注入 detail 域）：
/// 送达 → 记录 → 死路红条（design D6 全序）。`submit` 立即回 receiver，
/// 流水线在自有运行时上跑 —— 域信箱永不挂等待。
#[derive(Clone)]
pub struct HostAnswerPort {
    outbox: AnswerOutbox,
    sessions: SessionsDomain,
    missive: ActorRef<MissiveService>,
    notices: AnswerNotices,
    runtime: tokio::runtime::Handle,
}

impl HostAnswerPort {
    pub fn new(
        outbox: AnswerOutbox,
        sessions: SessionsDomain,
        missive: ActorRef<MissiveService>,
        notices: AnswerNotices,
        runtime: tokio::runtime::Handle,
    ) -> Self {
        Self {
            outbox,
            sessions,
            missive,
            notices,
            runtime,
        }
    }

    /// 流水线（spec: deliver first / dead-session boundary）。
    async fn run(&self, id: i64, text: &str) -> Result<(), String> {
        match deliver(&self.outbox, &self.sessions, &self.missive, id, text).await {
            Delivery::Delivered => record_answer(&self.missive, id, text).await,
            Delivery::Dead { session } => {
                // 死路：照记（记录是承诺）→ 红条点名未送达（送达是尽力）。
                record_answer(&self.missive, id, text).await?;
                self.notices.push(format!(
                    "书信 #{id} 的答案已记录，但会话 {session} 已关闭 — 未送达"
                ));
                Ok(())
            }
            Delivery::Failed(reason) => Err(reason),
        }
    }
}

impl detail_content::AnswerPort for HostAnswerPort {
    fn submit(
        &self,
        id: i64,
        text: String,
    ) -> tokio::sync::oneshot::Receiver<Result<(), String>> {
        let (tx, rx) = tokio::sync::oneshot::channel();
        let port = self.clone();
        self.runtime.spawn(async move {
            let outcome = port.run(id, &text).await;
            let _ = tx.send(outcome);
        });
        rx
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use agent_service::contract::{SessionId, SessionInfo, SessionView};
    use detail_content::AnswerPort as _; // submit 是 trait 方法
    use missive_service::contract::{Actor, CreateReq, OpCall, SetWorkspaceReq, Status};
    use missive_service::ops::ParsedRequest;
    use std::sync::Mutex;
    use std::time::Instant;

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

    const ROOT: &str = "/repos/a/foo";
    const NAME: &str = "foo/pi-1";

    fn composite() -> String {
        crate::vm::ask_tool::composite_id(std::path::Path::new(ROOT), NAME)
    }

    /// 每测独立工作区（pid + 进程内原子序 —— 时钟粒度微秒级，
    /// 并行同 µs 会撞名互踩目录，已实测炸过 readonly/cantopen）。
    fn bound_missive_dir() -> std::path::PathBuf {
        static SEQ: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
        let n = SEQ.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        let dir = std::env::temp_dir().join(format!(
            "answer-deliver-{}-{n}",
            std::process::id()
        ));
        std::fs::create_dir_all(&dir).expect("temp ws");
        dir
    }

    /// 起真 missive 服务 + 绑定临时工作区。
    async fn bound_missive() -> (ActorRef<MissiveService>, std::path::PathBuf) {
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

    /// 造一封指定发送方的问题（绑定 offload 在途 → NoWorkspace 短暂重试）。
    async fn create_question(svc: &ActorRef<MissiveService>, from_id: &str) -> i64 {
        send_create(
            svc,
            CreateReq {
                title: "用 A 还是 B?".into(),
                content: "1. 选哪个".into(),
                missive_type: Default::default(),
                from_session: None,
                to_session: None,
                from: Actor {
                    kind: ActorType::Agent,
                    id: from_id.to_string(),
                },
                to: Actor {
                    kind: ActorType::User,
                    id: "operator".into(),
                },
                solution: None,
                project: None,
                prev: None,
            },
        )
        .await
    }

    /// 造一封 ask_questions 问题（结构化载荷；2.2 派生测试与 e2e 用）。
    async fn create_ask_question(svc: &ActorRef<MissiveService>, from_id: &str) -> i64 {
        send_create(
            svc,
            CreateReq {
                title: "用哪个方案？".into(),
                content: r#"{"context":"背景说明","questions":[{"index":"1","title":"选哪个方案？","content":"正文","suggestions":["方案 A","方案 B"]}]}"#.into(),
                missive_type: MissiveType::AskQuestions,
                from_session: Some(from_id.to_string()),
                to_session: None,
                from: Actor {
                    kind: ActorType::Agent,
                    id: from_id.to_string(),
                },
                to: Actor {
                    kind: ActorType::User,
                    id: "operator".into(),
                },
                solution: None,
                project: None,
                prev: None,
            },
        )
        .await
    }

    /// 发 create 并取新 id（NoWorkspace = 绑定在途，短暂重试）。
    async fn send_create(svc: &ActorRef<MissiveService>, req: CreateReq) -> i64 {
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

    /// 会话投影（Running；root/name 与复合身份匹配）。
    /// 注入投影并等落地（`push_projection` 是 tell —— 读在落地前会误判 Dead）。
    async fn project(sessions: &SessionsDomain, view: SessionView) {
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

    fn projection(status: SessionStatus) -> SessionView {
        SessionView {
            sessions: std::sync::Arc::from(vec![SessionInfo {
                id: SessionId(7),
                name: NAME.to_string(),
                display_name: None,
                project_root: std::path::Path::new(ROOT).to_path_buf(),
                status,
                busy: false,
            }]),
            active: None,
        }
    }

    /// 快照读（问题必须仍在 `new` = 零记录）。
    async fn question_status(svc: &ActorRef<MissiveService>, id: i64) -> Status {
        let snap = svc.ask(GetState).await.expect("ask 直答");
        snap.missives
            .iter()
            .chain(snap.finished.iter())
            .find(|m| m.id == id)
            .map(|m| m.status)
            .expect("问题必须在")
    }

    use missive_service::contract::GetState;

    /// task 3.2 (spec: correlated feedback / followUp)：活会话的通道收到
    /// **精确**载荷 —— `[反馈 <id>] 正文` + prompt + followUp。
    #[tokio::test]
    async fn live_session_sink_receives_exact_feedback_payload() {
        let (svc, dir) = bound_missive().await;
        let q = create_question(&svc, &composite()).await;

        let sessions = SessionsDomain::spawn(None);
        project(&sessions, projection(SessionStatus::Running)).await;

        let recording = RecordingSink::handle();
        let outbox = AnswerOutbox::new();
        outbox.register(composite(), recording.clone());

        let outcome = deliver(&outbox, &sessions, &svc, q, "答：用 A").await;
        assert_eq!(outcome, Delivery::Delivered, "{outcome:?}");

        let payloads = recording.payloads();
        assert_eq!(payloads.len(), 1, "恰好注入一次: {payloads:?}");
        assert_eq!(
            payloads[0],
            json!({
                "type": "prompt",
                "message": format!("[反馈 {q}] 答：用 A"),
                "streamingBehavior": "followUp",
            }),
            "载荷必须逐字节精确"
        );
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// task 3.2：通道缺失（活会话但工厂未登记）→ 失败中止、零记录。
    #[tokio::test]
    async fn outbox_miss_aborts_with_question_still_new() {
        let (svc, dir) = bound_missive().await;
        let q = create_question(&svc, &composite()).await;

        let sessions = SessionsDomain::spawn(None);
        project(&sessions, projection(SessionStatus::Running)).await;

        let outbox = AnswerOutbox::new(); // 未登记
        let outcome = deliver(&outbox, &sessions, &svc, q, "答").await;
        assert!(
            matches!(&outcome, Delivery::Failed(reason) if reason.contains("注入通道缺失")),
            "{outcome:?}"
        );
        assert_eq!(
            question_status(&svc, q).await,
            Status::New,
            "失败必须零记录"
        );
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// task 3.2：注入失败 → 失败中止、零记录（框留文本由视图自理）。
    #[tokio::test]
    async fn send_failure_aborts_with_question_still_new() {
        let (svc, dir) = bound_missive().await;
        let q = create_question(&svc, &composite()).await;

        let sessions = SessionsDomain::spawn(None);
        project(&sessions, projection(SessionStatus::Running)).await;

        let outbox = AnswerOutbox::new();
        outbox.register(composite(), Arc::new(FailingSink));

        let outcome = deliver(&outbox, &sessions, &svc, q, "答").await;
        assert!(
            matches!(&outcome, Delivery::Failed(reason) if reason.contains("transport gone")),
            "{outcome:?}"
        );
        assert_eq!(
            question_status(&svc, q).await,
            Status::New,
            "失败必须零记录"
        );
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// 死路两臂（spec: unknown / exited sender）：找不到会话与 `Exited`
    /// 都走 Dead 且**不触通道**（3.3 接红条）。
    #[tokio::test]
    async fn unknown_or_exited_sender_is_dead_and_untouched() {
        let (svc, dir) = bound_missive().await;
        let q = create_question(&svc, &composite()).await;

        let recording = RecordingSink::handle();
        let outbox = AnswerOutbox::new();
        outbox.register(composite(), recording.clone());

        // 臂1：投影里没有这个会话
        let sessions = SessionsDomain::spawn(None);
        project(
            &sessions,
            SessionView {
                sessions: std::sync::Arc::from([]),
                active: None,
            },
        )
        .await;
        let outcome = deliver(&outbox, &sessions, &svc, q, "答").await;
        assert_eq!(
            outcome,
            Delivery::Dead {
                session: NAME.to_string()
            },
            "{outcome:?}"
        );

        // 臂2：会话 Exited
        let sessions = SessionsDomain::spawn(None);
        project(&sessions, projection(SessionStatus::Exited)).await;
        let outcome = deliver(&outbox, &sessions, &svc, q, "答").await;
        assert_eq!(outcome, Delivery::Dead { session: NAME.into() });

        assert!(recording.payloads().is_empty(), "死路不得触通道");
        assert_eq!(
            question_status(&svc, q).await,
            Status::New,
            "死路零记录（3.3 记）"
        );
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// 快照全件（两面合并）读。
    async fn all_missives(svc: &ActorRef<MissiveService>) -> Vec<missive_service::contract::MissiveInfo> {
        let snap = svc.ask(GetState).await.expect("ask 直答");
        let mut all = snap.missives;
        all.extend(snap.finished);
        all
    }

    /// task 3.3 (spec: The answer is recorded as a successor missive)：
    /// 记录三连落 Q、A 双 `PhaseDone`，A 前驱 = Q、from/to 对调、
    /// `Re:` 标题与正文原样。
    #[tokio::test]
    async fn record_sequence_pairs_question_and_answer() {
        let (svc, dir) = bound_missive().await;
        let q = create_question(&svc, &composite()).await;

        record_answer(&svc, q, "答：用 A").await.expect("记录成功");

        let all = all_missives(&svc).await;
        assert_eq!(all.len(), 2, "恰好 Q + A: {all:?}");
        let q_rec = all.iter().find(|m| m.id == q).expect("Q 必须在");
        let a_rec = all.iter().find(|m| m.prev == Some(q)).expect("A 必须在");
        assert_eq!(q_rec.status, Status::PhaseDone, "Q 离开活跃面");
        assert_eq!(a_rec.status, Status::PhaseDone, "A 建成即完成");
        assert_eq!(a_rec.title, format!("Re: {}", q_rec.title));
        assert_eq!(a_rec.content, "答：用 A");
        assert_eq!(
            a_rec.missive_type,
            MissiveType::Default,
            "default 问题 → default 答案（原文照存）"
        );
        assert_eq!(a_rec.from.kind, ActorType::User);
        assert_eq!(a_rec.from.id, OPERATOR_ID);
        assert_eq!(a_rec.to.kind, ActorType::Agent);
        assert_eq!(a_rec.to.id, composite(), "答复送回发送方");
        assert!(
            a_rec.solution.is_none() && a_rec.project.is_none(),
            "随 Q 的归属（本例 Q 无）"
        );
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// add-structured-ask-questions 2.2：ask_questions 问题 → 答案体裁派生
    /// 为 ack_questions，平铺对账原文落地（逐题 index+title、不含 context），
    /// 送达文 = 答案内容（spec: type mirroring / flat reconciliation）。
    #[tokio::test]
    async fn ask_question_answer_records_flat_ack() {
        let (svc, dir) = bound_missive().await;
        let q = create_ask_question(&svc, &composite()).await;

        // 送达先行（真实全序），载荷携带同一平铺文本。
        let sessions = SessionsDomain::spawn(None);
        project(&sessions, projection(SessionStatus::Running)).await;
        let recording = RecordingSink::handle();
        let outbox = AnswerOutbox::new();
        outbox.register(composite(), recording.clone());

        let flat = missive_service::content::compose_ack(&[
            missive_service::content::AckItem {
                index: "1".into(),
                title: "选哪个方案？".into(),
                answer: "方案 A".into(),
            },
        ]);
        let outcome = deliver(&outbox, &sessions, &svc, q, &flat).await;
        assert_eq!(outcome, Delivery::Delivered, "{outcome:?}");
        assert_eq!(
            recording.payloads()[0],
            feedback_payload(q, &flat),
            "送达文即答案内容（平铺对账）"
        );

        record_answer(&svc, q, &flat).await.expect("记录成功");

        let all = all_missives(&svc).await;
        assert_eq!(all.len(), 2, "Q + A: {all:?}");
        let q_rec = all.iter().find(|m| m.id == q).expect("Q 必须在");
        let a_rec = all.iter().find(|m| m.prev == Some(q)).expect("A 必须在");
        assert_eq!(q_rec.status, Status::PhaseDone, "Q 离开活跃面");
        assert_eq!(a_rec.status, Status::PhaseDone, "A 建成即完成");
        assert_eq!(
            a_rec.missive_type,
            MissiveType::AckQuestions,
            "体裁由问题派生"
        );
        assert_eq!(a_rec.content, flat, "平铺对账原文落地");
        assert!(
            a_rec.content.contains("[1] 选哪个方案？"),
            "逐题 index+title: {}",
            a_rec.content
        );
        assert!(
            !a_rec.content.contains("背景说明"),
            "共享 context 不进对账: {}",
            a_rec.content
        );
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// task 3.3 死路全链 (spec: Dead-session answers are recorded with an
    /// undelivered notice)：Exited 发送方 —— 不触通道、照记、红条点名
    /// 会话与未送达，回执 `Ok`。
    #[tokio::test]
    async fn dead_sender_records_and_notices_without_send() {
        let (svc, dir) = bound_missive().await;
        let q = create_question(&svc, &composite()).await;

        let sessions = SessionsDomain::spawn(None);
        project(&sessions, projection(SessionStatus::Exited)).await;
        let recording = RecordingSink::handle();
        let outbox = AnswerOutbox::new();
        outbox.register(composite(), recording.clone());
        let notices = AnswerNotices::default();
        let port = HostAnswerPort::new(
            outbox,
            sessions,
            svc.clone(),
            notices.clone(),
            tokio::runtime::Handle::current(),
        );

        let outcome = port
            .submit(q, "答：用 A".to_string())
            .await
            .expect("回执通道在");
        assert_eq!(outcome, Ok(()), "{outcome:?}");
        assert!(recording.payloads().is_empty(), "死路不触通道");

        let taken = notices.take();
        assert_eq!(taken.len(), 1, "恰好一条红条: {taken:?}");
        let text = &taken[0].1;
        assert!(text.contains(NAME), "点名会话: {text}");
        assert!(text.contains("未送达"), "点明未送达: {text}");
        assert!(text.contains(&format!("#{q}")), "点名书信: {text}");

        let all = all_missives(&svc).await;
        assert!(
            all.iter().all(|m| m.status == Status::PhaseDone),
            "死路也必须完成 Q+A 记录: {all:?}"
        );
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// 送达路径全链：注入一次、无红条、Q+A 成对落账。
    #[tokio::test]
    async fn delivered_flow_records_without_notice() {
        let (svc, dir) = bound_missive().await;
        let q = create_question(&svc, &composite()).await;

        let sessions = SessionsDomain::spawn(None);
        project(&sessions, projection(SessionStatus::Running)).await;
        let recording = RecordingSink::handle();
        let outbox = AnswerOutbox::new();
        outbox.register(composite(), recording.clone());
        let notices = AnswerNotices::default();
        let port = HostAnswerPort::new(
            outbox,
            sessions,
            svc.clone(),
            notices.clone(),
            tokio::runtime::Handle::current(),
        );

        let outcome = port
            .submit(q, "答：用 A".to_string())
            .await
            .expect("回执通道在");
        assert_eq!(outcome, Ok(()), "{outcome:?}");
        assert_eq!(recording.payloads().len(), 1, "送达恰好一次");
        assert!(notices.take().is_empty(), "送达不产生红条");

        let all = all_missives(&svc).await;
        assert_eq!(all.len(), 2, "Q + A: {all:?}");
        assert!(
            all.iter().all(|m| m.status == Status::PhaseDone),
            "双 PhaseDone: {all:?}"
        );
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// task 5.1 端到端（host 面）：executor 提问 → **发布快照**（面板同源
    /// 读面，订阅而非 GetState）活跃侧出现；宿主回答口全程（送达 → 记录
    /// → 刷新）→ 已完成侧携带 Q+A、活跃侧回空、送达恰一次载荷精确、
    /// 零红条；链读含答案成员。
    #[tokio::test]
    async fn end_to_end_ask_then_answer_through_published_snapshot() {
        use missive_service::contract::{MissivesChanged, PushPort, VmHandle, WatchReq};

        /// 发布面记录器（面板的同源读面）。
        struct Recorder(Mutex<Vec<missive_service::contract::MissiveSnapshot>>);
        impl PushPort for Recorder {
            fn push(&self, event: MissivesChanged) {
                self.0.lock().expect("recorder").push(event.0);
            }
        }

        let (svc, dir) = bound_missive().await;
        let recorder = Arc::new(Recorder(Mutex::new(Vec::new())));
        svc.tell(WatchReq {
            vm: VmHandle(recorder.clone()),
        })
        .try_send()
        .expect("watch 必达");
        let last = |r: &Arc<Recorder>| r.0.lock().expect("recorder").last().cloned();

        // 1) 提问：真执行器（ask_tool）创建 —— 执行器为同步桥线程设计
        // （Handle::block_on），经 spawn_blocking 驱动（生产同途）。
        let exec = crate::vm::ask_tool::session_tool_executor(crate::vm::ask_tool::AskContext {
            root: std::path::PathBuf::from(ROOT),
            name: NAME.to_string(),
            missive: svc.clone(),
            ask_timeout: Duration::from_secs(10),
            runtime: tokio::runtime::Handle::current(),
            owner: None,
        });
        let result = tokio::task::spawn_blocking(move || {
            let deadline = Instant::now() + Duration::from_secs(5);
            loop {
                let r = exec(
                    crate::vm::ask_tool::ASK_USER,
                    json!({
                        "title": "用 A 还是 B?",
                        "questions": [
                            {"title": "选哪个方案？", "content": "正文",
                             "suggestions": ["方案 A", "方案 B"]}
                        ]
                    }),
                );
                if r.is_error
                    && r.text.contains("no workspace bound")
                    && Instant::now() < deadline
                {
                    std::thread::sleep(Duration::from_millis(20)); // 绑定在途
                    continue;
                }
                break r;
            }
        })
        .await
        .expect("blocking ask");
        assert!(!result.is_error, "提问必须成功: {}", result.text);
        assert!(result.terminate, "提问必须收束");

        // 发布面出现（活跃侧）
        let q = {
            let deadline = Instant::now() + Duration::from_secs(5);
            loop {
                if let Some(snap) = last(&recorder)
                    && let Some(m) = snap.missives.last()
                {
                    break m.id;
                }
                assert!(Instant::now() < deadline, "提问必须发布到活跃侧");
                tokio::time::sleep(Duration::from_millis(20)).await;
            }
        };
        assert!(result.text.contains(&format!("#{q}")), "结果点名 id: {}", result.text);

        // 2) 回答：宿主口全程（平铺对账文 = 表单组包产物）
        let flat = missive_service::content::compose_ack(&[
            missive_service::content::AckItem {
                index: "1".into(),
                title: "选哪个方案？".into(),
                answer: "答：用 A".into(),
            },
        ]);
        let sessions = SessionsDomain::spawn(None);
        project(&sessions, projection(SessionStatus::Running)).await;
        let recording = RecordingSink::handle();
        let outbox = AnswerOutbox::new();
        outbox.register(composite(), recording.clone());
        let notices = AnswerNotices::default();
        let port = HostAnswerPort::new(
            outbox,
            sessions,
            svc.clone(),
            notices.clone(),
            tokio::runtime::Handle::current(),
        );
        let outcome = port
            .submit(q, flat.clone())
            .await
            .expect("回执通道");
        assert_eq!(outcome, Ok(()), "{outcome:?}");

        // 3) 发布面收敛：Q+A 双 PhaseDone 进已完成侧、活跃侧回空
        let deadline = Instant::now() + Duration::from_secs(5);
        loop {
            let snap = last(&recorder).expect("发布必有帧");
            let q_done = snap
                .finished
                .iter()
                .any(|m| m.id == q && m.status == Status::PhaseDone);
            let a_done = snap
                .finished
                .iter()
                .any(|m| m.prev == Some(q) && m.status == Status::PhaseDone);
            if q_done && a_done && snap.missives.is_empty() {
                break;
            }
            assert!(Instant::now() < deadline, "发布面必须收敛: {snap:?}");
            tokio::time::sleep(Duration::from_millis(20)).await;
        }

        // 4) 送达恰一次、载荷精确、零红条
        let payloads = recording.payloads();
        assert_eq!(payloads.len(), 1, "送达恰一次: {payloads:?}");
        assert_eq!(payloads[0], feedback_payload(q, &flat), "载荷精确");
        assert!(notices.take().is_empty(), "送达不产红条");

        // 5) 链读含答案成员（head→tail: Q → A）
        let chain = chain_of(&svc, q).await.expect("链读");
        assert_eq!(chain.len(), 2, "Q + A: {chain:?}");
        assert_eq!(chain[0].id, q);
        assert_eq!(chain[1].prev, Some(q));
        assert_eq!(chain[1].content, flat, "送达文 = 答案内容 = 平铺对账");
        assert_eq!(
            chain[1].missive_type,
            MissiveType::AckQuestions,
            "答案体裁派生"
        );
        let _ = std::fs::remove_dir_all(&dir);
    }
}
