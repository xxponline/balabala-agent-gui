//! `SinkRef` 不透明柄 (task 4.5, design D2): `components`/`sinks` 两表在
//! shell 持有它、drop 它, 但**摸不到 kameo 类型** —— sink actor 起停封进
//! 模型区转口, 主 crate 的 Cargo 面不再出现 kameo。

use agent_service::contract::{AttachReq, SessionId, KIND_ATTACH};
use service_manager::{Corr, Payload, Route, RouteError};

use crate::{CtrlOp, SessionsVM};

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

impl crate::ViewModelRoot {
    /// 控制面 ask 提交 (自 `ServiceLayer::submit_control` 下沉, task 4.5:
    /// attach 的载荷构造需要 SinkRef, 台账配对归 root)。
    ///
    /// **`sessions` 由调用方传入** (design D29): 域状态已迁出根、住在
    /// 实体壳里 —— 生产传 `Entity<SessionsVM>` 里的 vm, 测试传
    /// `Domains::sessions`。台账 `pending_ops`/`pending_attach` 是域状态,
    /// 发信封 (`listener`) 才是 transport 事实, 两者在此汇合。
    /// 语义逐字: 先取 attach id → submit → pending_ops 入账 →
    /// pending_attach 反查表登记。
    pub fn submit_control(
        &mut self,
        sessions: &mut SessionsVM,
        route: Route,
        op: CtrlOp,
        kind: &'static str,
        payload: Payload,
        label: &'static str,
    ) -> Result<Corr, RouteError> {
        let attach_id = if matches!(op, CtrlOp::Attach) {
            payload.downcast::<AttachReq>().map(|r| r.id)
        } else {
            None
        };
        let corr = self.listener.submit(route, kind, payload)?;
        sessions.pending_ops.insert(corr, (op, label));
        if let Some(id) = attach_id {
            sessions.pending_attach.insert(corr, id);
        }
        Ok(corr)
    }

    /// 对齐臂① 的转口: 起 sink + 提交 Attach ask, 返回柄与 corr
    /// (壳把柄入 `sinks` 表, corr 台账已在内)。`sessions` 同上由调用方传。
    pub fn spawn_and_attach(
        &mut self,
        sessions: &mut SessionsVM,
        id: SessionId,
    ) -> Result<(SinkRef, Corr), RouteError> {
        let sink = SinkRef::spawn(id);
        let payload = Payload::new(AttachReq {
            id,
            sink: sink.actor.clone(),
        });
        let corr = self.submit_control(
            sessions,
            Route::Service("agent".into()),
            CtrlOp::Attach,
            KIND_ATTACH,
            payload,
            "连接会话",
        )?;
        Ok((sink, corr))
    }
}
