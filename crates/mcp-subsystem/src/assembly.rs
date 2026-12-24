//! MCP 子系统装配声明（`Subsystem::declare`）。
//!
//! 参与者分层（依赖方向无环）：
//! - `mcp.actor`：spawn `McpService`（requires CrashReporter；provides
//!   内部 `MCP_ACTOR_KEY`）；
//! - `mcp.service`：`McpServiceAdapter` → core `McpServicePort`；
//! - `mcp.vm`：`McpDomain`（requires `MCP_ACTOR_KEY` / `SESSIONS_VM_KEY` /
//!   `AGENT_SERVICE_KEY`）→ core `McpVm`；
//! - `mcp.panel`：右槽 `McpPanel` 工厂（`PanelKind::Mcp`；需 `TABS_KEY`
//!   供空白区右键开 MCP 设置签）。

use std::sync::Arc;

use app_core::contract::agent::{AGENT_SERVICE_KEY, AgentServicePort, SESSIONS_VM_KEY, SessionsVm};
use app_core::contract::host_ui::{HOST_UI_KEY, HostUiPort};
use app_core::contract::lifecycle::CRASH_REPORTER_KEY;
use app_core::contract::mcp::{MCP_SERVICE_KEY, MCP_VM_KEY, McpServicePort, McpVm};
use app_core::contract::tabs::{TABS_KEY, TabsPort};
use app_core::kameo::actor::ActorRef;
use app_core::skeleton::{InitCtx, InitError, PanelDecl, PortKey, Subsystem};
use app_core::vocab::{PanelKind, Slot};

use crate::service::{McpService, McpServiceAdapter};
use crate::vm::McpDomain;

/// 内部端口键：`McpService` actor 句柄。
pub const MCP_ACTOR_KEY: PortKey<ActorRef<McpService>> = PortKey::new("mcp.service.actor");

pub struct McpActorSubsystem;

impl Subsystem for McpActorSubsystem {
    fn id(&self) -> &'static str {
        "mcp.actor"
    }

    fn declare(&self, ctx: &InitCtx<'_>) -> Result<(), InitError> {
        let rt = ctx.runtime();
        ctx.require(CRASH_REPORTER_KEY);
        ctx.provide_with(
            MCP_ACTOR_KEY,
            move |deps| -> Result<Arc<ActorRef<McpService>>, InitError> {
                let crash = deps.get(CRASH_REPORTER_KEY)?;
                let actor =
                    crate::service::spawn_service(&rt, move || crash.service_crashed("mcp"))
                        .map_err(|e| InitError::new(format!("直起 mcp: {e}")))?;
                Ok(Arc::new(actor))
            },
        );
        Ok(())
    }
}

pub struct McpServiceSubsystem;

impl Subsystem for McpServiceSubsystem {
    fn id(&self) -> &'static str {
        "mcp.service"
    }

    fn declare(&self, ctx: &InitCtx<'_>) -> Result<(), InitError> {
        ctx.require(MCP_ACTOR_KEY);
        ctx.provide_with(
            MCP_SERVICE_KEY,
            |deps| -> Result<Arc<dyn McpServicePort>, InitError> {
                let actor = (*deps.get(MCP_ACTOR_KEY)?).clone();
                Ok(Arc::new(McpServiceAdapter(actor)) as Arc<dyn McpServicePort>)
            },
        );
        Ok(())
    }
}

pub struct McpVmSubsystem;

impl Subsystem for McpVmSubsystem {
    fn id(&self) -> &'static str {
        "mcp.vm"
    }

    fn declare(&self, ctx: &InitCtx<'_>) -> Result<(), InitError> {
        ctx.require(MCP_ACTOR_KEY);
        ctx.require(SESSIONS_VM_KEY);
        ctx.require(AGENT_SERVICE_KEY);
        ctx.provide_with(MCP_VM_KEY, |deps| -> Result<Arc<dyn McpVm>, InitError> {
            let actor = (*deps.get(MCP_ACTOR_KEY)?).clone();
            let sessions: Arc<dyn SessionsVm> = deps.get(SESSIONS_VM_KEY)?;
            let agent: Arc<dyn AgentServicePort> = deps.get(AGENT_SERVICE_KEY)?;
            let dom = McpDomain::spawn(actor, agent, sessions);
            Ok(dom as Arc<dyn McpVm>)
        });
        Ok(())
    }
}

/// MCP 面板工厂。
struct McpFactory {
    vm: Arc<dyn McpVm>,
    ui: Arc<dyn HostUiPort>,
    tabs: Arc<dyn TabsPort>,
}

impl gpui::panel::PanelFactory for McpFactory {
    fn decl(&self) -> PanelDecl {
        PanelDecl::new(PanelKind::Mcp, Slot::Right, false)
    }

    fn build(&self, ctx: &mut gpui::panel::PanelBuildCtx) -> Option<gpui::panel::BuiltPanel> {
        use gpui::gpui_kit::AppContext;
        let vm = self.vm.clone();
        let ui = self.ui.clone();
        let tabs = self.tabs.clone();
        let entity = ctx
            .cx
            .new(|cx| crate::view::McpPanel::new(vm, ui, tabs, cx));
        Some(gpui::panel::BuiltPanel::of(entity))
    }
}

pub struct McpPanelSubsystem;

impl Subsystem for McpPanelSubsystem {
    fn id(&self) -> &'static str {
        "mcp.panel"
    }

    fn declare(&self, ctx: &InitCtx<'_>) -> Result<(), InitError> {
        ctx.require(MCP_VM_KEY);
        ctx.require(HOST_UI_KEY);
        ctx.require(TABS_KEY);
        ctx.declare_panel::<dyn gpui::panel::PanelFactory>(
            PanelDecl::new(PanelKind::Mcp, Slot::Right, false),
            |deps| {
                let vm = deps.get(MCP_VM_KEY)?;
                let ui = deps.get(HOST_UI_KEY)?;
                let tabs = deps.get(TABS_KEY)?;
                let factory: Arc<dyn gpui::panel::PanelFactory> =
                    Arc::new(McpFactory { vm, ui, tabs });
                Ok(factory)
            },
        );
        Ok(())
    }
}

pub fn subsystems() -> Vec<Box<dyn Subsystem>> {
    vec![
        Box::new(McpActorSubsystem),
        Box::new(McpServiceSubsystem),
        Box::new(McpVmSubsystem),
        Box::new(McpPanelSubsystem),
    ]
}

#[cfg(test)]
mod tests {
    use super::*;
    use app_core::skeleton::Skeleton;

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

    /// 四个参与者声明齐全；缺依赖时 wire 逐一点名（无环）。
    #[test]
    fn assembly_declares_four_participants_and_missing_deps_are_named() {
        let sk = Skeleton::new(rt());
        for sub in subsystems() {
            sk.declare_subsystem(&*sub).expect("declare 只登记");
        }
        let gaps = match sk.wire() {
            Ok(_) => panic!("缺全部提供方应 wire 失败"),
            Err(gaps) => gaps,
        };
        let named: Vec<(String, String)> = gaps
            .iter()
            .map(|g| (g.subsystem.to_string(), g.key_id.to_string()))
            .collect();
        assert!(named.iter().any(|(s, _)| s == "mcp.actor"), "{named:?}");
        assert!(named.iter().any(|(s, _)| s == "mcp.vm"), "{named:?}");
        assert!(named.iter().any(|(s, _)| s == "mcp.panel"), "{named:?}");
        // mcp.actor 只依赖 crash reporter，不依赖 agent 任何端口（避免依赖成环）。
        assert!(
            !named
                .iter()
                .any(|(s, k)| s == "mcp.actor" && k.starts_with("agent")),
            "mcp.actor 不得 require agent 端口: {named:?}"
        );
        let ids: Vec<&'static str> = subsystems().iter().map(|s| s.id()).collect();
        assert_eq!(ids, vec!["mcp.actor", "mcp.service", "mcp.vm", "mcp.panel"]);
    }
}
