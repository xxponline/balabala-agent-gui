//! crate 内单测替身（change `add-notice-module` task 2.x/3.x/4.x）：
//! 反馈记录器 + 发起方探针 actor（[`crate::NoticeClient`] 的 `me`）。
//!
//! 与 `dialog_subsystem::testkit` 同款：同步断言面，零原生窗口、零真实网络。
//! view 组测试（GUI 线程，不在 tokio 上下文）只用 `recording_port`，不起
//! 探针 actor。

use std::sync::{Arc, Mutex};

use app_core::kameo::actor::{Actor, ActorRef, PreparedActor};
use app_core::kameo::error::Infallible;
use app_core::kameo::mailbox;
use app_core::kameo::message::{Context, Message};

use crate::contract::{FnNoticeSink, NoticeFeedback, NoticePort};

/// 反馈记录器（同步断言面）。
pub(crate) type Feedbacks = Arc<Mutex<Vec<NoticeFeedback>>>;

/// 空记录器。
pub(crate) fn feedbacks() -> Feedbacks {
    Arc::new(Mutex::new(Vec::new()))
}

/// 读已记录反馈。
pub(crate) fn recorded(got: &Feedbacks) -> Vec<NoticeFeedback> {
    got.lock().expect("feedbacks poisoned").clone()
}

/// 铸一个"只记账"的反馈口（直接构造 `Show` 的测试用；不经过 actor）。
pub(crate) fn recording_port(got: &Feedbacks) -> NoticePort {
    let got = got.clone();
    Arc::new(FnNoticeSink(move |fb: NoticeFeedback| {
        got.lock().expect("feedbacks poisoned").push(fb)
    }))
}

/// 发起方探针 actor（[`crate::NoticeClient`] 的 `me` —— 反馈口包的就是
/// 往它 tell [`ProbeMsg::Fb`]）。
pub(crate) struct Probe {
    pub(crate) got: Feedbacks,
}

/// 探针消息（`wrap: fn(NoticeFeedback) -> ProbeMsg` 的目标）。
pub(crate) enum ProbeMsg {
    Fb(NoticeFeedback),
}

impl Actor for Probe {
    type Args = Feedbacks;
    type Error = Infallible;

    async fn on_start(got: Feedbacks, _me: ActorRef<Self>) -> Result<Self, Self::Error> {
        Ok(Self { got })
    }
}

impl Message<ProbeMsg> for Probe {
    type Reply = ();
    async fn handle(
        &mut self,
        msg: ProbeMsg,
        _ctx: &mut Context<Self, Self::Reply>,
    ) -> Self::Reply {
        let ProbeMsg::Fb(fb) = msg;
        self.got.lock().expect("probe poisoned").push(fb);
    }
}

/// 起探针（须在 tokio 上下文内；裸 prepare + 裸 spawn，与直起面同纪律）。
pub(crate) fn spawn_probe() -> (ActorRef<Probe>, Feedbacks) {
    let got = feedbacks();
    let pair = mailbox::bounded::<Probe>(16);
    let prepared = PreparedActor::new(pair);
    let me = prepared.actor_ref().clone();
    let _join = prepared.spawn(got.clone());
    (me, got)
}

/// `NoticeClient::new` 的消息构造器。
pub(crate) fn wrap() -> fn(NoticeFeedback) -> ProbeMsg {
    ProbeMsg::Fb
}
