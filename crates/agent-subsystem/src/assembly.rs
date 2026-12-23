//! agent 子系统装配声明（阶段 B：`Subsystem::declare`）。
//!
//! 参与者分层：
//! - `agent`：spawn `AgentService`（requires dialog.vm / SessionFactory /
//!   CrashReporter；provides 内部 typed actor 句柄 `AGENT_ACTOR_KEY`）；
//! - `agent.service`：`AgentServiceAdapter` → core `AgentServicePort`；
//! - `agent.sessions`：`SessionsDomain` → core `SessionsVm`（并在
//!   `provide_with` 内以命名 trait `AgentEvents` 注册模板/投影订阅）；
//! - `agent.session-lifecycle`：`SessionLifecyclePort` 适配（workspace 清场）。

use std::sync::Arc;

use app_core::contract::agent::{
    AGENT_SERVICE_KEY, AgentEvents, AgentServicePort, FnAgentEvents, SESSION_FACTORY_KEY,
    SESSION_LIFECYCLE_KEY, SESSIONS_VM_KEY, SessionFactoryPort, SessionLifecyclePort, SessionsVm,
};
use app_core::contract::dialog::DIALOG_VM_KEY;
use app_core::contract::lifecycle::CRASH_REPORTER_KEY;
use app_core::contract::mcp::MCP_SERVICE_KEY;
use app_core::contract::workspace::WORKSPACE_SKILLS_KEY;
use app_core::kameo::actor::ActorRef;
use app_core::skeleton::{InitCtx, InitError, PortKey, Subsystem};

use crate::contract::{Watch, WatchTemplates};
use crate::service::{AgentService, AgentServiceAdapter};
use crate::vm::SessionsDomain;

/// 内部端口键：`AgentService` actor 句柄（仅本 crate 装配参与者使用）。
pub const AGENT_ACTOR_KEY: PortKey<ActorRef<AgentService>> = PortKey::new("agent.service.actor");

/// agent 服务 actor 参与者。
pub struct AgentActorSubsystem;

impl Subsystem for AgentActorSubsystem {
    fn id(&self) -> &'static str {
        "agent"
    }

    fn declare(&self, ctx: &InitCtx<'_>) -> Result<(), InitError> {
        let rt = ctx.runtime();
        ctx.require(DIALOG_VM_KEY);
        ctx.require(SESSION_FACTORY_KEY);
        ctx.require(CRASH_REPORTER_KEY);
        // change add-workspace-skills-injection D3：建会话时向 workspace 域
        // 请求工作区级 skill 目录（边 agent → workspace.skills）。
        ctx.require(WORKSPACE_SKILLS_KEY);
        // change add-mcp-subsystem D8：建/关会话接 MCP 端口（租约 + 工具名）。
        ctx.require(MCP_SERVICE_KEY);
        ctx.provide_with(
            AGENT_ACTOR_KEY,
            move |deps| -> Result<Arc<ActorRef<AgentService>>, InitError> {
                let factory: SessionFactoryPort = (*deps.get(SESSION_FACTORY_KEY)?).clone();
                let dialog = deps.get(DIALOG_VM_KEY)?;
                let crash = deps.get(CRASH_REPORTER_KEY)?;
                let skills = deps.get(WORKSPACE_SKILLS_KEY)?;
                let mcp = deps.get(MCP_SERVICE_KEY)?;
                let actor = crate::service::spawn_service_with(
                    &rt,
                    move || crash.service_crashed("agent"),
                    factory,
                    Some(dialog),
                    Some(skills),
                    Some(mcp),
                )
                .map_err(|e| InitError::new(format!("直起 agent: {e}")))?;
                Ok(Arc::new(actor))
            },
        );
        Ok(())
    }
}

/// agent 服务端口参与者（core trait 适配）。
pub struct AgentServiceSubsystem;

impl Subsystem for AgentServiceSubsystem {
    fn id(&self) -> &'static str {
        "agent.service"
    }

    fn declare(&self, ctx: &InitCtx<'_>) -> Result<(), InitError> {
        ctx.require(AGENT_ACTOR_KEY);
        ctx.provide_with(
            AGENT_SERVICE_KEY,
            |deps| -> Result<Arc<dyn AgentServicePort>, InitError> {
                let actor = (*deps.get(AGENT_ACTOR_KEY)?).clone();
                Ok(Arc::new(AgentServiceAdapter(actor)) as Arc<dyn AgentServicePort>)
            },
        );
        Ok(())
    }
}

/// sessions VM 参与者（含模板/投影命名 trait 推口注册）。
pub struct AgentSessionsSubsystem;

impl Subsystem for AgentSessionsSubsystem {
    fn id(&self) -> &'static str {
        "agent.sessions"
    }

    fn declare(&self, ctx: &InitCtx<'_>) -> Result<(), InitError> {
        ctx.require(AGENT_ACTOR_KEY);
        ctx.provide_with(
            SESSIONS_VM_KEY,
            |deps| -> Result<Arc<dyn SessionsVm>, InitError> {
                let actor = (*deps.get(AGENT_ACTOR_KEY)?).clone();
                let dom = SessionsDomain::spawn(Some(actor.clone()));
                // 模板列表推口直订 sessions 域镜像（注册即推当前快照）。
                {
                    let s = dom.clone();
                    let deliver: Arc<dyn AgentEvents> = FnAgentEvents::templates(move |snap| {
                        let _ = s.push_templates(snap);
                    });
                    if actor.tell(WatchTemplates { deliver }).try_send().is_err() {
                        app_core::log::warn!("agent templates: WatchTemplates 注册失败");
                    }
                }
                // 会话投影推口直订 sessions 域自身镜像。
                {
                    let s = dom.clone();
                    let deliver: Arc<dyn AgentEvents> = FnAgentEvents::sessions(move |view| {
                        let _ = s.push_projection(view);
                    });
                    if actor.tell(Watch { deliver }).try_send().is_err() {
                        app_core::log::warn!("agent sessions: Watch 注册失败");
                    }
                }
                Ok(Arc::new(dom) as Arc<dyn SessionsVm>)
            },
        );
        Ok(())
    }
}

/// 会话生命周期端口适配（`SessionLifecyclePort` ← `SessionsVm::close_silent`）。
struct SessionsLifecycleAdapter(Arc<dyn SessionsVm>);

impl SessionLifecyclePort for SessionsLifecycleAdapter {
    fn close_session(&self, id: app_core::vocab::SessionId) {
        let _ = self.0.close_silent(id);
    }
}

/// 会话生命周期端口参与者。
pub struct AgentSessionLifecycleSubsystem;

impl Subsystem for AgentSessionLifecycleSubsystem {
    fn id(&self) -> &'static str {
        "agent.session-lifecycle"
    }

    fn declare(&self, ctx: &InitCtx<'_>) -> Result<(), InitError> {
        ctx.require(SESSIONS_VM_KEY);
        ctx.provide_with(
            SESSION_LIFECYCLE_KEY,
            |deps| -> Result<Arc<dyn SessionLifecyclePort>, InitError> {
                let sessions = deps.get(SESSIONS_VM_KEY)?;
                Ok(Arc::new(SessionsLifecycleAdapter(sessions)) as Arc<dyn SessionLifecyclePort>)
            },
        );
        Ok(())
    }
}

/// 本 crate 的装配参与者列表。
pub fn subsystems() -> Vec<Box<dyn Subsystem>> {
    vec![
        Box::new(AgentActorSubsystem),
        Box::new(AgentServiceSubsystem),
        Box::new(AgentSessionsSubsystem),
        Box::new(AgentSessionLifecycleSubsystem),
    ]
}

#[cfg(test)]
mod tests {
    use super::*;
    use app_core::skeleton::{GapReason, Skeleton};

    fn rt() -> app_core::tokio::runtime::Handle {
        static RT: std::sync::OnceLock<app_core::tokio::runtime::Runtime> =
            std::sync::OnceLock::new();
        RT.get_or_init(|| {
            app_core::tokio::runtime::Builder::new_current_thread()
                .enable_all()
                .build()
                .expect("test rt")
        })
        .handle()
        .clone()
    }

    /// change add-workspace-skills-injection 3.1：agent actor 装配声明了
    /// `WORKSPACE_SKILLS_KEY` 依赖（缺提供方 → wire 报 agent/workspace.skills）。
    #[test]
    fn agent_actor_requires_workspace_skills_port() {
        let sk = Skeleton::new(rt());
        sk.declare_subsystem(&AgentActorSubsystem)
            .expect("declare 只登记不解析");
        let gaps = match sk.wire() {
            Ok(_) => panic!("缺 workspace.skills 提供方应 wire 失败"),
            Err(gaps) => gaps,
        };
        assert!(
            gaps.iter().any(|g| g.subsystem == "agent"
                && g.key_id == "workspace.skills"
                && g.reason == GapReason::MissingProvider),
            "wire 缺口应点名 agent/workspace.skills: {gaps:?}"
        );
    }
}
