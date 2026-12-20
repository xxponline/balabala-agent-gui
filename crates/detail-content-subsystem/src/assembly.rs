//! detail-content 子系统装配声明（阶段 B：`Subsystem::declare`）。
//!
//! `detail.vm` 参与者 requires `file.service` / `missive.service` /
//! `answer.delivery`，`provide_with` 内构造 `DetailDomain`（开签口
//! `QueueOpener` 由宿主在装配前创建并捕获——宿主保留同一份排水泵句柄）。

use std::sync::Arc;

use app_core::contract::answers::{AnswerDeliveryPort, ANSWER_DELIVERY_KEY};
use app_core::contract::detail::{DetailVm, DETAIL_VM_KEY};
use app_core::contract::file::FILE_SERVICE_KEY;
use app_core::contract::missive::MISSIVE_SERVICE_KEY;
use app_core::skeleton::{InitCtx, InitError, Subsystem};

use crate::vm::{DetailDomain, QueueOpener};

/// detail VM 装配参与者（携带宿主创建的开签队列口）。
pub struct DetailVmSubsystem {
    opener: Arc<QueueOpener>,
}

impl DetailVmSubsystem {
    pub fn new(opener: Arc<QueueOpener>) -> Self {
        Self { opener }
    }
}

impl Subsystem for DetailVmSubsystem {
    fn id(&self) -> &'static str {
        "detail.vm"
    }

    fn declare(&self, ctx: &InitCtx<'_>) -> Result<(), InitError> {
        ctx.require(FILE_SERVICE_KEY);
        ctx.require(MISSIVE_SERVICE_KEY);
        ctx.require(ANSWER_DELIVERY_KEY);
        let opener = self.opener.clone();
        ctx.provide_with(DETAIL_VM_KEY, move |deps| -> Result<Arc<dyn DetailVm>, InitError> {
            let file = deps.get(FILE_SERVICE_KEY)?;
            let missive = deps.get(MISSIVE_SERVICE_KEY)?;
            let answer = deps.get(ANSWER_DELIVERY_KEY)?;
            let dom = DetailDomain::spawn(Some(file), Some(missive), opener.clone(), answer);
            Ok(Arc::new(dom) as Arc<dyn DetailVm>)
        });
        Ok(())
    }
}

/// 本 crate 的装配参与者列表（宿主传入其创建并保留的 `QueueOpener`）。
pub fn subsystems(opener: Arc<QueueOpener>) -> Vec<Box<dyn Subsystem>> {
    vec![Box::new(DetailVmSubsystem::new(opener))]
}
