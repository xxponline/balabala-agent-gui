//! 实例态测试脚手架（change lua-language-service-bus design D8）：仿
//! service-core 的 `TestMessaging`——记录出站信封、不真投递；由此构造
//! `ServiceCtx` 直接驱动 `handle()`，断言回执与推送。

use std::sync::{Arc, Mutex, MutexGuard};

use service_core::{
    Address, CallFuture, Corr, Envelope, InstanceId, Messaging, Payload, Route, RouteError,
    RuntimeToken, ServiceCtx, TaskFuture,
};

/// 记录出站信封的测试出站能力（tell/reply/reject 一律入账）。
pub(crate) struct TestMessaging {
    /// 出站信封（断言原料）。
    sent: Mutex<Vec<Envelope>>,
    id: InstanceId,
}

impl TestMessaging {
    pub(crate) fn new(id: InstanceId) -> Self {
        Self {
            sent: Mutex::new(Vec::new()),
            id,
        }
    }

    /// 全部出站信封（快照）。
    pub(crate) fn sent(&self) -> Vec<Envelope> {
        lock(&self.sent).clone()
    }

    /// 按 kind + corr 找回执（并发推送下不依赖"最后一封"）。
    pub(crate) fn reply_of(&self, kind: &'static str, corr: Corr) -> Envelope {
        self.sent()
            .into_iter()
            .find(|e| e.kind == kind && e.corr == Some(corr))
            .unwrap_or_else(|| panic!("未收到 {kind} 回执 (corr={corr:?})"))
    }
}

/// 毒锁恢复（与 service 面同纪律：worker panic 不瘫痪测试）。
fn lock<T>(m: &Mutex<T>) -> MutexGuard<'_, T> {
    m.lock().unwrap_or_else(|p| p.into_inner())
}

impl Messaging for TestMessaging {
    fn instance_id(&self) -> InstanceId {
        self.id
    }

    fn self_address(&self) -> Address {
        Address::instance(self.id)
    }

    fn tell(&self, env: Envelope) -> Result<(), RouteError> {
        lock(&self.sent).push(env);
        Ok(())
    }

    fn call(&self, env: Envelope) -> CallFuture {
        lock(&self.sent).push(env);
        Box::pin(std::future::ready(Ok(Payload::new(1u8))))
    }

    fn reply(
        &self,
        req: &Envelope,
        kind: &'static str,
        payload: Payload,
    ) -> Result<(), RouteError> {
        let corr = req.corr.ok_or(RouteError::NoSuchRoute)?;
        let env = Envelope {
            to: req.from.route().clone(),
            from: Address::instance(self.id),
            corr: Some(corr),
            kind,
            payload,
        };
        lock(&self.sent).push(env);
        Ok(())
    }

    fn reject(&self, env: &Envelope) -> Result<(), RouteError> {
        lock(&self.sent).push(env.clone());
        Ok(())
    }

    fn spawn_task(&self, _fut: TaskFuture) {
        // 测试出站能力不驱动后台任务
    }
}

/// 测试用运行时句柄载体（空指针即可——本 crate 测试不触 tokio ambient）。
struct NullToken;

impl RuntimeToken for NullToken {
    fn handle_ptr(&self) -> *const () {
        std::ptr::null()
    }
}

/// 构造 `ServiceCtx` + 出站记录（`instance = id`）。
pub(crate) fn test_ctx(id: u64) -> (ServiceCtx, Arc<TestMessaging>) {
    let m = Arc::new(TestMessaging::new(InstanceId(id)));
    let ctx = ServiceCtx {
        instance: m.instance_id(),
        service: "lua".into(),
        messaging: m.clone(),
        runtime_token: Arc::new(NullToken),
        log: Default::default(),
    };
    (ctx, m)
}

/// ask 信封（to = 服务实例，from = 模拟调用方）。
pub(crate) fn ask(
    target: InstanceId,
    from: InstanceId,
    kind: &'static str,
    payload: Payload,
    corr: Corr,
) -> Envelope {
    Envelope::new(Route::Instance(target), Address::instance(from), kind, payload).with_corr(corr)
}

/// tell 信封（无 corr）。
pub(crate) fn tell(
    target: InstanceId,
    from: InstanceId,
    kind: &'static str,
    payload: Payload,
) -> Envelope {
    Envelope::new(Route::Instance(target), Address::instance(from), kind, payload)
}
