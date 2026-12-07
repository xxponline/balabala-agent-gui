//! 端到端流程测试（task 4.1–4.4 验证）：Router/ask/超时/fail-fast/mailbox。
//!
//! 全部在 crate 内（可用 `pub(crate)` 测试接线）；测试线程**非 tokio 上下文**
//! ——这正是 executor-agnostic 的验证前提（D9）。

use crate::instance::Participant;
use crate::manager::ServiceManager;
use crate::router::Router;
use service_core::{
    Address, Envelope, InstanceId, Payload, Route, RouteError, ServiceState, StateChange,
    KIND_ROUTE_ERROR, KIND_STATE_CHANGE,
};
use std::time::{Duration, Instant};

/// 轮询等待（后台转发循环在 layer runtime 上跑，测试线程拉式等待）。
fn wait_until(mut cond: impl FnMut() -> bool, timeout: Duration) -> bool {
    let deadline = Instant::now() + timeout;
    loop {
        if cond() {
            return true;
        }
        if Instant::now() >= deadline {
            return false;
        }
        std::thread::sleep(Duration::from_millis(5));
    }
}

fn test_manager() -> ServiceManager {
    let dir = std::env::temp_dir().join(format!(
        "smf-flow-{}-{:04x}",
        std::process::id(),
        (Instant::now().elapsed().as_nanos() ^ 0xabcd) as u16
    ));
    std::fs::create_dir_all(&dir).unwrap();
    ServiceManager::new(&dir).expect("manager")
}

/// 只收件不回复的参与者：(id, rx)。
fn silent_instance(
    mgr: &ServiceManager,
    service: &str,
    state: ServiceState,
    bound: usize,
) -> (InstanceId, tokio::sync::mpsc::Receiver<Envelope>) {
    let id = mgr.allocate_id();
    let (tx, rx) = tokio::sync::mpsc::channel(bound);
    mgr.instances.lock().unwrap().insert(Participant::service_instance(
        id,
        service.into(),
        None,
        state,
        tx,
    ));
    (id, rx)
}

/// 自动应答者：消费 ask 并回 `pong`（payload = `echo:{kind}`）。
fn spawn_echo_responder(mgr: &ServiceManager, service: &str) -> InstanceId {
    let id = mgr.allocate_id();
    let (tx, mut rx) = tokio::sync::mpsc::channel::<Envelope>(16);
    mgr.instances.lock().unwrap().insert(Participant::service_instance(
        id,
        service.into(),
        None,
        ServiceState::Available,
        tx,
    ));
    let handle = mgr.handle_for(id);
    let _ = mgr.spawn_bg(async move {
        while let Some(env) = rx.recv().await {
            if env.corr.is_some() {
                let _ = handle.reply(&env, "pong", Payload::new(format!("echo:{}", env.kind)));
            }
        }
    });
    id
}

fn caller_addr(mgr: &ServiceManager) -> Address {
    Address::instance(mgr.allocate_id())
}

// ---------------- task 4.1: 自建运行时 + executor-agnostic call ----------------

#[test]
fn task_4_1_call_awaitable_on_non_tokio_executor() {
    let mgr = test_manager();
    let responder = spawn_echo_responder(&mgr, "echo");

    let env = Envelope::new(
        Route::Instance(responder),
        caller_addr(&mgr),
        "ping",
        Payload::new(7u32),
    );
    // 测试线程没有任何 tokio 上下文; futures::executor::block_on 直接 await
    let reply = futures::executor::block_on(mgr.call(env)).expect("ask 成功");
    let echoed: &String = reply.downcast().expect("类型化回复");
    assert_eq!(echoed, "echo:ping");
    assert_eq!(mgr.pending_count(), 0, "回复后 pending 销账");
}

// ---------------- task 4.2: Router 寻址与投递 ----------------

#[test]
fn task_4_2_instance_direct_delivery_reaches_listener() {
    let mgr = test_manager();
    let mut listener = mgr.new_mailbox(16);

    let env = Envelope::new(
        Route::Instance(listener.id()),
        caller_addr(&mgr),
        "hello",
        Payload::new(1u8),
    );
    mgr.router().send(env).expect("直投成功");

    assert!(listener.poll(), "poll 取到件");
    let items: Vec<_> = listener.drain().collect();
    assert_eq!(items.len(), 1);
    assert_eq!(items[0].kind, "hello");
    assert!(!listener.poll(), "队列空后 poll 归 false");
}

/// 3.3/spec 场景 "Service name resolves to the unique instance":
/// 名寻址解析到唯一实例并投达。
///
/// 功能：断言 `Route::Service(name)` 解析唯一实例并投递成功。
/// 输入：无。
/// 输出：断言通过。
#[test]
fn service_name_resolves_to_unique_instance() {
    let mgr = test_manager();
    let (_id, mut rx) = silent_instance(&mgr, "demo", ServiceState::Available, 4);

    let env = Envelope::new(
        Route::Service("demo".into()),
        caller_addr(&mgr),
        "work",
        Payload::new(()),
    );
    mgr.router().send(env).expect("名寻址解析到唯一实例");
    assert!(rx.try_recv().is_ok(), "投给该名唯一实例");
}

/// 3.3/spec 场景 "Service name with no loaded instance fails fast":
/// 未装载服务名立即路由错误，不缓冲、留死信观测。
///
/// 功能：断言未装载名的 fail-fast 与观测面。
/// 输入：无。
/// 输出：断言通过。
#[test]
fn service_name_without_instance_fails_fast() {
    let mgr = test_manager();
    let env = Envelope::new(
        Route::Service("ghost".into()),
        caller_addr(&mgr),
        "x",
        Payload::new(()),
    );
    let err = mgr.router().send(env).expect_err("未装载服务名必须 fail-fast");
    assert_eq!(err, RouteError::NoSuchRoute);
    assert_eq!(mgr.dead_letters().len(), 1, "拒绝也留观测");
}

/// 3.3: 已装载但非 available 的唯一实例 → TargetNotAvailable 立即拒绝
/// （fail-fast 语义在单实例解析下保持不变）。
///
/// 功能：断言 loading 目标的立即拒绝与不投递。
/// 输入：无。
/// 输出：断言通过。
#[test]
fn service_name_target_not_available_fails_fast() {
    let mgr = test_manager();
    let (_id, mut rx) = silent_instance(&mgr, "demo", ServiceState::Loading, 4);
    let env = Envelope::new(
        Route::Service("demo".into()),
        caller_addr(&mgr),
        "work",
        Payload::new(()),
    );
    let err = mgr.router().send(env).expect_err("loading 目标立即拒绝");
    assert_eq!(err, RouteError::TargetNotAvailable(ServiceState::Loading));
    assert!(rx.try_recv().is_err(), "loading 实例不收件");
}

#[test]
fn task_4_2_full_channel_fails_immediately_not_after_timeout() {
    let mgr = test_manager();
    let (id, _rx) = silent_instance(&mgr, "demo", ServiceState::Available, 1);

    // tell: 满即刻失败 + 死信
    let fill = Envelope::new(Route::Instance(id), caller_addr(&mgr), "t1", Payload::new(()));
    mgr.router().send(fill).expect("首件入队");
    let over = Envelope::new(Route::Instance(id), caller_addr(&mgr), "t2", Payload::new(()));
    let err = mgr.router().send(over).expect_err("队列满立即拒绝");
    assert_eq!(err, RouteError::DeadLetter(service_core::DeadLetterReason::ChannelFull));
    assert_eq!(mgr.dead_letters().len(), 1, "tell 满落死信");

    // ask: 满即刻失败 —— 不等 30s 超时
    let env = Envelope::new(Route::Instance(id), caller_addr(&mgr), "q", Payload::new(()));
    let started = Instant::now();
    let err = futures::executor::block_on(mgr.call_with_timeout(env, Duration::from_secs(30)))
        .expect_err("队列满 ask 必失败");
    assert_eq!(err, RouteError::DeadLetter(service_core::DeadLetterReason::ChannelFull));
    assert!(
        started.elapsed() < Duration::from_secs(1),
        "调用方不干等超时, 实际耗时 {:?}",
        started.elapsed()
    );
    assert_eq!(mgr.pending_count(), 0, "失败即刻销账, 不挂 pending");
}

// ---------------- task 4.3: ask / 回复 / 超时 / fail-fast ----------------

#[test]
fn task_4_3_ask_reply_round_trip_leaves_trace() {
    let mgr = test_manager();
    let responder = spawn_echo_responder(&mgr, "echo");

    let env = Envelope::new(
        Route::Instance(responder),
        caller_addr(&mgr),
        "ping",
        Payload::new(()),
    );
    let reply = futures::executor::block_on(mgr.call(env)).expect("一问一答成功");
    assert!(reply.downcast::<String>().is_some());

    // 全程留痕: 请求 Out 与回复 Reply 同 corr 可查
    let trace = mgr.trace_entries();
    let out = trace.iter().find(|t| t.direction == crate::router::TraceDirection::Out && t.kind == "ping");
    let rep = trace.iter().find(|t| t.direction == crate::router::TraceDirection::Reply && t.kind == "pong");
    let out = out.expect("请求留痕");
    let rep = rep.expect("回复留痕");
    assert_eq!(out.corr, rep.corr, "一问一答同一 corr");
    assert!(out.corr.is_some());
    assert_eq!(mgr.dead_letters().len(), 0, "成功链路无死信");
}

#[test]
fn task_4_3_timeout_is_router_held_and_observable() {
    let mgr = test_manager();
    let (silent, _rx) = silent_instance(&mgr, "demo", ServiceState::Available, 4);

    let env = Envelope::new(
        Route::Instance(silent),
        caller_addr(&mgr),
        "no-reply",
        Payload::new(()),
    );
    let started = Instant::now();
    let err = futures::executor::block_on(mgr.call_with_timeout(env, Duration::from_millis(80)))
        .expect_err("无回复必超时");
    assert_eq!(err, RouteError::Timeout);
    assert!(started.elapsed() >= Duration::from_millis(70), "确实等了 deadline");

    // 超时可观测: 死信 + pending 销账
    let deads = mgr.dead_letters();
    assert_eq!(deads.len(), 1);
    assert_eq!(
        deads[0].reason,
        service_core::DeadLetterReason::Other("ask timeout")
    );
    assert!(deads[0].corr.is_some());
    assert_eq!(mgr.pending_count(), 0, "到期销账");

    // 迟到回复不会再有人收 (晚到 → 死信)
    let handle = mgr.handle_for(silent);
    let late = Envelope::new(Route::Instance(InstanceId(0)), handle.address().clone(), "late", Payload::new(()))
        .with_corr(deads[0].corr.unwrap());
    let err = mgr.router().send(late).expect_err("晚到回复无 pending");
    assert_eq!(err, RouteError::NoSuchRoute);
    assert_eq!(mgr.dead_letters().len(), 2, "晚到回复落死信");
}

#[test]
fn task_4_3_fail_fast_ask_and_tell() {
    let mgr = test_manager();
    let (loading, mut loading_rx) = silent_instance(&mgr, "demo", ServiceState::Loading, 4);
    let (errored, _rx) = silent_instance(&mgr, "demo", ServiceState::Error, 4);

    // ask 到 loading 目标 → 即刻 TargetNotAvailable (spec R4)
    let env = Envelope::new(Route::Instance(loading), caller_addr(&mgr), "q", Payload::new(()));
    let started = Instant::now();
    let err = futures::executor::block_on(mgr.call(env)).expect_err("loading 拒绝");
    assert_eq!(err, RouteError::TargetNotAvailable(ServiceState::Loading));
    assert!(started.elapsed() < Duration::from_secs(1), "立即拒绝, 不等超时");
    assert!(loading_rx.try_recv().is_err(), "零缓冲: loading 目标没收到任何件");

    // tell 到 error 目标 → 死信 (spec R4)
    let env = Envelope::new(Route::Instance(errored), caller_addr(&mgr), "t", Payload::new(()));
    let err = mgr.tell(env).expect_err("error 拒绝");
    assert_eq!(err, RouteError::TargetNotAvailable(ServiceState::Error));
    let deads = mgr.dead_letters();
    assert!(
        deads.iter().any(|d| matches!(d.reason, service_core::DeadLetterReason::TargetNotAvailable(ServiceState::Error))),
        "tell 失败落死信可观测"
    );
}

#[test]
fn task_4_3_submit_reply_lands_in_listener_mailbox() {
    let mgr = test_manager();
    let responder = spawn_echo_responder(&mgr, "echo");
    let mut listener = mgr.new_mailbox(16);

    // 正常回复落 mailbox (poll 门)
    let corr = listener
        .submit(Route::Instance(responder), "ping", Payload::new(()))
        .expect("submit 成功");
    assert!(wait_until(|| listener.poll(), Duration::from_secs(2)), "回复到达");
    let reply = listener.drain().find(|e| e.corr == Some(corr)).expect("按 corr 取回");
    assert_eq!(reply.kind, "pong");
    assert_eq!(
        reply.to,
        Route::Instance(listener.id()),
        "回复 to 重写为发起方 (匹配仍靠 corr)"
    );

    // 超时对 poll 调用方可见: route_error 信封 (spec: 宿主门错误可见性)
    let (silent, _rx) = silent_instance(&mgr, "demo", ServiceState::Available, 4);
    let corr = listener
        .submit_with_timeout(Route::Instance(silent), "q", Payload::new(()), Duration::from_millis(80))
        .expect("submit 成功");
    assert!(
        wait_until(|| listener.poll(), Duration::from_secs(2)),
        "超时信封到达"
    );
    let err_env = listener.drain().find(|e| e.corr == Some(corr)).expect("超时可见");
    assert_eq!(err_env.kind, KIND_ROUTE_ERROR);
    let err: &RouteError = err_env.downcast().expect("route_error payload");
    assert_eq!(*err, RouteError::Timeout);
}

// ---------------- task 4.4: Listener (poll 门) ----------------

#[derive(Debug, PartialEq, Eq)]
struct TestSnap(u64);

#[test]
fn task_4_4_snapshot_is_zero_roundtrip() {
    let mgr = test_manager();
    let mut listener = mgr.new_mailbox(16);

    // 变更事件自带快照 Arc —— 不需要任何回程 ask
    let env = Envelope::new(
        Route::Instance(listener.id()),
        caller_addr(&mgr),
        "asset.tree",
        Payload::new(TestSnap(42)),
    );
    mgr.router().send(env).unwrap();
    assert!(listener.poll());
    let snap = listener.snapshot::<TestSnap>().expect("snapshot 零回程");
    assert_eq!(snap.0, 42);

    // 同 kind 更新 → 最后一值生效
    let env = Envelope::new(
        Route::Instance(listener.id()),
        caller_addr(&mgr),
        "asset.tree",
        Payload::new(TestSnap(43)),
    );
    mgr.router().send(env).unwrap();
    assert!(listener.poll());
    assert_eq!(listener.snapshot::<TestSnap>().unwrap().0, 43);
    // 不同类型不串
    assert!(listener.snapshot::<String>().is_none());
}

#[test]
fn task_4_4_poll_coalesces_but_replies_stay_discrete() {
    let mgr = test_manager();
    let mut listener = mgr.new_mailbox(64);

    // 连续 3 次状态翻转事件 → poll 只亮一次 (合并)
    for i in 0..3u8 {
        let env = Envelope::new(
            Route::Instance(listener.id()),
            caller_addr(&mgr),
            KIND_STATE_CHANGE,
            Payload::new(i),
        );
        mgr.router().send(env).unwrap();
    }
    assert!(listener.poll(), "有新件 → true");
    assert!(!listener.poll(), "无新件 → false (N 次合并为一次 changed)");
    assert_eq!(listener.drain().count(), 3, "drain 逐条不丢");
    assert!(!listener.poll());

    // Reply 事件不合并: 两个 ask 的回复各自可配对
    let responder = spawn_echo_responder(&mgr, "echo");
    let c1 = listener
        .submit(Route::Instance(responder), "a", Payload::new(()))
        .unwrap();
    let c2 = listener
        .submit(Route::Instance(responder), "b", Payload::new(()))
        .unwrap();
    assert_ne!(c1, c2, "corr 各自独立");
    // 逐轮 drain 累计到两条: poll 只亮"有新件", 单次 poll 不保证第二条
    // 已到 — 高负载并行下第二条回复晚到, 一次 drain 会只取到一条
    let mut replies = Vec::new();
    assert!(
        wait_until(
            || {
                listener.poll();
                replies.extend(listener.drain().filter(|e| e.corr.is_some()));
                replies.len() >= 2
            },
            Duration::from_secs(2)
        ),
        "两个回复都到"
    );
    assert_eq!(replies.len(), 2, "Reply 逐条, corr 语义不被合并破坏");
    let corrs: Vec<_> = replies.iter().map(|e| e.corr.unwrap()).collect();
    assert!(corrs.contains(&c1) && corrs.contains(&c2));
}

#[test]
fn task_4_4_subscription_rolls_into_routing() {
    let mgr = test_manager();
    let mut listener = mgr.new_mailbox(16);

    // 注册一个 loading 中的服务实例 (load 语义的表形态)
    let (id, _rx) = silent_instance(&mgr, "demo", ServiceState::Loading, 4);
    // 订阅塌缩成路由: = 往路由表加一条投递规则
    mgr.subscribe_state(id, &listener);

    mgr.supervisor().apply(id, crate::Action::InitOk).unwrap();

    assert!(
        wait_until(|| listener.poll(), Duration::from_secs(2)),
        "状态翻转事件送达订阅者 mailbox"
    );
    let evt = listener.drain().next().expect("有事件");
    assert_eq!(evt.kind, KIND_STATE_CHANGE);
    let change: &StateChange = evt.downcast().expect("StateChange payload");
    assert_eq!(change.instance, id);
    assert_eq!(change.from, ServiceState::Loading);
    assert_eq!(change.to, ServiceState::Available);
    assert_eq!(evt.to, Route::Instance(listener.id()));
}

// 依赖面守卫 (D11): manager 只经自身 re-export 暴露词汇, 无 contracts/GUI 依赖。
#[test]
fn router_and_manager_types_are_publicly_usable_without_tokio_names() {
    // 编译期断言: 宿主公共 API 不要求调用方命名任何 tokio 类型
    fn takes_public_types(
        _mgr: &ServiceManager,
        _listener: &crate::Listener,
        _router: &Router,
        _env: &Envelope,
        _payload: &Payload,
        _err: &RouteError,
    ) {
    }
    let _ = takes_public_types as fn(&ServiceManager, &crate::Listener, &Router, &Envelope, &Payload, &RouteError);
}

// ---------------- task 3.3: Loader (内部服务路径; DLL 载荷见 5.2) ----------------

use crate::LoadError;
use service_core::{Service, ServiceCtx, ServiceFuture};
use std::sync::atomic::{AtomicBool, Ordering};

/// 会回 ask 的假服务（内部服务测试载体）。
struct AskEcho {
    ctx: ServiceCtx,
}

impl Service for AskEcho {
    fn start(&mut self) -> Result<(), String> {
        Ok(())
    }

    fn handle(&mut self, env: Envelope) -> ServiceFuture<'_> {
        if env.corr.is_some() {
            let _ = self
                .ctx
                .messaging
                .reply(&env, "pong", Payload::new(format!("echo:{}", env.kind)));
        }
        Box::pin(std::future::ready(()))
    }
}

/// 契约标记（test）：echo 服务的类身份。
struct EchoContract;
/// 契约标记（test）：flaky 服务的类身份。
struct FlakyContract;
/// 契约标记（test）：bomb 服务的类身份。
struct BombContract;

fn echo_factory(ctx: ServiceCtx) -> Box<dyn Service> {
    Box::new(AskEcho { ctx })
}

/// init 失败可控的假服务（仅本测试读写此开关，无并行冲突）。
static FLAKY_FAIL: AtomicBool = AtomicBool::new(true);

struct Flaky;

impl Service for Flaky {
    fn start(&mut self) -> Result<(), String> {
        if FLAKY_FAIL.load(Ordering::SeqCst) {
            Err("init boom".into())
        } else {
            Ok(())
        }
    }

    fn handle(&mut self, _env: Envelope) -> ServiceFuture<'_> {
        Box::pin(std::future::ready(()))
    }
}

fn flaky_factory(_ctx: ServiceCtx) -> Box<dyn Service> {
    Box::new(Flaky)
}

#[test]
fn task_3_3_internal_load_reaches_available_and_serves_asks() {
    let mgr = test_manager();
    mgr.register_internal("echo", echo_factory, service_core::ContractId::of::<EchoContract>()).unwrap();

    let id = mgr.load(&"echo".into()).unwrap();
    // 创建即 loading; driver init 极快, 断言容忍已翻转 available
    // (loading→available 的纯转移由 supervisor 单测钉死)
    assert!(
        matches!(
            mgr.supervisor().state_of(id),
            Some(ServiceState::Loading | ServiceState::Available)
        ),
        "load 后在 loading/available (spec L5)"
    );
    assert!(
        wait_until(
            || mgr.supervisor().state_of(id) == Some(ServiceState::Available),
            Duration::from_secs(2)
        ),
        "init ok → available"
    );

    // 装载后的实例可被 ask
    let env = Envelope::new(Route::Instance(id), caller_addr(&mgr), "ping", Payload::new(()));
    let reply = futures::executor::block_on(mgr.call(env)).expect("ask 成功");
    let echoed: &String = reply.downcast().unwrap();
    assert_eq!(echoed, "echo:ping");
}

#[test]
fn task_3_3_missing_catalog_entry_is_rejected() {
    // 内部服务: Catalog 查无 → 拒 (这同时是 task 3.1 的第 4 验证断言)
    let mgr = test_manager();
    mgr.register_internal("echo", echo_factory, service_core::ContractId::of::<EchoContract>()).unwrap();
    assert!(mgr.has_service(&"echo".into()));

    let err = mgr.load(&"missing".into()).expect_err("Catalog 查无 → 拒");
    assert!(matches!(err, LoadError::NoSuchService(_)), "got {err:?}");
    assert!(err.to_string().contains("no such service"), "报错可读: {err}");

    // L2 场景: DLL 条目被删 + reload → 拒绝新 load (catalog 门先于 dlopen)
    let dir = std::env::temp_dir().join(format!("smf-ghost-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(dir.join("libghost.dylib"), b"").unwrap();
    let mgr2 = ServiceManager::new(&dir).unwrap();
    assert!(mgr2.has_service(&"ghost".into()));
    std::fs::remove_file(dir.join("libghost.dylib")).unwrap();
    mgr2.reload_catalog().unwrap();
    let err = mgr2.load(&"ghost".into()).expect_err("条目消失 → 拒");
    assert!(matches!(err, LoadError::NoSuchService(_)));
    std::fs::remove_dir_all(&dir).ok();
}

#[test]
fn task_3_3_init_failure_lands_in_error_and_retry_recovers() {
    let mgr = test_manager();
    FLAKY_FAIL.store(true, Ordering::SeqCst);
    mgr.register_internal("flaky", flaky_factory, service_core::ContractId::of::<FlakyContract>()).unwrap();

    let id = mgr.load(&"flaky".into()).unwrap();
    assert!(
        wait_until(
            || mgr.supervisor().state_of(id) == Some(ServiceState::Error),
            Duration::from_secs(2)
        ),
        "init 失败 → error (spec L5)"
    );
    // error 态消息 fail-fast
    assert!(!mgr.supervisor().allows_delivery(id));

    // 显式 retry → loading → available (FLAKY_FAIL 关掉)
    FLAKY_FAIL.store(false, Ordering::SeqCst);
    mgr.retry(id).unwrap();
    // retry 后处于 loading (或 driver 极快已完成 → available)
    assert!(
        matches!(
            mgr.supervisor().state_of(id),
            Some(ServiceState::Loading | ServiceState::Available)
        ),
        "retry → loading"
    );
    assert!(
        wait_until(
            || mgr.supervisor().state_of(id) == Some(ServiceState::Available),
            Duration::from_secs(2)
        ),
        "retry 后 init 成功 → available"
    );
    FLAKY_FAIL.store(true, Ordering::SeqCst); // 复位
}

#[test]
fn task_3_3_disable_enable_round_trip_through_loader() {
    let mgr = test_manager();
    mgr.register_internal("echo", echo_factory, service_core::ContractId::of::<EchoContract>()).unwrap();
    let id = mgr.load(&"echo".into()).unwrap();
    assert!(wait_until(
        || mgr.supervisor().state_of(id) == Some(ServiceState::Available),
        Duration::from_secs(2)
    ));

    mgr.disable(id).unwrap();
    assert_eq!(mgr.supervisor().state_of(id), Some(ServiceState::Offline));
    // offline → fail-fast (tell 死信 / ask 即拒)
    let env = Envelope::new(Route::Instance(id), caller_addr(&mgr), "t", Payload::new(()));
    assert_eq!(
        mgr.tell(env).unwrap_err(),
        RouteError::TargetNotAvailable(ServiceState::Offline)
    );

    mgr.enable(id).unwrap();
    assert!(
        matches!(
            mgr.supervisor().state_of(id),
            Some(ServiceState::Loading | ServiceState::Available)
        ),
        "enable → loading"
    );
    assert!(wait_until(
        || mgr.supervisor().state_of(id) == Some(ServiceState::Available),
        Duration::from_secs(2)
    ));
    let env = Envelope::new(Route::Instance(id), caller_addr(&mgr), "q", Payload::new(()));
    let reply = futures::executor::block_on(mgr.call(env)).expect("重新可用");
    assert!(reply.downcast::<String>().is_some());
}

#[test]
fn task_3_3_unload_removes_instance_but_never_dlclose() {
    let mgr = test_manager();
    mgr.register_internal("echo", echo_factory, service_core::ContractId::of::<EchoContract>()).unwrap();
    let id = mgr.load(&"echo".into()).unwrap();
    assert!(wait_until(
        || mgr.supervisor().state_of(id) == Some(ServiceState::Available),
        Duration::from_secs(2)
    ));

    // available 不可删 (spec L5: 删除仅限 error)
    assert!(matches!(
        mgr.delete(id),
        Err(crate::TransitionError::DeleteNotAllowed { .. })
    ));

    // unload = 停用 + 移出实例表 (spec L4)
    mgr.unload(id).unwrap();
    assert!(mgr.supervisor().state_of(id).is_none(), "实例表无该 id");
    assert!(mgr.instances.lock().unwrap().get(id).is_none());
    let env = Envelope::new(Route::Instance(id), caller_addr(&mgr), "q", Payload::new(()));
    assert_eq!(mgr.tell(env).unwrap_err(), RouteError::NoSuchRoute, "已卸载不可达");

    // 内部服务无库; DLL 库缓存断言见 5.2 (真 dlopen 载荷)
    assert!(mgr.loaded_library_paths().is_empty());

    // 重复 unload → NoSuchInstance
    assert!(matches!(mgr.unload(id), Err(crate::TransitionError::NoSuchInstance(_))));
}

#[test]
fn same_contract_under_two_names_refused() {
    let mgr = test_manager();
    mgr.register_internal("echo", echo_factory, service_core::ContractId::of::<EchoContract>()).unwrap();
    // 同契约异名可进 Catalog，装载被单实例强制拦截（spec: 同契约异名拒载）
    mgr.register_internal("echo.alias", echo_factory, service_core::ContractId::of::<EchoContract>()).unwrap();
    let _a = mgr.load(&"echo".into()).unwrap();
    let err = mgr
        .load(&"echo.alias".into())
        .expect_err("同契约异名装载必须拒载");
    match &err {
        crate::loader::LoadError::ContractAlreadyLoaded { loaded_name, requested_name } => {
            assert_eq!(loaded_name.as_str(), "echo", "报错点名占用方");
            assert_eq!(requested_name.as_str(), "echo.alias", "报错点名请求方");
        }
        other => panic!("应是 ContractAlreadyLoaded, got {other:?}"),
    }
    assert_eq!(mgr.instance_count(), 1, "实例表零新增");
}

/// 2.3/spec 场景1: 同名二次装载显式拒载——loading/offline 任一状态均占位。
///
/// 功能：断言占用与状态无关的拒载语义与零写入。
/// 输入：无。
/// 输出：断言通过。
#[test]
fn second_load_refused_while_instance_exists() {
    let mgr = test_manager();
    mgr.register_internal("echo", echo_factory, service_core::ContractId::of::<EchoContract>()).unwrap();
    let a = mgr.load(&"echo".into()).unwrap();
    // loading 期即占位：立即二次装载拒载
    let err = mgr.load(&"echo".into()).expect_err("同名二次装载必须拒载");
    match &err {
        crate::loader::LoadError::ContractAlreadyLoaded { loaded_name, requested_name } => {
            assert_eq!(loaded_name.as_str(), "echo");
            assert_eq!(requested_name.as_str(), "echo");
        }
        other => panic!("应是 ContractAlreadyLoaded, got {other:?}"),
    }
    assert_eq!(mgr.instance_count(), 1, "实例表零新增");
    // offline 同样占位
    assert!(wait_until(
        || mgr.supervisor().state_of(a) == Some(ServiceState::Available),
        Duration::from_secs(2)
    ));
    mgr.disable(a).unwrap();
    let err2 = mgr.load(&"echo".into()).expect_err("offline 占位同样拒载");
    assert!(matches!(err2, crate::loader::LoadError::ContractAlreadyLoaded { .. }));
}

/// 2.3/spec 场景: error 状态占位——crash 落 error 后二次装载仍拒载
/// （spec 描述句“任何状态（含 error）都占位”的直接证据）。
///
/// 功能：断言 error 态不释放契约槽位。
/// 输入：无。
/// 输出：断言通过。
#[test]
fn error_state_still_occupies_contract_slot() {
    // 局部崩溃服务（避免借用其它用例的局部工厂/全局开关，自包含）
    struct Boom;
    impl Service for Boom {
        fn start(&mut self) -> Result<(), String> {
            Ok(())
        }
        fn handle(&mut self, _env: Envelope) -> ServiceFuture<'_> {
            panic!("service exploded");
        }
    }
    fn boom_factory(_ctx: ServiceCtx) -> Box<dyn Service> {
        Box::new(Boom)
    }
    struct BoomContract;

    let mgr = test_manager();
    mgr.register_internal("boom", boom_factory, service_core::ContractId::of::<BoomContract>()).unwrap();
    let id = mgr.load(&"boom".into()).unwrap();
    assert!(wait_until(
        || mgr.supervisor().state_of(id) == Some(ServiceState::Available),
        Duration::from_secs(2)
    ));
    // 打炸 → error
    let env = Envelope::new(Route::Instance(id), caller_addr(&mgr), "boom", Payload::new(()));
    mgr.tell(env).unwrap();
    assert!(wait_until(
        || mgr.supervisor().state_of(id) == Some(ServiceState::Error),
        Duration::from_secs(3)
    ));
    let err = mgr.load(&"boom".into()).expect_err("error 态仍占位");
    assert!(matches!(err, crate::loader::LoadError::ContractAlreadyLoaded { .. }));
}

/// 2.3/spec 场景3: 卸载释放契约槽位，可重新装载（库常驻语义不变）。
///
/// 功能：断言 unload 后契约可再次装载。
/// 输入：无。
/// 输出：断言通过。
#[test]
fn unload_releases_contract_slot_for_reload() {
    let mgr = test_manager();
    mgr.register_internal("echo", echo_factory, service_core::ContractId::of::<EchoContract>()).unwrap();
    let a = mgr.load(&"echo".into()).unwrap();
    mgr.unload(a).unwrap();
    assert_eq!(mgr.instance_count(), 0, "卸载移出实例表");
    let b = mgr.load(&"echo".into()).unwrap();
    assert_ne!(a, b, "槽位释放后重新装载分配新 id");
}

/// 2.4/spec 场景: 内部服务装载携契约身份进实例表（同一 load 流）。
///
/// 功能：断言 internal 装载后实例表记录其契约身份。
/// 输入：无。
/// 输出：断言通过。
#[test]
fn internal_service_contract_reaches_instance_table() {
    let mgr = test_manager();
    mgr.register_internal("echo", echo_factory, service_core::ContractId::of::<EchoContract>()).unwrap();
    let id = mgr.load(&"echo".into()).unwrap();
    let table = mgr.instances.lock().unwrap();
    assert_eq!(
        table.contract_instance(service_core::ContractId::of::<EchoContract>()),
        Some(id),
        "内部服务装载携契约身份进表"
    );
}

/// 2.4/spec 场景: 两个不同契约的实例并存互不占位。
///
/// 功能：断言异契约双实例共存与各自索引。
/// 输入：无。
/// 输出：断言通过。
#[test]
fn distinct_contracts_load_side_by_side() {
    let mgr = test_manager();
    mgr.register_internal("echo", echo_factory, service_core::ContractId::of::<EchoContract>()).unwrap();
    mgr.register_internal("flaky", flaky_factory, service_core::ContractId::of::<FlakyContract>()).unwrap();
    let e = mgr.load(&"echo".into()).unwrap();
    let f = mgr.load(&"flaky".into()).unwrap();
    assert_eq!(mgr.instance_count(), 2, "异契约并存");
    let table = mgr.instances.lock().unwrap();
    assert_eq!(
        table.contract_instance(service_core::ContractId::of::<EchoContract>()),
        Some(e)
    );
    assert_eq!(
        table.contract_instance(service_core::ContractId::of::<FlakyContract>()),
        Some(f)
    );
}

#[test]
fn task_3_4_driver_panic_reports_crash_without_auto_restart() {
    struct Bomb;
    impl Service for Bomb {
        fn start(&mut self) -> Result<(), String> {
            Ok(())
        }
        fn handle(&mut self, _env: Envelope) -> ServiceFuture<'_> {
            panic!("service exploded");
        }
    }
    fn bomb_factory(_ctx: ServiceCtx) -> Box<dyn Service> {
        Box::new(Bomb)
    }

    let mgr = test_manager();
    mgr.register_internal("bomb", bomb_factory, service_core::ContractId::of::<BombContract>()).unwrap();
    let id = mgr.load(&"bomb".into()).unwrap();
    assert!(wait_until(
        || mgr.supervisor().state_of(id) == Some(ServiceState::Available),
        Duration::from_secs(2)
    ));

    // 打一条消息 → handle panic → driver JoinErr → monitor 上报 crash
    let env = Envelope::new(Route::Instance(id), caller_addr(&mgr), "boom", Payload::new(()));
    mgr.tell(env).unwrap();

    assert!(
        wait_until(
            || mgr.supervisor().state_of(id) == Some(ServiceState::Error),
            Duration::from_secs(3)
        ),
        "crash → error (D7 只上报)"
    );
    // 不自动拉起: 状态稳定在 error, 实例数不变, 无新 driver
    std::thread::sleep(Duration::from_millis(100));
    assert_eq!(mgr.supervisor().state_of(id), Some(ServiceState::Error), "无自动重启");
    assert_eq!(mgr.instances.lock().unwrap().service_count(), 1, "无新实例");
    // 消息 fail-fast
    assert!(!mgr.supervisor().allows_delivery(id));
    let env = Envelope::new(Route::Instance(id), caller_addr(&mgr), "q", Payload::new(()));
    assert_eq!(
        mgr.tell(env).unwrap_err(),
        RouteError::TargetNotAvailable(ServiceState::Error)
    );
}

// ---------------- change asset-kameo-actor-pilot task 1.2 ----------------

/// 真实 asset actor 适配壳走完整 Supervisor 通路（design D3/D11）：
/// 装载 → `available`（start 恒 ok）→ actor 执行流内 panic →
/// spawn_task 的 `watch_for_crash` 监视臂收 JoinErr → **落 `error`**；
/// **无自动拉起**（此后保持 error；重建只经显式 retry/enable）。
#[test]
fn task_1_2_asset_actor_crash_lands_error_without_restart() {
    let mgr = test_manager();
    mgr.register_internal(
        "asset",
        asset_service::service::asset_service_factory,
        service_core::ContractId::of::<asset_service::contract::AssetContract>(),
    )
    .unwrap();
    let id = mgr.load(&"asset".into()).unwrap();
    assert!(
        wait_until(
            || mgr.supervisor().state_of(id) == Some(ServiceState::Available),
            Duration::from_secs(3)
        ),
        "适配壳 start 恒 ok → available (actor 本体无 init 依赖, D11)"
    );

    // 崩溃注入: typed tell (零信封) —— panic 发生在 actor 执行流内
    let actor = asset_service::service::asset_actor_for(id).expect("工厂登记句柄");
    actor
        .tell(asset_service::contract::CrashProbe)
        .try_send()
        .expect("fail-fast 投递");

    assert!(
        wait_until(
            || mgr.supervisor().state_of(id) == Some(ServiceState::Error),
            Duration::from_secs(5)
        ),
        "actor panic 必须经 monitor 上报落 error (Supervisor 唯一恢复权威, D7)"
    );
    // 只上报不拉起: 观察窗内状态不再翻转, actor 不复活
    std::thread::sleep(Duration::from_millis(300));
    assert_eq!(
        mgr.supervisor().state_of(id),
        Some(ServiceState::Error),
        "kameo 自动 restart 结构上不存在 (D3)"
    );
    assert!(!actor.is_alive(), "崩溃的 actor 不得自行复活");

    // 恢复只经显式 retry（spec `service-lifecycle` Supervisor-only 语义不变）
    mgr.supervisor().apply(id, crate::Action::Retry).unwrap();
    assert_eq!(mgr.supervisor().state_of(id), Some(ServiceState::Loading));
}
