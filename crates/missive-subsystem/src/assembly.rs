//! missive 子系统装配声明（阶段 B：`Subsystem::declare`）。
//!
//! 参与者分层：
//! - `missive.actor`：spawn `MissiveService`（requires CrashReporter；
//!   provides 内部 typed actor 句柄 `MISSIVE_ACTOR_KEY`）；
//! - `missive.service`：`MissiveServiceAdapter` → core `MissiveServicePort`；
//! - `missive.vm`：`MissiveDomain`（requires agent.service / sessions.vm /
//!   answer.outbox / dialog.vm / notice.vm）→ core `MissiveVm`。

use std::sync::Arc;

use app_core::contract::agent::{AGENT_SERVICE_KEY, SESSIONS_VM_KEY};
use app_core::contract::answers::ANSWER_OUTBOX_KEY;
use app_core::contract::detail::{DETAIL_VM_KEY, DetailVm};
use app_core::contract::dialog::DIALOG_VM_KEY;
use app_core::contract::lifecycle::CRASH_REPORTER_KEY;
use app_core::contract::missive::{
    MISSIVE_SERVICE_KEY, MISSIVE_VM_KEY, MissiveServicePort, MissiveVm,
};
use app_core::contract::notice::NOTICE_VM_KEY;
use app_core::contract::tabs::TABS_KEY;
use app_core::kameo::actor::ActorRef;
use app_core::skeleton::{InitCtx, InitError, PanelDecl, PortKey, Subsystem};
use app_core::vocab::{PanelKind, Slot};

use crate::service::{MissiveService, MissiveServiceAdapter};
use crate::vm::{MissiveDomain, MissiveVmDeps};

/// 内部端口键：`MissiveService` actor 句柄。
pub const MISSIVE_ACTOR_KEY: PortKey<ActorRef<MissiveService>> =
    PortKey::new("missive.service.actor");

pub struct MissiveActorSubsystem;

impl Subsystem for MissiveActorSubsystem {
    fn id(&self) -> &'static str {
        "missive.actor"
    }

    fn declare(&self, ctx: &InitCtx<'_>) -> Result<(), InitError> {
        let rt = ctx.runtime();
        ctx.require(CRASH_REPORTER_KEY);
        ctx.provide_with(
            MISSIVE_ACTOR_KEY,
            move |deps| -> Result<Arc<ActorRef<MissiveService>>, InitError> {
                let crash = deps.get(CRASH_REPORTER_KEY)?;
                let actor =
                    crate::service::spawn_service(&rt, move || crash.service_crashed("missive"))
                        .map_err(|e| InitError::new(format!("直起 missive: {e}")))?;
                Ok(Arc::new(actor))
            },
        );
        Ok(())
    }
}

pub struct MissiveServiceSubsystem;

impl Subsystem for MissiveServiceSubsystem {
    fn id(&self) -> &'static str {
        "missive.service"
    }

    fn declare(&self, ctx: &InitCtx<'_>) -> Result<(), InitError> {
        ctx.require(MISSIVE_ACTOR_KEY);
        ctx.provide_with(
            MISSIVE_SERVICE_KEY,
            |deps| -> Result<Arc<dyn MissiveServicePort>, InitError> {
                let actor = (*deps.get(MISSIVE_ACTOR_KEY)?).clone();
                Ok(Arc::new(MissiveServiceAdapter(actor)) as Arc<dyn MissiveServicePort>)
            },
        );
        Ok(())
    }
}

pub struct MissiveVmSubsystem;

impl Subsystem for MissiveVmSubsystem {
    fn id(&self) -> &'static str {
        "missive.vm"
    }

    fn declare(&self, ctx: &InitCtx<'_>) -> Result<(), InitError> {
        ctx.require(MISSIVE_ACTOR_KEY);
        ctx.require(AGENT_SERVICE_KEY);
        ctx.require(SESSIONS_VM_KEY);
        ctx.require(ANSWER_OUTBOX_KEY);
        ctx.require(DIALOG_VM_KEY);
        ctx.require(NOTICE_VM_KEY);
        ctx.provide_with(
            MISSIVE_VM_KEY,
            |deps| -> Result<Arc<dyn MissiveVm>, InitError> {
                let actor = (*deps.get(MISSIVE_ACTOR_KEY)?).clone();
                let agent = deps.get(AGENT_SERVICE_KEY)?;
                let sessions = deps.get(SESSIONS_VM_KEY)?;
                let outbox = (*deps.get(ANSWER_OUTBOX_KEY)?).clone();
                let dialog = deps.get(DIALOG_VM_KEY)?;
                let notice = deps.get(NOTICE_VM_KEY)?;
                let dom = MissiveDomain::spawn_with_deps(
                    Some(actor),
                    MissiveVmDeps {
                        agent: Some(agent),
                        sessions: Some(sessions),
                        outbox: Some(outbox),
                        dialog: Some(dialog),
                        notice: Some(notice),
                    },
                );
                Ok(Arc::new(dom) as Arc<dyn MissiveVm>)
            },
        );
        Ok(())
    }
}

pub fn subsystems() -> Vec<Box<dyn Subsystem>> {
    vec![
        Box::new(MissiveActorSubsystem),
        Box::new(MissiveServiceSubsystem),
        Box::new(MissiveVmSubsystem),
        Box::new(MissivePanelSubsystem),
    ]
}

/// Missives 面板工厂（启动期预建族）。
struct MissivesFactory {
    vm: Arc<dyn app_core::contract::missive::MissiveVm>,
    detail: Arc<dyn DetailVm>,
    tabs: Arc<dyn app_core::contract::tabs::TabsPort>,
}

impl gpui::panel::PanelFactory for MissivesFactory {
    fn decl(&self) -> PanelDecl {
        PanelDecl::new(PanelKind::Missives, Slot::Right, false)
    }

    fn build(&self, ctx: &mut gpui::panel::PanelBuildCtx) -> Option<gpui::panel::BuiltPanel> {
        use gpui::gpui_kit::AppContext;
        let vm = self.vm.clone();
        let detail = self.detail.clone();
        let tabs = self.tabs.clone();
        let ui = ctx.ui.clone();
        let entity = ctx
            .cx
            .new(|cx| crate::panel::MissivesPanel::new(vm, detail, tabs, ui, cx));
        Some(gpui::panel::BuiltPanel::of(entity))
    }
}

/// Missives 面板族参与者。
pub struct MissivePanelSubsystem;

impl Subsystem for MissivePanelSubsystem {
    fn id(&self) -> &'static str {
        "missive.panel"
    }

    fn declare(&self, ctx: &InitCtx<'_>) -> Result<(), InitError> {
        ctx.require(MISSIVE_VM_KEY);
        ctx.require(DETAIL_VM_KEY);
        ctx.require(TABS_KEY);
        ctx.declare_panel::<dyn gpui::panel::PanelFactory>(
            PanelDecl::new(PanelKind::Missives, Slot::Right, false),
            |deps| {
                let vm = deps.get(MISSIVE_VM_KEY)?;
                let detail = deps.get(DETAIL_VM_KEY)?;
                let tabs = deps.get(TABS_KEY)?;
                let factory: Arc<dyn gpui::panel::PanelFactory> =
                    Arc::new(MissivesFactory { vm, detail, tabs });
                Ok(factory)
            },
        );
        Ok(())
    }
}
