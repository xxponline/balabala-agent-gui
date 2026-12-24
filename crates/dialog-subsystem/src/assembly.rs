//! dialog 子系统装配声明（阶段 B：`Subsystem::declare`）。
//!
//! 纯内存域：无 crash 上报、无 IO；`provide_with` 内 spawn kameo actor 并
//! 适配 `core::contract::dialog::DialogVm` 端口。

use std::sync::Arc;

use app_core::contract::dialog::{DIALOG_VM_KEY, DialogVm};
use app_core::skeleton::{InitCtx, InitError, Subsystem};

/// dialog 域装配参与者。
pub struct DialogSubsystem;

impl Subsystem for DialogSubsystem {
    fn id(&self) -> &'static str {
        "dialog"
    }

    fn declare(&self, ctx: &InitCtx<'_>) -> Result<(), InitError> {
        let rt = ctx.runtime();
        ctx.provide_with(
            DIALOG_VM_KEY,
            move |_deps| -> Result<Arc<dyn DialogVm>, InitError> {
                let dom = crate::vm::DialogDomain::spawn(&rt);
                Ok(Arc::new(dom) as Arc<dyn DialogVm>)
            },
        );
        Ok(())
    }
}

/// 本 crate 的装配参与者列表（宿主逐项 `declare_subsystem`）。
pub fn subsystems() -> Vec<Box<dyn Subsystem>> {
    vec![Box::new(DialogSubsystem)]
}
