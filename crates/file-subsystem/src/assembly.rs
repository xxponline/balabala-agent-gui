//! file 子系统装配声明（阶段 B：`Subsystem::declare`）。
//!
//! 叶子服务：无依赖端口（除崩溃上报口）；`provide_with` 内 spawn
//! `FileService` actor 并适配 `core::contract::file::FileServicePort`。

use std::sync::Arc;

use app_core::contract::file::{FILE_SERVICE_KEY, FileServicePort};
use app_core::contract::lifecycle::CRASH_REPORTER_KEY;
use app_core::skeleton::{InitCtx, InitError, Subsystem};

/// file 服务装配参与者。
pub struct FileServiceSubsystem;

impl Subsystem for FileServiceSubsystem {
    fn id(&self) -> &'static str {
        "file.service"
    }

    fn declare(&self, ctx: &InitCtx<'_>) -> Result<(), InitError> {
        let rt = ctx.runtime();
        ctx.require(CRASH_REPORTER_KEY);
        ctx.provide_with(
            FILE_SERVICE_KEY,
            move |deps| -> Result<Arc<dyn FileServicePort>, InitError> {
                let crash = deps.get(CRASH_REPORTER_KEY)?;
                let actor =
                    crate::service::spawn_service(&rt, move || crash.service_crashed("file"))
                        .map_err(|e| InitError::new(format!("直起 file: {e}")))?;
                Ok(Arc::new(crate::service::FileServiceAdapter(actor)) as Arc<dyn FileServicePort>)
            },
        );
        Ok(())
    }
}

/// 本 crate 的装配参与者列表。
pub fn subsystems() -> Vec<Box<dyn Subsystem>> {
    vec![Box::new(FileServiceSubsystem)]
}
