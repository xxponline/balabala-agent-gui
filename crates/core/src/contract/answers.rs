//! 回答 / 转发注入通道（原 `agent-subsystem::inject` 的共享登记件 +
//! `detail-content-subsystem::vm::AnswerPort` 的回答交付口）。
//!
//! - [`FeedbackSink`]：注入一帧 prompt 载荷（生产 = pi RPC，测试 = 桩）；
//! - [`AnswerOutbox`]：`composite → Arc<dyn FeedbackSink>` 共享登记表
//!   （写入 = 会话工厂登记，读取 = missive 转发 / 回答送达）；
//! - [`AnswerDeliveryPort`]：宿主实现的回答交付口（送达 → 记录 → 死路
//!   点名提示条），detail 域消费。

use std::collections::HashMap;
use std::sync::{Arc, RwLock};

use serde_json::Value;

use super::PortFuture;

/// 注入通道：注入一帧 prompt 载荷；`Err` = 注入失败（可重试，零记录）。
pub trait FeedbackSink: Send + Sync + 'static {
    fn deliver(&self, payload: Value) -> Result<(), String>;
}

/// 工厂期登记的回答/转发注入通道表（`composite → FeedbackSink`）。
///
/// 登记点 = 会话创建（工厂 spawn 后 `attach_handles()` 纯读）；读点 =
/// 送达（投影把关之后）。共享一份实例：会话工厂（登记）与 MissiveVM
/// （注入）共持。
#[derive(Clone, Default)]
pub struct AnswerOutbox {
    sinks: Arc<RwLock<HashMap<String, Arc<dyn FeedbackSink>>>>,
}

impl AnswerOutbox {
    pub fn new() -> Self {
        Self::default()
    }

    /// 登记（会话创建时；键 = 复合身份，与 `from.id` 同串）。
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

/// 回答交付口（宿主实现；detail 域只表达语义「回答这封问题」）：
/// 回执 `Ok(())` = 已送达已记录（域随后刷新链）；`Err(原因)` = 未记录
/// （域点名展示）。实现自行调度 —— 域不把等待挂在信箱上。
pub trait AnswerDeliveryPort: Send + Sync + 'static {
    fn submit(&self, id: i64, text: String) -> PortFuture<Result<(), String>>;
}

/// 未接线的惰性回答口（宿主实现落地前的占位；测试缺省同用）：
/// 恒 `Err` —— 不假装送达。
pub fn inert_answer_port() -> Arc<dyn AnswerDeliveryPort> {
    struct Inert;
    impl AnswerDeliveryPort for Inert {
        fn submit(&self, _id: i64, _text: String) -> PortFuture<Result<(), String>> {
            Box::pin(async { Err("回答通道未接线".to_string()) })
        }
    }
    Arc::new(Inert)
}

/// 回答/转发注入通道登记件端口键（共享件 `AnswerOutbox`）。
pub const ANSWER_OUTBOX_KEY: crate::skeleton::PortKey<AnswerOutbox> =
    crate::skeleton::PortKey::new("answer.outbox");
/// 宿主回答交付口端口键。
pub const ANSWER_DELIVERY_KEY: crate::skeleton::PortKey<dyn AnswerDeliveryPort> =
    crate::skeleton::PortKey::new("answer.delivery");
