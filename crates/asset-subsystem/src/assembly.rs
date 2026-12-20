//! asset 子系统装配声明（阶段 B：`Subsystem::declare`）。
//!
//! 参与者分层：
//! - `asset.actor`：spawn `AssetService` actor（内部 typed 句柄端口
//!   `ASSET_ACTOR_KEY`，供同 crate 的 VM/适配器消费，不进 core 契约面）；
//! - `asset.service`：`AssetServiceAdapter` → core `AssetServicePort`；
//! - `asset.vm`：`AssetDomain`（消费内部 actor 句柄）→ core `AssetVm`。

use std::sync::Arc;

use app_core::contract::asset::{AssetServicePort, AssetVm, ASSET_SERVICE_KEY, ASSET_VM_KEY};
use app_core::contract::lifecycle::CRASH_REPORTER_KEY;
use app_core::kameo::actor::ActorRef;
use app_core::skeleton::{InitCtx, InitError, PortKey, Subsystem};

use crate::service::{AssetService, AssetServiceAdapter};
use crate::vm::AssetDomain;

/// 内部端口键：`AssetService` actor 句柄（仅本 crate 装配参与者使用）。
pub const ASSET_ACTOR_KEY: PortKey<ActorRef<AssetService>> =
    PortKey::new("asset.service.actor");

/// asset 服务 actor 参与者。
pub struct AssetActorSubsystem;

impl Subsystem for AssetActorSubsystem {
    fn id(&self) -> &'static str {
        "asset.actor"
    }

    fn declare(&self, ctx: &InitCtx<'_>) -> Result<(), InitError> {
        let rt = ctx.runtime();
        ctx.require(CRASH_REPORTER_KEY);
        ctx.provide_with(ASSET_ACTOR_KEY, move |deps| -> Result<Arc<ActorRef<AssetService>>, InitError> {
            let crash = deps.get(CRASH_REPORTER_KEY)?;
            let actor = crate::service::spawn_service(&rt, move || crash.service_crashed("asset"))
                .map_err(|e| InitError::new(format!("直起 asset: {e}")))?;
            Ok(Arc::new(actor))
        });
        Ok(())
    }
}

/// asset 服务端口参与者（core trait 适配）。
pub struct AssetServiceSubsystem;

impl Subsystem for AssetServiceSubsystem {
    fn id(&self) -> &'static str {
        "asset.service"
    }

    fn declare(&self, ctx: &InitCtx<'_>) -> Result<(), InitError> {
        ctx.require(ASSET_ACTOR_KEY);
        ctx.provide_with(ASSET_SERVICE_KEY, |deps| -> Result<Arc<dyn AssetServicePort>, InitError> {
            let actor = (*deps.get(ASSET_ACTOR_KEY)?).clone();
            Ok(Arc::new(AssetServiceAdapter(actor)) as Arc<dyn AssetServicePort>)
        });
        Ok(())
    }
}

/// asset VM 参与者。
pub struct AssetVmSubsystem;

impl Subsystem for AssetVmSubsystem {
    fn id(&self) -> &'static str {
        "asset.vm"
    }

    fn declare(&self, ctx: &InitCtx<'_>) -> Result<(), InitError> {
        ctx.require(ASSET_ACTOR_KEY);
        ctx.provide_with(ASSET_VM_KEY, |deps| -> Result<Arc<dyn AssetVm>, InitError> {
            let actor = (*deps.get(ASSET_ACTOR_KEY)?).clone();
            let dom = AssetDomain::spawn(Some(actor));
            Ok(Arc::new(dom) as Arc<dyn AssetVm>)
        });
        Ok(())
    }
}

/// 本 crate 的装配参与者列表（actor → service/vm 依赖由拓扑序保证）。
pub fn subsystems() -> Vec<Box<dyn Subsystem>> {
    vec![
        Box::new(AssetActorSubsystem),
        Box::new(AssetServiceSubsystem),
        Box::new(AssetVmSubsystem),
    ]
}
