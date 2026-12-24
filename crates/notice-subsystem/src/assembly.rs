//! notice 子系统装配声明（阶段 B：`Subsystem::declare`）。

use std::sync::Arc;

use app_core::contract::notice::{NOTICE_VM_KEY, NoticeVm};
use app_core::skeleton::{InitCtx, InitError, Subsystem};

/// notice 域装配参与者。
pub struct NoticeSubsystem;

impl Subsystem for NoticeSubsystem {
    fn id(&self) -> &'static str {
        "notice"
    }

    fn declare(&self, ctx: &InitCtx<'_>) -> Result<(), InitError> {
        let rt = ctx.runtime();
        ctx.provide_with(
            NOTICE_VM_KEY,
            move |_deps| -> Result<Arc<dyn NoticeVm>, InitError> {
                let dom = crate::vm::NoticeDomain::spawn(&rt);
                Ok(Arc::new(dom) as Arc<dyn NoticeVm>)
            },
        );
        Ok(())
    }
}

/// 本 crate 的装配参与者列表。
pub fn subsystems() -> Vec<Box<dyn Subsystem>> {
    vec![Box::new(NoticeSubsystem)]
}
