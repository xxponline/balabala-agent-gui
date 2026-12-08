//! `SinkRef` 不透明柄 (task 4.5, design D2): `components`/`sinks` 两表在
//! shell 持有它、drop 它, 但**摸不到 kameo 类型** —— sink actor 起停封进
//! 模型区转口, 主 crate 的 Cargo 面不再出现 kameo。
//!
//! change agent-sessions-kameo-migration 3.2: `ViewModelRoot::submit_control`
//! / `spawn_and_attach`（envelope ask + corr 台账）随三本台账退役 ——
//! attach 经 `SessionsDomain::attach` typed 命令, 载荷取 [`SinkRef::actor_ref`]。

use agent_service::contract::SessionId;

/// 会话身份 actor 的强引用柄 (S2: 表内存柄, 掉表即 drop, actor 自停)。
/// 字段 pub(crate): 只有本 crate 能取用底层 actor 发信封。
#[derive(Clone)]
pub struct SinkRef {
    pub(crate) actor: kameo::actor::ActorRef<agent_service::pairing::TerminalSink>,
}

impl std::fmt::Debug for SinkRef {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("SinkRef")
    }
}

impl SinkRef {
    /// 起一个 sink actor (原 `agent_service::pairing::spawn_sink` 直连点)。
    pub fn spawn(session_id: SessionId) -> Self {
        Self {
            actor: agent_service::pairing::spawn_sink(session_id),
        }
    }
}

impl SinkRef {
    /// 取底层 actor 引用（attach 命令的载荷；调用方**不点名类型** ——
    /// kameo 类型仍止步本 crate 的类型面，主 crate 只经推断透传）。
    pub fn actor_ref(&self) -> kameo::actor::ActorRef<agent_service::pairing::TerminalSink> {
        self.actor.clone()
    }
}
