//! 会话注入通道（change `iterate-handoff-forward-dialog` D3 迁自 bin
//! `src/vm/answer.rs`）：转发/回答共用的 prompt 注入面。
//!
//! **为何在 agent-subsystem**：注入通道类型包 `pi_shell_rs::rpc::CommandSender`
//! （pi-shell-rs 已是本 crate 依赖），且送入 `missive-subsystem` 收口转发编排
//! 时只需一份共享实例（bin 创建 → 会话工厂登记 sink、MissiveVM 读取注入）。

use pi_shell_rs::rpc::{CommandSender, ResponsePolicy};
use app_core::serde_json::Value;
use std::time::Duration;

pub use app_core::contract::answers::{AnswerOutbox, FeedbackSink};

/// 注入超时（对齐 missive `VM_ASK_TIMEOUT` 口径；`followUp` 排队语义下
/// 超时 = transport 故障，不是"对方忙"）。仅生产装配面消费。
#[cfg_attr(test, allow(dead_code))] // spawn_pi_session 是 cfg(not(test))
pub const DELIVER_TIMEOUT: Duration = Duration::from_secs(15);

/// 生产通道：pi RPC prompt 注入（`followUp` = 忙排队、闲开新轮）。
/// 仅生产装配面（工厂登记）消费 —— 测试构建无 spawn_pi_session。
#[cfg_attr(test, allow(dead_code))]
pub struct CommanderSink(CommandSender);

#[cfg_attr(test, allow(dead_code))]
impl CommanderSink {
    pub fn new(commander: CommandSender) -> Self {
        Self(commander)
    }
}

impl FeedbackSink for CommanderSink {
    fn deliver(&self, payload: Value) -> Result<(), String> {
        self.0
            .send_command(payload, DELIVER_TIMEOUT, ResponsePolicy::RequireSuccess)
            .map(|_| ())
            .map_err(|e| format!("注入失败: {e}"))
    }
}

