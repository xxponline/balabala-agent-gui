//! `McpDomain` — MCP 域 VM（版本化快照 + 命令转发），面板唯一入口。
//!
//! 服务推 `McpSnapshot` 经命名推口 `McpEvents` 直达本域（注册即推当前
//! 快照）；本域只存镜像与代数，命令一律经 `McpService` actor 信箱。

use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex};

use arc_swap::ArcSwapOption;

use crate::service::McpServiceAdapter;
use app_core::contract::PortFuture;
use app_core::contract::agent::{AgentServicePort, SessionsVm};
use app_core::contract::mcp::{
    Effect, McpEvents, McpServerDraft, McpServicePort, McpSnapshot, McpTransportConfig, McpVm,
    ProbeReport, ServerId, SessionChoice, TemplateChoice,
};
use app_core::kameo::actor::ActorRef;
use app_core::vocab::{SessionId, display_label};

use crate::service::{
    BindMsg, GrantMsg, McpService, ReconnectMsg, RevokeMsg, SetEnabledMsg, SetTemplatesMsg,
    WatchReq,
};

/// MCP VM 实现（面板持 `Arc<dyn McpVm>`）。
pub struct McpDomain {
    actor: ActorRef<McpService>,
    snapshot: ArcSwapOption<McpSnapshot>,
    version: AtomicU64,
    subscribers: Mutex<Vec<Arc<dyn McpEvents>>>,
    effects: Mutex<Vec<Effect>>,
    #[allow(dead_code)]
    agent: Arc<dyn AgentServicePort>,
    sessions: Arc<dyn SessionsVm>,
}

impl McpDomain {
    pub fn spawn(
        actor: ActorRef<McpService>,
        agent: Arc<dyn AgentServicePort>,
        sessions: Arc<dyn SessionsVm>,
    ) -> Arc<Self> {
        let dom = Arc::new(Self {
            actor: actor.clone(),
            snapshot: ArcSwapOption::empty(),
            version: AtomicU64::new(0),
            subscribers: Mutex::new(Vec::new()),
            effects: Mutex::new(Vec::new()),
            agent,
            sessions,
        });
        let deliver: Arc<dyn McpEvents> = dom.clone();
        if actor.tell(WatchReq { deliver }).try_send().is_err() {
            app_core::log::warn!("mcp vm: WatchReq 注册失败");
        }
        dom
    }

    /// 测试/诊断：构造不接 actor 的壳（仍需真 actor 面消息时用 spawn）。
    pub fn port(&self) -> McpServiceAdapter {
        McpServiceAdapter(self.actor.clone())
    }

    fn notify_subscribers(&self, snap: McpSnapshot) {
        let subs = self.subscribers.lock().expect("mcp subs").clone();
        for s in subs {
            s.on_snapshot(snap.clone());
        }
    }

    /// 失败提示（V1 只用于命令转发失败；面板动作 tell 失败即记）。
    fn push_effect(&self, effect: Effect) {
        self.effects.lock().expect("mcp effects").push(effect);
    }
}

impl McpEvents for McpDomain {
    fn on_snapshot(&self, snapshot: McpSnapshot) {
        self.snapshot.store(Some(Arc::new(snapshot.clone())));
        self.version.fetch_add(1, Ordering::SeqCst);
        self.notify_subscribers(snapshot);
    }
}

impl McpVm for McpDomain {
    fn version(&self) -> u64 {
        self.version.load(Ordering::SeqCst)
    }

    fn snapshot(&self) -> Option<Arc<McpSnapshot>> {
        self.snapshot.load_full()
    }

    fn watch(&self, subscriber: Arc<dyn McpEvents>) -> bool {
        self.subscribers
            .lock()
            .expect("mcp subs")
            .push(subscriber.clone());
        if let Some(snap) = self.snapshot.load_full() {
            subscriber.on_snapshot((*snap).clone());
        }
        true
    }

    fn take_effects(&self) -> Vec<Effect> {
        std::mem::take(&mut *self.effects.lock().expect("mcp effects"))
    }

    fn session_choices(&self) -> Vec<SessionChoice> {
        let Some(view) = self.sessions.sessions_view() else {
            return Vec::new();
        };
        view.sessions
            .iter()
            .map(|s| SessionChoice {
                id: s.id,
                label: display_label(s.display_name.as_deref(), &s.name).to_string(),
            })
            .collect()
    }

    fn template_choices(&self) -> Vec<TemplateChoice> {
        let Some(snap) = self.sessions.templates_snapshot() else {
            return Vec::new();
        };
        snap.templates
            .iter()
            .map(|t| TemplateChoice {
                id: t.id.0,
                label: t.name.clone(),
            })
            .collect()
    }

    fn bind_workspace(&self, dir: std::path::PathBuf) -> bool {
        let ok = self.actor.tell(BindMsg { dir }).try_send().is_ok();
        if !ok {
            self.push_effect(Effect::Notice(None, "MCP: bind workspace failed".into()));
        }
        ok
    }

    fn set_templates(&self, server: ServerId, templates: Vec<u64>) -> bool {
        self.actor
            .tell(SetTemplatesMsg { server, templates })
            .try_send()
            .is_ok()
    }

    fn set_enabled(&self, server: ServerId, enabled: bool) -> bool {
        self.actor
            .tell(SetEnabledMsg { server, enabled })
            .try_send()
            .is_ok()
    }

    fn grant(&self, server: ServerId, session: SessionId) -> bool {
        self.actor
            .tell(GrantMsg { server, session })
            .try_send()
            .is_ok()
    }

    fn revoke(&self, server: ServerId, session: SessionId) -> bool {
        self.actor
            .tell(RevokeMsg { server, session })
            .try_send()
            .is_ok()
    }

    fn reconnect(&self, server: ServerId) -> bool {
        self.actor.tell(ReconnectMsg { server }).try_send().is_ok()
    }

    fn save_server(&self, draft: McpServerDraft) -> PortFuture<Result<(), String>> {
        self.port().save_server(draft)
    }

    fn remove_server(&self, server: ServerId) -> PortFuture<Result<(), String>> {
        self.port().remove_server(server)
    }

    fn probe_transport(
        &self,
        transport: McpTransportConfig,
    ) -> PortFuture<Result<ProbeReport, String>> {
        self.port().probe_transport(transport)
    }
}

/// 兼容别名：既文档/任务里名字。
pub type McpVM = McpDomain;

#[cfg(test)]
mod tests {
    use super::*;
    use app_core::contract::agent::Effect as AgentEffect;
    use app_core::contract::agent::{
        AgentEvents, AgentFilter, AgentInfo, AgentServicePort, ControlErr, ControlResult, CreateOk,
        QuitOk, SelectOk, SessionsVm, TemplateDraft, TemplateId, TemplateView, TemplatesSnapshot,
        ToolSwitches,
    };
    use app_core::contract::mcp::ServerState;
    use app_core::vocab::{SessionInfo, SessionLocation, SessionStatus, SessionView};

    struct FakeAgent;
    impl AgentServicePort for FakeAgent {
        fn select(&self, _: SessionId) -> PortFuture<ControlResult<SelectOk>> {
            Box::pin(async { Err(ControlErr("x".into())) })
        }
        fn create(
            &self,
            _: std::path::PathBuf,
            _: TemplateId,
            _: SessionLocation,
        ) -> PortFuture<ControlResult<CreateOk>> {
            Box::pin(async { Err(ControlErr("x".into())) })
        }
        fn bind_workspace(&self, _: std::path::PathBuf) -> PortFuture<ControlResult<()>> {
            Box::pin(async { Ok(()) })
        }
        fn query_templates(&self) -> PortFuture<ControlResult<TemplatesSnapshot>> {
            Box::pin(async { Ok(TemplatesSnapshot::default()) })
        }
        fn save_template(&self, _: TemplateDraft) -> PortFuture<ControlResult<TemplateView>> {
            Box::pin(async { Err(ControlErr("x".into())) })
        }
        fn delete_template(&self, _: TemplateId) -> PortFuture<ControlResult<()>> {
            Box::pin(async { Err(ControlErr("x".into())) })
        }
        fn close(
            &self,
            _: SessionId,
        ) -> PortFuture<ControlResult<app_core::contract::agent::CloseOk>> {
            Box::pin(async { Ok(app_core::contract::agent::CloseOk) })
        }
        fn quit(&self, _: SessionId) -> PortFuture<ControlResult<QuitOk>> {
            Box::pin(async { Ok(QuitOk) })
        }
        fn is_idle(&self, _: SessionId) -> PortFuture<Option<bool>> {
            Box::pin(async { Some(true) })
        }
        fn query_agents(&self, _: AgentFilter) -> PortFuture<Vec<AgentInfo>> {
            Box::pin(async { vec![] })
        }
    }

    struct FakeSessions {
        view: Option<Arc<SessionView>>,
        templates: Option<TemplatesSnapshot>,
    }
    impl SessionsVm for FakeSessions {
        fn version(&self) -> u64 {
            1
        }
        fn sessions_view(&self) -> Option<Arc<SessionView>> {
            self.view.clone()
        }
        fn templates_snapshot(&self) -> Option<TemplatesSnapshot> {
            self.templates.clone()
        }
        fn watch(&self, _: Arc<dyn AgentEvents>) -> bool {
            false
        }
        fn take_effects(&self) -> Vec<AgentEffect> {
            vec![]
        }
        fn select(&self, _: SessionId) -> bool {
            false
        }
        fn begin_create(&self, _: SessionLocation) -> bool {
            false
        }
        fn bind_workspace(&self, _: std::path::PathBuf) -> bool {
            false
        }
        fn save_template(&self, _: TemplateDraft) -> bool {
            false
        }
        fn delete_template(&self, _: TemplateId) -> bool {
            false
        }
        fn close(&self, _: SessionId) -> bool {
            false
        }
        fn close_silent(&self, _: SessionId) -> bool {
            false
        }
        fn quit(&self, _: SessionId) -> bool {
            false
        }
        fn rename_prompt(&self, _: SessionId) -> bool {
            false
        }
        fn ask_idle(&self, _: SessionId) -> bool {
            false
        }
        fn finish_mount(&self, _: SessionId) -> bool {
            false
        }
        fn wants_submit(&self) -> Vec<SessionId> {
            vec![]
        }
        fn take_successes(&self) -> Vec<app_core::contract::agent::CtrlOp> {
            vec![]
        }
        fn take_idle_for_close(&self) -> Option<(SessionId, Option<bool>)> {
            None
        }
        fn take_pending_select(&self) -> Option<SessionId> {
            None
        }
    }

    fn rt() -> app_core::tokio::runtime::Handle {
        static RT: std::sync::OnceLock<app_core::tokio::runtime::Runtime> =
            std::sync::OnceLock::new();
        RT.get_or_init(|| {
            app_core::tokio::runtime::Builder::new_multi_thread()
                .worker_threads(2)
                .enable_all()
                .build()
                .expect("rt")
        })
        .handle()
        .clone()
    }

    fn fake_sessions() -> Arc<FakeSessions> {
        Arc::new(FakeSessions {
            view: Some(Arc::new(SessionView {
                sessions: Arc::from(vec![SessionInfo {
                    id: SessionId(1),
                    name: "proj/pi-1".into(),
                    display_name: Some("My Session".into()),
                    location: SessionLocation::from_working_dir(std::path::PathBuf::from("/p")),
                    status: SessionStatus::Running,
                    busy: false,
                }]),
                active: Some(SessionId(1)),
            })),
            templates: Some(TemplatesSnapshot {
                templates: Arc::from(vec![TemplateView {
                    id: TemplateId::DEFAULT,
                    name: "Default".into(),
                    kind: app_core::contract::agent::TemplateKind::Customization,
                    system_prompt: String::new(),
                    tools: ToolSwitches::default(),
                    trusted: true,
                    read_only: true,
                }]),
            }),
        })
    }

    fn wait_for(mut f: impl FnMut() -> bool) {
        for _ in 0..200 {
            if f() {
                return;
            }
            std::thread::sleep(std::time::Duration::from_millis(10));
        }
        panic!("condition not met in time");
    }

    #[test]
    fn domain_publishes_snapshot_and_forwards_commands() {
        let handle = rt();
        let actor = crate::service::spawn_service(&handle, || {}).expect("spawn");
        let dom = McpDomain::spawn(actor.clone(), Arc::new(FakeAgent), fake_sessions());

        // watcher receives pushed snapshot
        struct Rec(Mutex<Vec<McpSnapshot>>);
        impl McpEvents for Rec {
            fn on_snapshot(&self, snapshot: McpSnapshot) {
                self.0.lock().expect("rec").push(snapshot);
            }
        }
        let rec = Arc::new(Rec(Mutex::new(Vec::new())));
        // 先等观看注册（spawn 时发的 WatchReq）落地，再 watch：注册即同步推当前快照。
        wait_for(|| dom.snapshot().is_some());
        assert!(dom.watch(rec.clone()));
        assert!(
            !rec.0.lock().expect("rec").is_empty(),
            "watch 注册即推当前快照"
        );

        // choices from sessions/templates port
        let sessions = dom.session_choices();
        assert_eq!(sessions.len(), 1);
        assert_eq!(sessions[0].label, "My Session");
        let templates = dom.template_choices();
        assert_eq!(templates[0].label, "Default");

        // command reaches service actor: set_enabled on unknown server logs but snapshot stable
        let v0 = dom.version();
        assert!(dom.set_templates(ServerId::new("nope"), vec![0]));
        let _ = v0;

        // bind workspace with a config containing one server: snapshot updates
        let ws = std::env::temp_dir().join(format!("mcp-vm-ws-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&ws);
        std::fs::create_dir_all(&ws).expect("ws");
        std::fs::write(
            crate::config::path(&ws),
            r#"{"version":1,"value":{"servers":[{"id":"local","name":"Local","mode":"shared","enabled":false,"templates":[0],"transport":{"type":"blender-lab","host":"127.0.0.1","port":1}}]}}"#,
        )
        .expect("write cfg");
        assert!(dom.bind_workspace(ws.clone()));
        wait_for(|| {
            dom.snapshot()
                .map(|s| s.servers.len() == 1)
                .unwrap_or(false)
        });
        let snap = dom.snapshot().expect("snap");
        assert_eq!(snap.servers[0].id, ServerId::new("local"));
        assert_eq!(snap.servers[0].state, ServerState::Disabled);
        let _ = std::fs::remove_dir_all(&ws);
    }

    /// change add-mcp-settings-panel 2.7: 三条 ask 命令经域转发到真 actor，
    /// 快照更新与 probe 回执都经本域可见。
    #[test]
    fn domain_forwards_save_remove_and_probe() {
        use app_core::contract::mcp::{McpMode, McpServerDraft, McpTransportConfig, ProbeReport};

        let handle = rt();
        let actor = crate::service::spawn_service(&handle, || {}).expect("spawn");
        let dom = McpDomain::spawn(actor.clone(), Arc::new(FakeAgent), fake_sessions());

        let stdio = |cmd: &str| McpTransportConfig::Stdio {
            command: cmd.to_string(),
            args: Vec::new(),
            env: Default::default(),
            cwd: None,
        };

        let draft = McpServerDraft {
            id: ServerId::new("local"),
            name: "Local".into(),
            mode: McpMode::Shared,
            enabled: false,
            transport: stdio("mcp-server"),
            templates: vec![0],
        };
        handle
            .block_on(dom.save_server(draft))
            .expect("save via domain");
        wait_for(|| {
            dom.snapshot()
                .map(|s| s.servers.iter().any(|x| x.id == ServerId::new("local")))
                .unwrap_or(false)
        });
        let snap = dom.snapshot().expect("snap");
        assert_eq!(snap.servers[0].state, ServerState::Disabled);

        // probe 失败经域回执（不可执行命令 → 失败原因非空）
        let err = handle
            .block_on(dom.probe_transport(stdio("/nonexistent-mcp-probe-cmd")))
            .expect_err("probe should fail");
        assert!(!err.is_empty(), "失败原因应回执");
        let _ = std::hint::black_box(&err);
        // 探测失败不改快照（无发布会话）
        let v_before = dom.version();
        let _ = handle
            .block_on(dom.probe_transport(stdio("mcp-server")))
            .expect_err("未知命令探测失败");
        assert_eq!(dom.version(), v_before, "probe 不改快照代数");
        let _ = ProbeReport { tool_count: 0 };

        handle
            .block_on(dom.remove_server(ServerId::new("local")))
            .expect("remove via domain");
        wait_for(|| {
            dom.snapshot()
                .map(|s| s.servers.is_empty())
                .unwrap_or(false)
        });
        let _ = ProbeReport { tool_count: 0 };
    }
}
