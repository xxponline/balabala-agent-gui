//! workspace 子系统装配声明（阶段 B：`Subsystem::declare`）。
//!
//! 参与者分层：actor（内部 typed 句柄）→ service 端口适配器 / VM
//! （VM 依赖内部 actor + `SessionLifecyclePort` + `SessionsVm`：经后者
//! 以命名 trait `AgentEvents` 注册会话投影订阅，取代宿主硬编码 Watch）。

use std::sync::Arc;

use app_core::contract::agent::{
    AgentEvents, SESSION_LIFECYCLE_KEY, SESSIONS_VM_KEY, SessionView, TemplatesSnapshot,
};
use app_core::contract::lifecycle::CRASH_REPORTER_KEY;
use app_core::contract::workspace::{
    WORKSPACE_SERVICE_KEY, WORKSPACE_SKILLS_KEY, WORKSPACE_VM_KEY, WorkspaceServicePort,
    WorkspaceSkillsPort, WorkspaceVm,
};
use app_core::kameo::actor::ActorRef;
use app_core::skeleton::{InitCtx, InitError, PortKey, Subsystem};

use crate::service::{WorkspaceService, WorkspaceServiceAdapter, WorkspaceSkillsAdapter};
use crate::vm::WorkspaceDomain;

/// 内部端口键：`WorkspaceService` actor 句柄。
pub const WORKSPACE_ACTOR_KEY: PortKey<ActorRef<WorkspaceService>> =
    PortKey::new("workspace.service.actor");

pub struct WorkspaceActorSubsystem;

impl Subsystem for WorkspaceActorSubsystem {
    fn id(&self) -> &'static str {
        "workspace.actor"
    }

    fn declare(&self, ctx: &InitCtx<'_>) -> Result<(), InitError> {
        let rt = ctx.runtime();
        ctx.require(CRASH_REPORTER_KEY);
        ctx.provide_with(
            WORKSPACE_ACTOR_KEY,
            move |deps| -> Result<Arc<ActorRef<WorkspaceService>>, InitError> {
                let crash = deps.get(CRASH_REPORTER_KEY)?;
                // 登记名沿用历史 "solution"（ServiceRegistry 快照键）。
                let actor =
                    crate::service::spawn_service(&rt, move || crash.service_crashed("solution"))
                        .map_err(|e| InitError::new(format!("直起 solution: {e}")))?;
                Ok(Arc::new(actor))
            },
        );
        Ok(())
    }
}

pub struct WorkspaceServiceSubsystem;

impl Subsystem for WorkspaceServiceSubsystem {
    fn id(&self) -> &'static str {
        "workspace.service"
    }

    fn declare(&self, ctx: &InitCtx<'_>) -> Result<(), InitError> {
        ctx.require(WORKSPACE_ACTOR_KEY);
        ctx.provide_with(
            WORKSPACE_SERVICE_KEY,
            |deps| -> Result<Arc<dyn WorkspaceServicePort>, InitError> {
                let actor = (*deps.get(WORKSPACE_ACTOR_KEY)?).clone();
                Ok(Arc::new(WorkspaceServiceAdapter(actor)) as Arc<dyn WorkspaceServicePort>)
            },
        );
        Ok(())
    }
}

/// 会话投影订阅适配：`AgentEvents::on_sessions` → `WorkspaceDomain::sessions`。
struct WorkspaceSessionEvents(WorkspaceDomain);

impl AgentEvents for WorkspaceSessionEvents {
    fn on_sessions(&self, view: SessionView) {
        let _ = self.0.sessions(view);
    }
    fn on_templates(&self, _snapshot: TemplatesSnapshot) {}
}

/// `WorkspaceSkillsPort` 参与者（change add-workspace-skills-injection D2）：
/// workspace 域回答"哪些 skill 目录应注入 agent 会话"。
pub struct WorkspaceSkillsSubsystem;

impl Subsystem for WorkspaceSkillsSubsystem {
    fn id(&self) -> &'static str {
        "workspace.skills"
    }

    fn declare(&self, ctx: &InitCtx<'_>) -> Result<(), InitError> {
        ctx.require(WORKSPACE_ACTOR_KEY);
        ctx.provide_with(
            WORKSPACE_SKILLS_KEY,
            |deps| -> Result<Arc<dyn WorkspaceSkillsPort>, InitError> {
                let actor = (*deps.get(WORKSPACE_ACTOR_KEY)?).clone();
                Ok(Arc::new(WorkspaceSkillsAdapter(actor)) as Arc<dyn WorkspaceSkillsPort>)
            },
        );
        Ok(())
    }
}

pub struct WorkspaceVmSubsystem;

impl Subsystem for WorkspaceVmSubsystem {
    fn id(&self) -> &'static str {
        "workspace.vm"
    }

    fn declare(&self, ctx: &InitCtx<'_>) -> Result<(), InitError> {
        ctx.require(WORKSPACE_ACTOR_KEY);
        ctx.require(SESSION_LIFECYCLE_KEY);
        ctx.require(SESSIONS_VM_KEY);
        ctx.provide_with(
            WORKSPACE_VM_KEY,
            |deps| -> Result<Arc<dyn WorkspaceVm>, InitError> {
                let actor = (*deps.get(WORKSPACE_ACTOR_KEY)?).clone();
                let lifecycle = deps.get(SESSION_LIFECYCLE_KEY)?;
                let sessions = deps.get(SESSIONS_VM_KEY)?;
                let dom = WorkspaceDomain::spawn(Some(actor), Some(lifecycle));
                if !sessions.watch(Arc::new(WorkspaceSessionEvents(dom.clone()))) {
                    app_core::log::warn!("workspace: AgentEvents 会话投影订阅注册失败");
                }
                Ok(Arc::new(dom) as Arc<dyn WorkspaceVm>)
            },
        );
        Ok(())
    }
}

pub fn subsystems() -> Vec<Box<dyn Subsystem>> {
    vec![
        Box::new(WorkspaceActorSubsystem),
        Box::new(WorkspaceServiceSubsystem),
        Box::new(WorkspaceSkillsSubsystem),
        Box::new(WorkspaceVmSubsystem),
    ]
}
