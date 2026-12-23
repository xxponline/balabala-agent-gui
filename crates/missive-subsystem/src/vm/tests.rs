//! VM actor 用例（clean-batch task 2.3 验收面）—— 无窗口、无 gpui：
//! "喂消息、推时钟、断快照" 形态（spec: Domain logic is testable without
//! a window）。服务侧裸起真 actor（同 crate `cfg(test)` 缝）。

use super::*;
use crate::contract::{MissiveEvents, MissiveSnapshot};
use crate::service::MissiveService;
use crate::store::sqlite::SqliteStore;
use app_core::kameo::actor::PreparedActor;
use app_core::kameo::mailbox;

fn temp_ws(tag: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!(
        "missive-vm-{tag}-{}-{}",
        std::process::id(),
        crate::store::now_ms()
    ));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    dir
}

/// 裸起一个已装内存库的服务 actor（VM 集成用例用）。
fn service_with_store() -> ActorRef<MissiveService> {
    let pair = mailbox::bounded::<MissiveService>(crate::service::SERVICE_MAILBOX_BOUND);
    let prepared = PreparedActor::new(pair);
    let me = prepared.actor_ref().clone();
    let mut svc = MissiveService::new().with_self_ref(me.clone());
    svc.install_store(Box::new(SqliteStore::open_in_memory().expect("memory db")));
    let _join = prepared.spawn(svc);
    me
}

fn bridged_domain() -> MissiveDomain {
    // 服务 actor 与 VM actor 同宿主 runtime（1-worker, 定时器可用）。
    let _guard = vm_runtime().enter();
    let svc = service_with_store();
    let dom = MissiveDomain::spawn(Some(svc));
    drop(_guard);
    dom
}

fn create_op(title: &str) -> ParsedRequest {
    ParsedRequest::Create(crate::contract::CreateReq {
        title: title.into(),
        content: "c".into(),
        missive_type: Default::default(),
        from_session: None,
        to_session: None,
        from: crate::contract::Actor {
            kind: crate::contract::ActorType::Agent,
            id: "agent-1".into(),
        },
        to: crate::contract::Actor {
            kind: crate::contract::ActorType::User,
            id: "operator".into(),
        },
        solution: None,
        project: None,
        prev: None,
    })
}

/// 轮询断言（跨 runtime 观察; 上限即失败, 不挂死）。
async fn wait_until(mut cond: impl FnMut() -> bool, secs: u64) -> bool {
    let deadline = std::time::Instant::now() + Duration::from_secs(secs);
    loop {
        if cond() {
            return true;
        }
        if std::time::Instant::now() >= deadline {
            return false;
        }
        app_core::tokio::time::sleep(Duration::from_millis(5)).await;
    }
}

/// 绑定命令 → 服务清场/开库推送 → 快照版本递增、视图镜像落位。
#[app_core::tokio::test(crate = "app_core::tokio", flavor = "multi_thread", worker_threads = 2)]
async fn bind_command_lands_versioned_snapshot() {
    let dir = temp_ws("bind");
    let dom = bridged_domain();
    assert!(dom.snapshot().is_none(), "起点无快照");
    assert!(dom.bind_workspace(dir.clone()), "命令受理");
    assert!(
        wait_until(|| dom.view().is_some(), 5).await,
        "绑定后必有推送落快照"
    );
    assert!(dom.version() >= 1, "版本单调");
    let _ = std::fs::remove_dir_all(&dir);
}

/// 同值重绑 → VM 零动作（不重复 tell 服务、不新版本）。
#[app_core::tokio::test(crate = "app_core::tokio", flavor = "multi_thread", worker_threads = 2)]
async fn unchanged_bind_is_noop() {
    let dir = temp_ws("noop");
    let dom = bridged_domain();
    dom.bind_workspace(dir.clone());
    assert!(wait_until(|| dom.view().is_some(), 5).await);
    let v = dom.version();
    let c = dom.counters().bind_sends;
    // GUI 每泵拍重调同值 bind（headed 实拍发现的回归钉）：handle 侧
    // 去重 ⇒ 零冗余消息、零计数增长。
    for _ in 0..5 {
        assert!(dom.bind_workspace(dir.clone()), "同值去重返回 true");
    }
    app_core::tokio::time::sleep(Duration::from_millis(100)).await;
    assert_eq!(dom.version(), v, "同值绑定不得发布");
    assert_eq!(dom.counters().bind_sends, c, "同值重调不得投命令/计数");
    let _ = std::fs::remove_dir_all(&dir);
}

/// debug 操作 → 回执落 debug_result（序号 +1）+ 视图镜像同帧更新。
#[app_core::tokio::test(crate = "app_core::tokio", flavor = "multi_thread", worker_threads = 2)]
async fn debug_op_lands_sequenced_result() {
    let dom = bridged_domain();
    assert!(dom.debug_op(create_op("first")));
    assert!(
        wait_until(|| dom.debug_result().is_some(), 5).await,
        "操作回执必落位"
    );
    let (seq, result) = dom.debug_result().unwrap();
    assert_eq!(seq, 1, "首条回执序号 1");
    let snap = result.expect("create accepted");
    assert_eq!(snap.missives.len(), 1);
    assert!(
        wait_until(|| dom.view().is_some_and(|v| v.missives.len() == 1), 5).await,
        "视图镜像随推送落地"
    );

    // 第二条回执序号单调。
    dom.debug_op(create_op("second"));
    assert!(wait_until(|| dom.debug_result().is_some_and(|(s, _)| s == 2), 5).await);
}

/// 服务停摆 → 操作截止命中 → debug 回执点名超时 + 观测计数。
#[app_core::tokio::test(crate = "app_core::tokio", flavor = "multi_thread", worker_threads = 2)]
async fn op_timeout_lands_named_error() {
    let _guard = vm_runtime().enter();
    let (svc, _gate) = MissiveService::spawn_bridged_gated();
    let dom = MissiveDomain::spawn(Some(svc.clone()));
    drop(_guard);
    svc.tell(crate::service::Gate).try_send().expect("空信箱必达");
    // 逐实例 0 时长截止覆写缝 ⇒ 必超时（确定性, 与调度无关）。
    *dom.shared.ask_timeout.lock().unwrap() = Some(Duration::ZERO);
    assert!(dom.debug_op(create_op("timeout")));
    assert!(
        wait_until(
            || dom.debug_result().is_some_and(|(_, r)| r
                .as_ref()
                .is_err_and(|e| matches!(e, OpError::Store(m) if m.contains("timed out")))),
            5
        )
        .await,
        "超时必须落点名回执"
    );
    assert!(dom.counters().ask_timeouts >= 1, "超时计入观测口");
}

/// 服务缺位 → 绑定自愈：set_service 补给后重试拍自动绑定。
#[app_core::tokio::test(crate = "app_core::tokio", flavor = "multi_thread", worker_threads = 2)]
async fn bind_self_heals_after_service_arrives() {
    let dir = temp_ws("heal");
    let _guard = vm_runtime().enter();
    let dom = MissiveDomain::spawn(None); // 句柄缺位
    drop(_guard);
    assert!(dom.bind_workspace(dir.clone()));
    app_core::tokio::time::sleep(Duration::from_millis(80)).await;
    assert!(dom.view().is_none(), "缺位期不得有推送");

    let _guard = vm_runtime().enter();
    let svc = service_with_store();
    dom.set_service(Some(svc));
    drop(_guard);
    assert!(
        wait_until(|| dom.view().is_some(), 5).await,
        "补给后重试拍必须完成绑定"
    );
    let _ = std::fs::remove_dir_all(&dir);
}

/// 服务缺位 → debug 操作立即落可见错误（不静默丢）。
#[app_core::tokio::test(crate = "app_core::tokio", flavor = "multi_thread", worker_threads = 2)]
async fn op_without_service_lands_visible_error() {
    let _guard = vm_runtime().enter();
    let dom = MissiveDomain::spawn(None);
    drop(_guard);
    assert!(dom.debug_op(create_op("orphan")));
    assert!(
        wait_until(
            || dom.debug_result().is_some_and(|(_, r)| r.is_err()),
            3
        )
        .await,
        "缺位必须落可见回执"
    );
}

/// wake 竞态（两道门）：burst 推送皆发布；决策后再落版不丢 —— render
/// 读当下最新并记其版本（asset 同款钉）。
#[app_core::tokio::test(crate = "app_core::tokio", flavor = "multi_thread", worker_threads = 2)]
async fn version_gates_coalesce_without_loss() {
    let dom = bridged_domain();
    let snap1 = MissivesChanged(MissiveSnapshot {
        generation: 1,
        ..MissiveSnapshot::default()
    });
    let snap2 = MissivesChanged(MissiveSnapshot {
        generation: 2,
        ..MissiveSnapshot::default()
    });
    MissiveEvents::push_missives(&crate::vm::VmEvents(dom.vm.clone()), snap1);
    MissiveEvents::push_missives(&crate::vm::VmEvents(dom.vm.clone()), snap2);
    assert!(wait_until(|| dom.version() >= 2, 5).await, "burst 两版皆发布");

    let decided = dom.version();
    MissiveEvents::push_missives(
        &crate::vm::VmEvents(dom.vm.clone()),
        MissivesChanged(MissiveSnapshot {
            generation: 3,
            ..MissiveSnapshot::default()
        }),
    );
    assert!(wait_until(|| dom.version() > decided, 5).await);
    let painted = dom.snapshot().unwrap();
    assert!(painted.version >= decided, "读到的是所绘时刻的最新版本");
    assert_eq!(dom.version(), painted.version, "同间隔内多版本合并为一次重绘");
}

/// fail-fast 受理面：VM 信箱满 → 命令立即失败（不等待）, 计数留痕。
#[app_core::tokio::test(crate = "app_core::tokio", flavor = "multi_thread", worker_threads = 2)]
async fn command_send_fails_fast_when_vm_mailbox_full() {
    let _guard = vm_runtime().enter();
    let (svc, _gate) = MissiveService::spawn_bridged_gated();
    let dom = MissiveDomain::spawn(Some(svc.clone()));
    drop(_guard);
    svc.tell(crate::service::Gate).try_send().expect("空信箱必达");
    // 大截止 ⇒ 首条 debug_op 的 handler 挂在回执 await 上, 信箱积压。
    *dom.shared.ask_timeout.lock().unwrap() = Some(Duration::from_secs(60));

    let start = std::time::Instant::now();
    let mut accepted = 0;
    while accepted < 4096 {
        if dom.debug_op(create_op("flood")) {
            accepted += 1;
        } else {
            break;
        }
    }
    let waited = start.elapsed();
    assert!(accepted >= VM_MAILBOX_BOUND / 2, "容量内照常受理, 实收 {accepted}");
    assert!(waited < Duration::from_millis(200), "满即失败, 不背压等待: {waited:?}");
    assert!(dom.counters().failed_sends >= 1, "投递失败计入观测口");
}
// ---------------- change iterate-handoff-forward-dialog 4.3: 转发编排 ----------------

mod forward_orchestration {
    use super::*;
    use crate::contract::{
        Actor, ActorType, CompleteReq, CreateReq, MissiveType, OpCall, OpError, Status,
    };
    use agent_subsystem::contract::{
        Create, CreateOk, TemplateId, SessionId, SessionInfo, SessionLocation, SessionStatus,
        SessionView,
    };
    use agent_subsystem::inject::{AnswerOutbox, FeedbackSink};
    use agent_subsystem::service::{AgentService, AgentServiceAdapter};
    use agent_subsystem::session::{LaunchOpts, Liveness, SessionFactory, SessionIo};
    use agent_subsystem::vm::SessionsDomain;
    use app_core::contract::agent::{AgentServicePort, SessionsVm};
    use app_core::contract::dialog::DialogVm;
    use app_core::contract::notice::NoticeVm;
    use dialog_subsystem::contract::{Answer, DialogSpec, InputDecision};
    use dialog_subsystem::{DialogDomain, Effect};
    use notice_subsystem::{NoticeDomain, NoticeId, NoticeLevel, NoticeSpec};
    use app_core::serde_json::Value;
    use std::sync::{Arc, Mutex};
    use std::time::Instant;

    fn temp_ws(tag: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!(
            "missive-vm-fwd-{tag}-{}-{}",
            std::process::id(),
            crate::store::now_ms()
        ));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    /// 装内存库的服务 actor（同 `service_with_store`，独立副本供转发组用）。
    fn service() -> ActorRef<MissiveService> {
        let pair = mailbox::bounded::<MissiveService>(crate::service::SERVICE_MAILBOX_BOUND);
        let prepared = PreparedActor::new(pair);
        let me = prepared.actor_ref().clone();
        let mut svc = MissiveService::new().with_self_ref(me.clone());
        svc.install_store(Box::new(SqliteStore::open_in_memory().expect("memory db")));
        let _join = prepared.spawn(svc);
        me
    }

    async fn op_call(
        svc: &ActorRef<MissiveService>,
        op: ParsedRequest,
    ) -> Result<crate::contract::MissiveSnapshot, OpError> {
        let (tx, rx) = app_core::tokio::sync::oneshot::channel();
        svc.tell(OpCall { op, reply: tx })
            .try_send()
            .expect("op tell");
        app_core::tokio::time::timeout(Duration::from_secs(5), rx)
            .await
            .expect("回执在截止内")
            .expect("回执通道在")
    }

    async fn create_typed(
        svc: &ActorRef<MissiveService>,
        missive_type: MissiveType,
        project: Option<&str>,
    ) -> i64 {
        let req = CreateReq {
            title: "交接：转发".into(),
            content: "# 任务\n正文".into(),
            missive_type,
            from_session: Some(app_core::vocab::composite_id(
                std::path::Path::new("/proj"),
                "proj/pi-1",
            )),
            to_session: None,
            from: Actor {
                kind: ActorType::Agent,
                id: app_core::vocab::composite_id(
                    std::path::Path::new("/proj"),
                    "proj/pi-1",
                ),
            },
            to: Actor {
                kind: ActorType::User,
                id: "operator".into(),
            },
            solution: None,
            project: project.map(str::to_string),
            prev: None,
        };
        let deadline = Instant::now() + Duration::from_secs(5);
        loop {
            match op_call(svc, ParsedRequest::Create(req.clone())).await {
                Ok(snap) => return snap.missives.last().expect("new 可见").id,
                Err(OpError::NoWorkspace) if Instant::now() < deadline => {
                    app_core::tokio::time::sleep(Duration::from_millis(20)).await;
                }
                Err(OpError::Store(reason))
                    if reason.contains("workspace changed") && Instant::now() < deadline =>
                {
                    app_core::tokio::time::sleep(Duration::from_millis(20)).await;
                }
                Err(e) => panic!("create rejected: {e}"),
            }
        }
    }

    async fn create_handoff(svc: &ActorRef<MissiveService>, project: &str) -> i64 {
        create_typed(
            svc,
            MissiveType::HandoffToImplement,
            Some(project),
        )
        .await
    }

    async fn create_common(svc: &ActorRef<MissiveService>, project: Option<&str>) -> i64 {
        create_typed(svc, MissiveType::Common, project).await
    }

    async fn all_missives(svc: &ActorRef<MissiveService>) -> Vec<crate::contract::MissiveInfo> {
        let snap = svc.ask(crate::contract::GetState).await.expect("ask");
        let mut all = snap.missives;
        all.extend(snap.finished);
        all
    }

    async fn handoff_of(
        svc: &ActorRef<MissiveService>,
        id: i64,
    ) -> crate::contract::MissiveInfo {
        all_missives(svc)
            .await
            .into_iter()
            .find(|m| m.id == id)
            .expect("交接在")
    }

    struct RecordingSink(Mutex<Vec<Value>>);

    impl RecordingSink {
        fn handle() -> Arc<Self> {
            Arc::new(RecordingSink(Mutex::new(Vec::new())))
        }
        fn payloads(&self) -> Vec<Value> {
            self.0.lock().expect("sink").clone()
        }
    }

    impl FeedbackSink for RecordingSink {
        fn deliver(&self, payload: Value) -> Result<(), String> {
            self.0.lock().expect("sink").push(payload);
            Ok(())
        }
    }

    struct StubSession;

    impl SessionIo for StubSession {
        fn liveness(&self) -> Liveness {
            Liveness {
                process_alive: true,
                saw_event: true,
                closed: false,
            }
        }
        fn shutdown(&mut self) {}
        fn idle(&self) -> Option<bool> {
            Some(true)
        }
        fn busy(&self) -> bool {
            false
        }
        fn as_any(&self) -> &dyn std::any::Any {
            self
        }
    }

    /// 起带桩会话工厂的 agent 服务（可在指定 root 建会话）。
    fn spawn_agent() -> ActorRef<AgentService> {
        let factory: SessionFactory = Arc::new(|_name, _opts: LaunchOpts| {
            Ok(Box::new(StubSession) as Box<dyn SessionIo>)
        });
        agent_subsystem::service::spawn_service_with(
            &app_core::tokio::runtime::Handle::current(),
            || {},
            factory,
            None,
            None,
        )
        .expect("spawn agent")
    }

    async fn create_session(agent: &ActorRef<AgentService>, root: &str) -> SessionId {
        let CreateOk(id) = agent
            .ask(Create {
                root: PathBuf::from(root),
                template_id: TemplateId::DEFAULT,
                location: SessionLocation::from_working_dir(PathBuf::from(root)),
            })
            .await
            .expect("create ask");
        id
    }

    async fn push_target_projection(sessions: &SessionsDomain, root: &str, name: &str) {
        assert!(
            sessions.push_projection(SessionView {
                sessions: Arc::from(vec![SessionInfo {
                    id: SessionId(1),
                    name: name.to_string(),
                    display_name: None,
                    location: SessionLocation::from_working_dir(PathBuf::from(root)),
                    status: SessionStatus::Running,
                    busy: false,
                }]),
                active: None,
            }),
            "投影投递必达"
        );
        assert!(
            wait_until(|| sessions.snapshot().sessions_view.is_some(), 5).await,
            "投影落地"
        );
    }

    async fn wait_dialog_open(dialog: &DialogDomain) -> (dialog_subsystem::DialogId, DialogSpec) {
        let deadline = Instant::now() + Duration::from_secs(5);
        loop {
            for e in dialog.take_effects() {
                if let Effect::Open { id, spec } = e {
                    return (id, spec);
                }
            }
            assert!(Instant::now() < deadline, "开框效果未达");
            app_core::tokio::time::sleep(Duration::from_millis(5)).await;
        }
    }

    /// 等 notice 提示条上屏效果（change `migrate-notice-to-notice-subsystem`
    /// 4.2：转发提示条走 notice 域，`Effect::Show` 携带级别）。
    async fn wait_notice_show(notice: &NoticeDomain) -> (NoticeId, NoticeSpec) {
        let deadline = Instant::now() + Duration::from_secs(5);
        loop {
            for e in notice.take_effects() {
                if let notice_subsystem::Effect::Show { id, spec } = e {
                    return (id, spec);
                }
            }
            assert!(Instant::now() < deadline, "提示条效果未达");
            app_core::tokio::time::sleep(Duration::from_millis(5)).await;
        }
    }

    struct Rig {
        dir: PathBuf,
        svc: ActorRef<MissiveService>,
        dialog: DialogDomain,
        notice: NoticeDomain,
        dom: MissiveDomain,
    }

    async fn rig(
        tag: &str,
        agent: Option<ActorRef<AgentService>>,
        sessions: Option<SessionsDomain>,
        outbox: Option<AnswerOutbox>,
    ) -> Rig {
        let dir = temp_ws(tag);
        let svc = service();
        let dialog = DialogDomain::spawn(&app_core::tokio::runtime::Handle::current());
        let notice = NoticeDomain::spawn(&app_core::tokio::runtime::Handle::current());
        let outbox = outbox.unwrap_or_default();
        let dom = MissiveDomain::spawn_with_deps(
            Some(svc.clone()),
            MissiveVmDeps {
                agent: agent.map(|a| {
                    Arc::new(AgentServiceAdapter(a)) as Arc<dyn AgentServicePort>
                }),
                sessions: sessions.map(|s| Arc::new(s) as Arc<dyn SessionsVm>),
                outbox: Some(outbox.clone()),
                dialog: Some(Arc::new(dialog.clone()) as Arc<dyn DialogVm>),
                notice: Some(Arc::new(notice.clone()) as Arc<dyn NoticeVm>),
            },
        );
        assert!(dom.bind_workspace(dir.clone()), "绑定工作区命令受理");
        assert!(
            wait_until(|| dom.view().is_some(), 5).await,
            "绑定后 VM 视图镜像就绪"
        );
        let _ = &outbox;
        Rig {
            dir,
            svc,
            dialog,
            notice,
            dom,
        }
    }

    async fn wait_view_has(dom: &MissiveDomain, id: i64) {
        assert!(
            wait_until(
                || dom
                    .view()
                    .is_some_and(|v| v.missives.iter().any(|m| m.id == id)),
                5
            )
            .await,
            "VM 镜像应收到的书信"
        );
    }

    fn composite_proj(name: &str) -> String {
        app_core::vocab::composite_id(std::path::Path::new("/proj"), name)
    }

    /// 无有效会话 → Info 级 notice 提示条（无反馈），missive 保持 new。
    /// change `migrate-notice-to-notice-subsystem` 4.2：改查 notice 域。
    #[app_core::tokio::test(crate = "app_core::tokio", flavor = "multi_thread", worker_threads = 2)]
    async fn forward_without_idle_sessions_opens_info_notice() {
        let agent = spawn_agent();
        let sessions = SessionsDomain::spawn(None);
        let rig = rig("info", Some(agent), Some(sessions), None).await;
        let id = create_handoff(&rig.svc, "project:///proj").await;
        wait_view_has(&rig.dom, id).await;

        assert!(rig.dom.begin_forward(id), "触发受理");
        let (_nid, spec) = wait_notice_show(&rig.notice).await;
        assert_eq!(spec.level, NoticeLevel::Info, "无会话 → Info 提示条");
        assert!(
            spec.message.contains("空闲会话"),
            "文案点明无会话: {}",
            spec.message
        );
        assert_eq!(handoff_of(&rig.svc, id).await.status, Status::New);
        let _ = std::fs::remove_dir_all(&rig.dir);
    }

    /// common 未记录 project → 仍列出全部 project 的 idle 会话（dialog），
    /// 不弹 project 缺失提示；handoff 未记录 project → 依旧 Info 拒绝。
    #[app_core::tokio::test(crate = "app_core::tokio", flavor = "multi_thread", worker_threads = 2)]
    async fn common_forward_without_project_lists_all_idle_agents() {
        let agent = spawn_agent();
        let _a = create_session(&agent, "/proj").await;
        let _b = create_session(&agent, "/other").await;
        let sessions = SessionsDomain::spawn(None);
        let rig = rig("common-noproj", Some(agent), Some(sessions), None).await;
        let id = create_common(&rig.svc, None).await;
        wait_view_has(&rig.dom, id).await;

        assert!(rig.dom.begin_forward(id), "触发受理");
        let (_dlg, spec) = wait_dialog_open(&rig.dialog).await;
        match spec {
            DialogSpec::Select { options, .. } => {
                let labels: Vec<&str> = options.iter().map(|o| o.label.as_str()).collect();
                assert_eq!(labels.len(), 2, "全部 idle 跨 project 列出: {labels:?}");
                assert!(
                    labels.iter().all(|l| !l.contains(" — ")),
                    "无 project 不扩展标签: {labels:?}"
                );
                assert!(
                    options.iter().any(|o| o.id.contains("/proj")),
                    "列出 /proj 会话: {labels:?}"
                );
                assert!(
                    options.iter().any(|o| o.id.contains("/other")),
                    "列出 /other 会话: {labels:?}"
                );
            }
            other => panic!("应弹单选 dialog: {other:?}"),
        }
        let _ = std::fs::remove_dir_all(&rig.dir);
    }

    /// common 记录了 project A → idle 候选跨 project 列出，同 project 稳定
    /// 排前且保持原名，他 project 排后且标签追加项目路径；确认他 project
    /// 目标 → 注入并记录（收件人改写、PhaseDone）。
    #[app_core::tokio::test(crate = "app_core::tokio", flavor = "multi_thread", worker_threads = 2)]
    async fn common_forward_extends_and_orders_other_project_agents() {
        let agent = spawn_agent();
        // 创建先后：other1, proj1, other2, proj2 → 组内原序断言可区分
        let _o1 = create_session(&agent, "/other").await;
        let _p1 = create_session(&agent, "/proj").await;
        let _o2 = create_session(&agent, "/other").await;
        let _p2 = create_session(&agent, "/proj").await;
        let sessions = SessionsDomain::spawn(None);
        // 他 project 目标可投递：投影 + 注入通道
        push_target_projection(&sessions, "/other", "other/pi-1").await;
        let outbox = AnswerOutbox::new();
        let sink = RecordingSink::handle();
        outbox.register(
            app_core::vocab::composite_id(std::path::Path::new("/other"), "other/pi-1"),
            sink.clone(),
        );
        let rig = rig("common-order", Some(agent), Some(sessions), Some(outbox)).await;
        let id = create_common(&rig.svc, Some("project:///proj")).await;
        wait_view_has(&rig.dom, id).await;

        assert!(rig.dom.begin_forward(id), "触发受理");
        let (dlg, spec) = wait_dialog_open(&rig.dialog).await;
        match spec {
            DialogSpec::Select { options, .. } => {
                let labels: Vec<&str> = options.iter().map(|o| o.label.as_str()).collect();
                assert_eq!(
                    labels,
                    vec![
                        "proj/pi-1".to_string(),
                        "proj/pi-2".to_string(),
                        "other/pi-1 — /other".to_string(),
                        "other/pi-2 — /other".to_string(),
                    ],
                    "同 project 稳定排前且保持原名，他 project 排后且追加项目路径"
                );
            }
            other => panic!("应弹单选 dialog: {other:?}"),
        }

        // 确认他 project 目标：注入 + 记录到该目标
        let target = app_core::vocab::composite_id(std::path::Path::new("/other"), "other/pi-1");
        assert!(rig.dialog.answer(
            dlg,
            Answer::Select {
                decision: InputDecision::Confirm,
                id: Some(target.clone()),
            }
        ));
        assert!(
            wait_until(|| sink.payloads().len() == 1, 5).await,
            "跨 project 注入应发生"
        );
        assert_eq!(
            sink.payloads()[0],
            crate::forward::handoff_payload(id, "# 任务\n正文"),
            "载荷逐字"
        );
        let deadline = Instant::now() + Duration::from_secs(5);
        loop {
            let h = handoff_of(&rig.svc, id).await;
            if h.status == Status::PhaseDone && h.to.id == target {
                break;
            }
            assert!(Instant::now() < deadline, "记录应收敛: {h:?}");
            app_core::tokio::time::sleep(Duration::from_millis(10)).await;
        }
        let _ = std::fs::remove_dir_all(&rig.dir);
    }

    /// common 空列表 → project 中性 Info 提示条（不提「该项目下」）。
    #[app_core::tokio::test(crate = "app_core::tokio", flavor = "multi_thread", worker_threads = 2)]
    async fn common_forward_without_idle_sessions_opens_neutral_info_notice() {
        let agent = spawn_agent();
        let sessions = SessionsDomain::spawn(None);
        let rig = rig("common-empty", Some(agent), Some(sessions), None).await;
        let id = create_common(&rig.svc, Some("project:///proj")).await;
        wait_view_has(&rig.dom, id).await;

        assert!(rig.dom.begin_forward(id), "触发受理");
        let (_nid, spec) = wait_notice_show(&rig.notice).await;
        assert_eq!(spec.level, NoticeLevel::Info, "无会话 → Info 提示条");
        assert!(
            spec.message.contains("空闲会话") && !spec.message.contains("该项目"),
            "文案 project 中性: {}",
            spec.message
        );
        assert_eq!(handoff_of(&rig.svc, id).await.status, Status::New);
        let _ = std::fs::remove_dir_all(&rig.dir);
    }

    /// handoff 未记录 project → 仍弹 Info 拒绝提示条（行为不变）。
    #[app_core::tokio::test(crate = "app_core::tokio", flavor = "multi_thread", worker_threads = 2)]
    async fn handoff_forward_without_project_still_opens_info_notice() {
        let agent = spawn_agent();
        let _s = create_session(&agent, "/proj").await;
        let sessions = SessionsDomain::spawn(None);
        let rig = rig("handoff-noproj", Some(agent), Some(sessions), None).await;
        let id = create_typed(&rig.svc, MissiveType::HandoffToImplement, None).await;
        wait_view_has(&rig.dom, id).await;

        assert!(rig.dom.begin_forward(id), "触发受理");
        let (_nid, spec) = wait_notice_show(&rig.notice).await;
        assert_eq!(spec.level, NoticeLevel::Info, "handoff 缺 project → Info 提示条");
        assert!(
            spec.message.contains("project"),
            "文案仍指未记录 project: {}",
            spec.message
        );
        assert_eq!(handoff_of(&rig.svc, id).await.status, Status::New);
        let _ = std::fs::remove_dir_all(&rig.dir);
    }

    /// 查询失败（agent 缺位/不可达）→ Error 级 notice 提示条。
    /// change `migrate-notice-to-notice-subsystem` 4.2：改查 notice 域。
    #[app_core::tokio::test(crate = "app_core::tokio", flavor = "multi_thread", worker_threads = 2)]
    async fn forward_query_failure_opens_error_notice() {
        let rig = rig("err", None, None, None).await;
        let id = create_handoff(&rig.svc, "project:///proj").await;
        wait_view_has(&rig.dom, id).await;

        assert!(rig.dom.begin_forward(id));
        let (_nid, spec) = wait_notice_show(&rig.notice).await;
        assert_eq!(spec.level, NoticeLevel::Error, "查询失败 → Error 提示条");
        assert_eq!(handoff_of(&rig.svc, id).await.status, Status::New);
        let _ = std::fs::remove_dir_all(&rig.dir);
    }

    /// spec delta「Repeated activation leaves a prior notice on screen」：
    /// notice 域无 per-missive 簿记 —— 再次激活**不撤走**先前提示条（无
    /// `Close` 效果），新提示条与先前的并列存在。
    #[app_core::tokio::test(crate = "app_core::tokio", flavor = "multi_thread", worker_threads = 2)]
    async fn repeated_forward_activation_leaves_prior_notice_on_screen() {
        let agent = spawn_agent();
        let sessions = SessionsDomain::spawn(None);
        let rig = rig("stack", Some(agent), Some(sessions), None).await;
        let id = create_handoff(&rig.svc, "project:///proj").await;
        wait_view_has(&rig.dom, id).await;

        // 第一次激活 → Info 提示条（取走 = 模拟泵已上屏）
        assert!(rig.dom.begin_forward(id), "首次触发受理");
        let (first, spec1) = wait_notice_show(&rig.notice).await;
        assert_eq!(spec1.level, NoticeLevel::Info);

        // 第二次激活（先前提示条仍在屏）→ 新提示条；先前的不得被撤走
        assert!(rig.dom.begin_forward(id), "再次触发受理");
        let deadline = Instant::now() + Duration::from_secs(5);
        let second = loop {
            let mut got_close_for_first = false;
            let mut found = None;
            for e in rig.notice.take_effects() {
                match e {
                    notice_subsystem::Effect::Show { id: nid, spec: _ } if nid != first => {
                        found = Some(nid);
                    }
                    notice_subsystem::Effect::Close { id: nid } if nid == first => {
                        got_close_for_first = true;
                    }
                    _ => {}
                }
            }
            assert!(
                !got_close_for_first,
                "先前提示条不得被后续激活撤走 (spec delta)"
            );
            if let Some(nid) = found {
                break nid;
            }
            assert!(Instant::now() < deadline, "第二条提示条未达");
            app_core::tokio::time::sleep(Duration::from_millis(5)).await;
        };
        assert_ne!(second, first, "两条提示条并列（各自独立 id）");
        let _ = std::fs::remove_dir_all(&rig.dir);
    }

    /// 有有效会话 → 单选 dialog（选项 = 显示名 + 隐藏复合身份）；确认 →
    /// 注入并记录（to 目标、PhaseDone）。
    #[app_core::tokio::test(crate = "app_core::tokio", flavor = "multi_thread", worker_threads = 2)]
    async fn forward_select_confirm_delivers_and_records() {
        let agent = spawn_agent();
        let _s1 = create_session(&agent, "/proj").await;
        let _s2 = create_session(&agent, "/proj").await;
        let _other = create_session(&agent, "/other").await;
        let sessions = SessionsDomain::spawn(None);
        push_target_projection(&sessions, "/proj", "proj/pi-1").await;
        let outbox = AnswerOutbox::new();
        let sink = RecordingSink::handle();
        outbox.register(composite_proj("proj/pi-1"), sink.clone());
        let rig = rig("confirm", Some(agent), Some(sessions), Some(outbox)).await;
        let id = create_handoff(&rig.svc, "project:///proj").await;
        wait_view_has(&rig.dom, id).await;

        assert!(rig.dom.begin_forward(id));
        let (dlg, spec) = wait_dialog_open(&rig.dialog).await;
        match spec {
            DialogSpec::Select { options, .. } => {
                let labels: Vec<&str> = options.iter().map(|o| o.label.as_str()).collect();
                let ids: Vec<&str> = options.iter().map(|o| o.id.as_str()).collect();
                assert_eq!(labels.len(), 2, "只列本项目 idle 会话: {labels:?}");
                assert!(labels.contains(&"proj/pi-1") && labels.contains(&"proj/pi-2"));
                assert!(ids.contains(&composite_proj("proj/pi-1").as_str()));
                assert!(!ids.iter().any(|i| i.contains("/other")), "他 project 不列");
            }
            other => panic!("应弹单选 dialog: {other:?}"),
        }

        assert!(rig.dialog.answer(
            dlg,
            Answer::Select {
                decision: InputDecision::Confirm,
                id: Some(composite_proj("proj/pi-1")),
            }
        ));
        assert!(
            wait_until(
                || sink.payloads().len() == 1 && {
                    // 记录由服务快照体现，下方再读
                    true
                },
                5
            )
            .await,
            "注入应发生"
        );
        assert_eq!(
            sink.payloads()[0],
            crate::forward::handoff_payload(id, "# 任务\n正文"),
            "载荷逐字"
        );
        let deadline = Instant::now() + Duration::from_secs(5);
        loop {
            let h = handoff_of(&rig.svc, id).await;
            if h.status == Status::PhaseDone && h.to.id == composite_proj("proj/pi-1") {
                break;
            }
            assert!(Instant::now() < deadline, "记录应收敛: {h:?}");
            app_core::tokio::time::sleep(Duration::from_millis(10)).await;
        }
        let _ = std::fs::remove_dir_all(&rig.dir);
    }

    /// 取消（{Cancel, None}，同超时默认反馈）→ 零动作。
    #[app_core::tokio::test(crate = "app_core::tokio", flavor = "multi_thread", worker_threads = 2)]
    async fn forward_select_cancel_changes_nothing() {
        let agent = spawn_agent();
        let _s1 = create_session(&agent, "/proj").await;
        let sessions = SessionsDomain::spawn(None);
        push_target_projection(&sessions, "/proj", "proj/pi-1").await;
        let outbox = AnswerOutbox::new();
        let sink = RecordingSink::handle();
        outbox.register(composite_proj("proj/pi-1"), sink.clone());
        let rig = rig("cancel", Some(agent), Some(sessions), Some(outbox)).await;
        let id = create_handoff(&rig.svc, "project:///proj").await;
        wait_view_has(&rig.dom, id).await;

        rig.dom.begin_forward(id);
        let (dlg, _spec) = wait_dialog_open(&rig.dialog).await;
        assert!(rig.dialog.answer(
            dlg,
            Answer::Select {
                decision: InputDecision::Cancel,
                id: None,
            }
        ));
        app_core::tokio::time::sleep(Duration::from_millis(150)).await;
        assert!(sink.payloads().is_empty(), "取消不注入");
        let h = handoff_of(&rig.svc, id).await;
        assert_eq!(h.status, Status::New, "取消不改状态");
        assert_eq!(h.to.id, "operator", "取消不改收件人");
        let _ = std::fs::remove_dir_all(&rig.dir);
    }

    /// 确认后 missive 已非 new → 零动作（不注入、不改收件人）。
    #[app_core::tokio::test(crate = "app_core::tokio", flavor = "multi_thread", worker_threads = 2)]
    async fn forward_confirm_when_missive_not_new_changes_nothing() {
        let agent = spawn_agent();
        let _s1 = create_session(&agent, "/proj").await;
        let sessions = SessionsDomain::spawn(None);
        push_target_projection(&sessions, "/proj", "proj/pi-1").await;
        let outbox = AnswerOutbox::new();
        let sink = RecordingSink::handle();
        outbox.register(composite_proj("proj/pi-1"), sink.clone());
        let rig = rig("notnew", Some(agent), Some(sessions), Some(outbox)).await;
        let id = create_handoff(&rig.svc, "project:///proj").await;
        wait_view_has(&rig.dom, id).await;

        rig.dom.begin_forward(id);
        let (dlg, _spec) = wait_dialog_open(&rig.dialog).await;
        // 确认前把书信完成（离开 new）
        op_call(
            &rig.svc,
            ParsedRequest::Complete(CompleteReq { id }),
        )
        .await
        .expect("complete");
        let before = handoff_of(&rig.svc, id).await;
        assert_eq!(before.status, Status::PhaseDone);

        assert!(rig.dialog.answer(
            dlg,
            Answer::Select {
                decision: InputDecision::Confirm,
                id: Some(composite_proj("proj/pi-1")),
            }
        ));
        app_core::tokio::time::sleep(Duration::from_millis(200)).await;
        assert!(sink.payloads().is_empty(), "非 new 不注入");
        let after = handoff_of(&rig.svc, id).await;
        assert_eq!(after.to, before.to, "收件人不变");
        assert_eq!(after.status, Status::PhaseDone, "状态不变");
        let _ = std::fs::remove_dir_all(&rig.dir);
    }

    /// 陈旧回执（id 对不上任何在途弹框）→ 丢弃，零动作。
    #[app_core::tokio::test(crate = "app_core::tokio", flavor = "multi_thread", worker_threads = 2)]
    async fn forward_stale_receipt_is_dropped() {
        let agent = spawn_agent();
        let _s1 = create_session(&agent, "/proj").await;
        let sessions = SessionsDomain::spawn(None);
        push_target_projection(&sessions, "/proj", "proj/pi-1").await;
        let outbox = AnswerOutbox::new();
        let sink = RecordingSink::handle();
        outbox.register(composite_proj("proj/pi-1"), sink.clone());
        let rig = rig("stale", Some(agent), Some(sessions), Some(outbox)).await;
        let id = create_handoff(&rig.svc, "project:///proj").await;
        wait_view_has(&rig.dom, id).await;

        rig.dom.begin_forward(id);
        let (dlg, _spec) = wait_dialog_open(&rig.dialog).await;
        // 先人工关闭在途弹框（DialogVM 出队），再发迟到确认回执
        rig.dialog.cancel(dlg);
        let stale = dialog_subsystem::DialogId(dlg.0 + 1000);
        assert!(rig.dialog.answer(
            stale,
            Answer::Select {
                decision: InputDecision::Confirm,
                id: Some(composite_proj("proj/pi-1")),
            }
        ));
        app_core::tokio::time::sleep(Duration::from_millis(150)).await;
        assert!(sink.payloads().is_empty(), "陈旧回执不触发转发");
        assert_eq!(handoff_of(&rig.svc, id).await.status, Status::New);
        let _ = std::fs::remove_dir_all(&rig.dir);
    }
}

/// change add-common-missive 2.3（spec: Completing a new common row moves it
/// to PhaseDone）：面板 `完成` 入口经域提交 complete 操作 → 真实快照推进为
/// PhaseDone 并离开活跃面进历史面（无本地乐观变更）。
#[app_core::tokio::test(crate = "app_core::tokio", flavor = "multi_thread", worker_threads = 2)]
async fn complete_command_moves_new_common_missive_to_phase_done() {
    use crate::contract::{MissiveType, Status};
    let dir = temp_ws("complete");
    let dom = bridged_domain();
    assert!(dom.bind_workspace(dir.clone()), "绑定受理");
    assert!(wait_until(|| dom.view().is_some(), 5).await, "绑定推送落位");

    assert!(dom.debug_op(create_op("待完成")), "创建操作受理");
    assert!(
        wait_until(
            || dom.view().is_some_and(|v| v.missives.len() == 1),
            5
        )
        .await,
        "新 common 书信落镜像"
    );
    let id = dom.view().expect("view").missives[0].id;
    assert_eq!(
        dom.view().expect("view").missives[0].missive_type,
        MissiveType::Common
    );

    assert!(dom.complete(id), "完成命令受理");
    assert!(
        wait_until(
            || dom.view().is_some_and(|v| v
                .finished
                .iter()
                .any(|m| m.id == id && m.status == Status::PhaseDone)),
            5
        )
        .await,
        "完成 → 历史面 PhaseDone"
    );
    let view = dom.view().expect("view");
    assert!(view.missives.is_empty(), "离开活跃面");
    let _ = std::fs::remove_dir_all(&dir);
}
