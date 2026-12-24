//! embed-gpui-agent-terminal task 2.1：spike S1-S4 结论探针（design D12）。
//!
//! 四点结论以**可执行测试**钉死——2.2/2.3 的配对表与 attach 实现直接依赖
//! 这些语义；设计注记同步写入 design D12。

use std::time::Duration;

use app_core::kameo::actor::{Actor, ActorRef, Spawn};
use app_core::kameo::error::{Infallible, SendError};
use app_core::kameo::message::{Context, Message};
use app_core::vocab::payload::Payload;
use pi_shell_rs::gpui_agent::actor::RpcActor;
use pi_shell_rs::rpc::client::CommandSender;

// ---------- 测试桩 actor ----------

struct Dummy;

impl Actor for Dummy {
    type Args = ();
    type Error = Infallible;
    async fn on_start(_args: (), _actor: ActorRef<Self>) -> Result<Self, Self::Error> {
        Ok(Dummy)
    }
}

struct Ping;

impl Message<Ping> for Dummy {
    type Reply = ();
    async fn handle(&mut self, _msg: Ping, _ctx: &mut Context<Self, Self::Reply>) {}
}

/// 起桩 actor（须在 app_core::tokio 上下文内调用——`PreparedActor::spawn` 走
/// `app_core::tokio::spawn`）。
fn spawn_dummy() -> ActorRef<Dummy> {
    let prepared = Dummy::prepare();
    let actor_ref = prepared.actor_ref().clone();
    prepared.spawn(());
    actor_ref
}

async fn wait_dead(actor: &ActorRef<Dummy>) {
    for _ in 0..200 {
        if !actor.is_alive() {
            return;
        }
        app_core::tokio::time::sleep(Duration::from_millis(5)).await;
    }
    panic!("actor 未在 1s 内停止");
}

// ---------- S1: 死亡探测 API ----------

/// S1 结论：kameo0.22 无 watch/monitor；可用面 = `is_alive()` 同步探针 +
/// 死后 `tell → SendError::ActorStopped` 推送式错误 + `stop_gracefully`/
/// `kill` 主动停。**配对表陈旧判定 = attach 时惰性 `is_alive()` 探测**
/// （design D4 "陈旧配对替换" 的时机落点）。
#[app_core::tokio::test(crate = "app_core::tokio")]
async fn s1_death_detection_apis() {
    let actor_ref = spawn_dummy();
    assert!(actor_ref.is_alive(), "S1: 活 actor is_alive = true");

    actor_ref.stop_gracefully().await.expect("stop 信号送达");
    wait_dead(&actor_ref).await;
    assert!(!actor_ref.is_alive(), "S1: 停止后 is_alive = false");

    // 死后 tell → 显式死信号。spike 实测: stop_gracefully 后 mailbox 已
    // stop_accepting → ActorNotRunning (kill/abort 路径才是 ActorStopped)
    // —— 两者均视为死, 配对表判定以 is_alive() 为准 (不依赖 tell 错误型)。
    let err = actor_ref.tell(Ping).send().await;
    assert!(
        matches!(
            err,
            Err(SendError::ActorNotRunning(_)) | Err(SendError::ActorStopped)
        ),
        "S1: 死后 tell 应报死信号, got {err:?}"
    );
}

// ---------- S2: 实体 Drop → actor stop 绑定 ----------

/// S2 结论：app_core::kameo **RAII 语义**（`downgrade` 文档）——最后一个强
/// `ActorRef` 脱落即停 actor，仅存 `WeakActorRef` 不保活。绑定方案：
/// **配对表持 Weak，强引用住 GUI 映射表项**（关签/表项移除 → 强引用
/// 脱落 → actor 自停）——无需给上游 `GPUIAgentTerminal` 加 Drop 钩子
/// （上游类型不可扩展，gpui `Context::on_drop` 的 Deferred 语义绕）。
#[app_core::tokio::test(crate = "app_core::tokio")]
async fn s2_strong_ref_drop_stops_actor() {
    let weak = {
        let actor_ref = spawn_dummy();
        assert!(actor_ref.is_alive(), "S2: 起始存活");
        actor_ref.downgrade()
        // 强引用 actor_ref 在此作用域末脱落
    };
    for _ in 0..200 {
        if !weak.is_alive() {
            break;
        }
        app_core::tokio::time::sleep(Duration::from_millis(5)).await;
    }
    assert!(!weak.is_alive(), "S2: 全部强引用脱落后 actor 停止 (RAII)");
    assert!(weak.upgrade().is_none(), "S2: upgrade 回不到强引用");
}

// ---------- S3: 非 runtime 线程 blocking_send ----------

/// S3 结论：`tell().blocking_send()` 在**未 enter 任何 app_core::tokio runtime 的
/// 普通线程**上可行——gpui 更新线程正是此形态（上游 `from_parts` 生产
/// 路径同款，其上游测试矩阵已过）。推论：attach/组件构造路径必须停留
/// 在 gpui 更新线程，**不得**移入 async 任务内调 blocking_send（runtime
/// 内调用会 panic）。
#[test]
fn s3_blocking_tell_from_plain_thread() {
    let rt = app_core::tokio::runtime::Builder::new_multi_thread()
        .enable_all()
        .build()
        .expect("runtime");
    let actor_ref = rt.block_on(async {
        let prepared = Dummy::prepare();
        let r = prepared.actor_ref().clone();
        prepared.spawn(());
        r
    });
    // 当前线程未 enter runtime —— 与 gpui 主线程同型
    let res = actor_ref.tell(Ping).blocking_send();
    assert!(
        res.is_ok(),
        "S3: 非 runtime 线程 blocking_send 成功: {res:?}"
    );
    // 二次发送仍成功（订阅/attach 重发语义）
    let res2 = actor_ref.tell(Ping).blocking_send();
    assert!(res2.is_ok(), "S3: 重复发送: {res2:?}");
    drop(rt);
}

// ---------- S4: 回执过 Payload::Typed 编译探针 ----------

/// S4 结论：回执三件（`ActorRef<RpcActor>` / `CommandSender` /
/// `app_core::serde_json::Value`）满足 `Payload::Typed` 的 `Any + Send + Sync` 约束
/// ——编译探针即断言。`std::sync::mpsc::Receiver<ClientEvent>` **非 Sync**
/// 过不了 Payload → 事件接收端不经 `Payload` 通路（design D4 分域：组件经
/// `actor.tell(Subscribe)` 自订阅取得），与上游 `from_parts` 形态一致。
#[test]
fn s4_receipt_types_fit_payload() {
    fn needs_payload<T: std::any::Any + Send + Sync + 'static>() {}

    needs_payload::<ActorRef<RpcActor>>();
    needs_payload::<CommandSender>();
    needs_payload::<app_core::serde_json::Value>();

    // 实际构造一次类型擦除（编译期即证明可用）
    let p = Payload::new(app_core::serde_json::json!({ "probe": true }));
    assert!(p.downcast::<app_core::serde_json::Value>().is_some());
}
