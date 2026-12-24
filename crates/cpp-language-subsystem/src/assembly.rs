//! cpp 子系统装配声明（阶段 B：`Subsystem::declare`）。

use std::sync::Arc;

use app_core::contract::cpp::{CPP_SERVICE_KEY, CPP_VM_KEY, CppServicePort, CppVm};
use app_core::contract::lifecycle::CRASH_REPORTER_KEY;
use app_core::kameo::actor::ActorRef;
use app_core::skeleton::{InitCtx, InitError, PortKey, Subsystem};

use crate::service::{CppIndexService, CppServiceAdapter};
use crate::vm::CppDomain;

/// 内部端口键：`CppIndexService` actor 句柄。
pub const CPP_ACTOR_KEY: PortKey<ActorRef<CppIndexService>> = PortKey::new("cpp.service.actor");

pub struct CppActorSubsystem;

impl Subsystem for CppActorSubsystem {
    fn id(&self) -> &'static str {
        "cpp.actor"
    }

    fn declare(&self, ctx: &InitCtx<'_>) -> Result<(), InitError> {
        let rt = ctx.runtime();
        ctx.require(CRASH_REPORTER_KEY);
        ctx.provide_with(
            CPP_ACTOR_KEY,
            move |deps| -> Result<Arc<ActorRef<CppIndexService>>, InitError> {
                let crash = deps.get(CRASH_REPORTER_KEY)?;
                let actor =
                    crate::service::spawn_service(&rt, move || crash.service_crashed("cpp"))
                        .map_err(|e| InitError::new(format!("直起 cpp: {e}")))?;
                Ok(Arc::new(actor))
            },
        );
        Ok(())
    }
}

pub struct CppServiceSubsystem;

impl Subsystem for CppServiceSubsystem {
    fn id(&self) -> &'static str {
        "cpp.service"
    }

    fn declare(&self, ctx: &InitCtx<'_>) -> Result<(), InitError> {
        ctx.require(CPP_ACTOR_KEY);
        ctx.provide_with(
            CPP_SERVICE_KEY,
            |deps| -> Result<Arc<dyn CppServicePort>, InitError> {
                let actor = (*deps.get(CPP_ACTOR_KEY)?).clone();
                Ok(Arc::new(CppServiceAdapter(actor)) as Arc<dyn CppServicePort>)
            },
        );
        Ok(())
    }
}

pub struct CppVmSubsystem;

impl Subsystem for CppVmSubsystem {
    fn id(&self) -> &'static str {
        "cpp.vm"
    }

    fn declare(&self, ctx: &InitCtx<'_>) -> Result<(), InitError> {
        ctx.require(CPP_ACTOR_KEY);
        ctx.provide_with(CPP_VM_KEY, |deps| -> Result<Arc<dyn CppVm>, InitError> {
            let actor = (*deps.get(CPP_ACTOR_KEY)?).clone();
            let dom = CppDomain::spawn(Some(actor));
            Ok(Arc::new(dom) as Arc<dyn CppVm>)
        });
        Ok(())
    }
}

pub fn subsystems() -> Vec<Box<dyn Subsystem>> {
    vec![
        Box::new(CppActorSubsystem),
        Box::new(CppServiceSubsystem),
        Box::new(CppVmSubsystem),
    ]
}
