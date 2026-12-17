//! 会话注入通道（change `iterate-handoff-forward-dialog` D3 迁自 bin
//! `src/vm/answer.rs`）：转发/回答共用的 prompt 注入面。
//!
//! **为何在 agent-subsystem**：注入通道类型包 `pi_shell_rs::rpc::CommandSender`
//! （pi-shell-rs 已是本 crate 依赖），且送入 `missive-subsystem` 收口转发编排
//! 时只需一份共享实例（bin 创建 → 会话工厂登记 sink、MissiveVM 读取注入）。

use pi_shell_rs::rpc::{CommandSender, ResponsePolicy};
use serde_json::Value;
use std::collections::HashMap;
use std::sync::{Arc, RwLock};
use std::time::Duration;

/// 注入超时（对齐 missive `VM_ASK_TIMEOUT` 口径；`followUp` 排队语义下
/// 超时 = transport 故障，不是"对方忙"）。仅生产装配面消费。
#[cfg_attr(test, allow(dead_code))] // spawn_pi_session 是 cfg(not(test))
pub const DELIVER_TIMEOUT: Duration = Duration::from_secs(15);

/// 注入通道（生产 = [`CommanderSink`]；测试 = 记录/失败桩）。
pub trait FeedbackSink: Send + Sync + 'static {
    /// 注入一帧 prompt 载荷；`Err` = 注入失败（可重试，零记录）。
    fn deliver(&self, payload: Value) -> Result<(), String>;
}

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

/// 工厂期登记的回答/转发注入通道表（design D6 修订：`composite → FeedbackSink`）。
///
/// 登记点 = 会话创建（工厂 spawn 后 `attach_handles()` 纯读）；读点 =
/// 送达（**投影把关之后** —— 陈旧条目永远轮不到用，见 design Risks）。
/// bin 只创建一份实例：clone 给会话工厂（登记）与 MissiveVM（注入）。
#[derive(Clone, Default)]
pub struct AnswerOutbox {
    sinks: Arc<RwLock<HashMap<String, Arc<dyn FeedbackSink>>>>,
}

impl AnswerOutbox {
    pub fn new() -> Self {
        Self::default()
    }

    /// 登记（会话创建时；键 = D8 复合身份，与 `from.id` 同串）。
    pub fn register(&self, composite: String, sink: Arc<dyn FeedbackSink>) {
        self.sinks
            .write()
            .expect("answer outbox poisoned")
            .insert(composite, sink);
    }

    /// 取注入通道（路由与存活判定之后调用）。
    pub fn get(&self, composite: &str) -> Option<Arc<dyn FeedbackSink>> {
        self.sinks
            .read()
            .expect("answer outbox poisoned")
            .get(composite)
            .cloned()
    }
}
