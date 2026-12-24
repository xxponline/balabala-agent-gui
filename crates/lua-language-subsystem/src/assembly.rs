//! lua 子系统装配声明（阶段 B：`Subsystem::declare`）。

use std::sync::Arc;

use app_core::contract::lifecycle::CRASH_REPORTER_KEY;
use app_core::contract::lua::{LUA_SERVICE_KEY, LUA_VM_KEY, LuaServicePort, LuaVm};
use app_core::kameo::actor::ActorRef;
use app_core::skeleton::{InitCtx, InitError, PortKey, Subsystem};

use crate::service::{LuaIndexService, LuaServiceAdapter};
use crate::vm::LuaDomain;

/// 内部端口键：`LuaIndexService` actor 句柄。
pub const LUA_ACTOR_KEY: PortKey<ActorRef<LuaIndexService>> = PortKey::new("lua.service.actor");

pub struct LuaActorSubsystem;

impl Subsystem for LuaActorSubsystem {
    fn id(&self) -> &'static str {
        "lua.actor"
    }

    fn declare(&self, ctx: &InitCtx<'_>) -> Result<(), InitError> {
        let rt = ctx.runtime();
        ctx.require(CRASH_REPORTER_KEY);
        ctx.provide_with(
            LUA_ACTOR_KEY,
            move |deps| -> Result<Arc<ActorRef<LuaIndexService>>, InitError> {
                let crash = deps.get(CRASH_REPORTER_KEY)?;
                let actor =
                    crate::service::spawn_service(&rt, move || crash.service_crashed("lua"))
                        .map_err(|e| InitError::new(format!("直起 lua: {e}")))?;
                Ok(Arc::new(actor))
            },
        );
        Ok(())
    }
}

pub struct LuaServiceSubsystem;

impl Subsystem for LuaServiceSubsystem {
    fn id(&self) -> &'static str {
        "lua.service"
    }

    fn declare(&self, ctx: &InitCtx<'_>) -> Result<(), InitError> {
        ctx.require(LUA_ACTOR_KEY);
        ctx.provide_with(
            LUA_SERVICE_KEY,
            |deps| -> Result<Arc<dyn LuaServicePort>, InitError> {
                let actor = (*deps.get(LUA_ACTOR_KEY)?).clone();
                Ok(Arc::new(LuaServiceAdapter(actor)) as Arc<dyn LuaServicePort>)
            },
        );
        Ok(())
    }
}

pub struct LuaVmSubsystem;

impl Subsystem for LuaVmSubsystem {
    fn id(&self) -> &'static str {
        "lua.vm"
    }

    fn declare(&self, ctx: &InitCtx<'_>) -> Result<(), InitError> {
        ctx.require(LUA_ACTOR_KEY);
        ctx.provide_with(LUA_VM_KEY, |deps| -> Result<Arc<dyn LuaVm>, InitError> {
            let actor = (*deps.get(LUA_ACTOR_KEY)?).clone();
            let dom = LuaDomain::spawn(Some(actor));
            Ok(Arc::new(dom) as Arc<dyn LuaVm>)
        });
        Ok(())
    }
}

pub fn subsystems() -> Vec<Box<dyn Subsystem>> {
    vec![
        Box::new(LuaActorSubsystem),
        Box::new(LuaServiceSubsystem),
        Box::new(LuaVmSubsystem),
    ]
}
