//! crate 内单测替身（`asset-service::testkit` 同款形态 + 任务驱动）：
//! 出站信封全量捕获；`spawn_task` 交出的 future 排队，由测试显式驱动
//! （服务把存储操作全交给阻塞池，测试需要真的跑一遍再回投）。

use std::any::Any;
use std::sync::{Arc, Mutex};

use service_core::{
    Address, CallFuture, Corr, Envelope, InstanceId, Messaging, Payload, Route, RouteError,
    RuntimeToken, ServiceCtx, TaskFuture,
};

/// 捕获型出站能力：`tell`/`call`/`reply`/`reject` 全部落 `sent`；
/// `spawn_task` 的 future 排队等测试驱动。
pub(crate) struct TestMessaging {
    id: InstanceId,
    sent: Mutex<Vec<Envelope>>,
    tasks: Mutex<Vec<TaskFuture>>,
}

impl TestMessaging {
    pub fn new(id: InstanceId) -> Self {
        Self {
            id,
            sent: Mutex::new(Vec::new()),
            tasks: Mutex::new(Vec::new()),
        }
    }

    /// 取出并移除指定 kind 的信封（自投/事件流水线用），其余留在 sent。
    pub fn take_kinds(&self, kinds: &[&'static str]) -> Vec<Envelope> {
        let mut sent = self.sent.lock().expect("test sent poisoned");
        let mut taken = Vec::new();
        let mut kept = Vec::with_capacity(sent.len());
        for env in sent.drain(..) {
            if kinds.contains(&env.kind) {
                taken.push(env);
            } else {
                kept.push(env);
            }
        }
        *sent = kept;
        taken
    }

    /// 清空已发信封（分段断言用）。
    pub fn clear(&self) {
        self.sent.lock().expect("test sent poisoned").clear();
    }

    /// 驱动当前排队的后台 future（真跑 `spawn_blocking`），返回驱动个数。
    pub fn run_spawned(&self) -> usize {
        let tasks: Vec<TaskFuture> = {
            let mut queue = self.tasks.lock().expect("test tasks poisoned");
            std::mem::take(&mut *queue)
        };
        let count = tasks.len();
        if count == 0 {
            return 0;
        }
        let runtime = tokio::runtime::Builder::new_multi_thread()
            .worker_threads(2)
            .enable_all()
            .build()
            .expect("test runtime");
        runtime.block_on(async move {
            for task in tasks {
                task.await;
            }
        });
        count
    }
}

impl Messaging for TestMessaging {
    fn instance_id(&self) -> InstanceId {
        self.id
    }

    fn self_address(&self) -> Address {
        Address::instance(self.id)
    }

    fn tell(&self, env: Envelope) -> Result<(), RouteError> {
        self.sent.lock().expect("test sent poisoned").push(env);
        Ok(())
    }

    fn call(&self, env: Envelope) -> CallFuture {
        self.sent.lock().expect("test sent poisoned").push(env);
        Box::pin(std::future::ready(Ok(Payload::new(()))))
    }

    fn reply(
        &self,
        req: &Envelope,
        kind: &'static str,
        payload: Payload,
    ) -> Result<(), RouteError> {
        let corr = req.corr.ok_or(RouteError::NoSuchRoute)?;
        self.sent
            .lock()
            .expect("test sent poisoned")
            .push(Envelope {
                to: req.from.route().clone(),
                from: Address::instance(self.id),
                corr: Some(corr),
                kind,
                payload,
            });
        Ok(())
    }

    fn reject(&self, env: &Envelope) -> Result<(), RouteError> {
        self.sent
            .lock()
            .expect("test sent poisoned")
            .push(env.clone());
        Ok(())
    }

    fn spawn_task(&self, fut: TaskFuture) {
        self.tasks.lock().expect("test tasks poisoned").push(fut);
    }
}

/// 空 runtime 载体（测试不真正 spawn 宿主任务 —— future 由测试驱动）。
struct NullRuntime;

impl RuntimeToken for NullRuntime {
    fn handle_ptr(&self) -> *const () {
        std::ptr::null()
    }
}

/// 测试用 `ServiceCtx` + 捕获能力。
pub(crate) fn test_ctx(id: u64) -> (ServiceCtx, Arc<TestMessaging>) {
    let msg = Arc::new(TestMessaging::new(InstanceId(id)));
    let ctx = ServiceCtx {
        instance: InstanceId(id),
        service: "tickets".to_string().into(),
        messaging: msg.clone(),
        runtime_token: Arc::new(NullRuntime),
        log: Default::default(),
    };
    (ctx, msg)
}

/// 构造一条 ask 信封（带 corr；`from` = 远端实例）。
pub(crate) fn ask_env<T: Any + Send + Sync>(kind: &'static str, value: T) -> Envelope {
    Envelope::new(
        Route::Instance(InstanceId(99)),
        Address::instance(InstanceId(99)),
        kind,
        Payload::new(value),
    )
    .with_corr(Corr(1))
}

/// 构造一条 tell 信封（无 corr）。
pub(crate) fn tell_env<T: Any + Send + Sync>(kind: &'static str, value: T) -> Envelope {
    Envelope::new(
        Route::Instance(InstanceId(99)),
        Address::instance(InstanceId(99)),
        kind,
        Payload::new(value),
    )
}
