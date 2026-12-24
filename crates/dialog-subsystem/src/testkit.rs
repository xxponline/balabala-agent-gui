//! crate 内单测替身（change `add-dialog-module` task 2.x/3.x）：
//! 回执记录器 + 发起方探针 actor（`DialogClient` 的 `me`）。
//!
//! 与 `file-subsystem::service::tests::Probe` / `asset` 推口记录器同款：
//! 同步断言面，零原生窗口、零真实网络。

use std::sync::{Arc, Mutex};

use app_core::kameo::actor::{Actor, ActorRef, PreparedActor};
use app_core::kameo::error::Infallible;
use app_core::kameo::mailbox;
use app_core::kameo::message::{Context, Message};

use crate::contract::{Feedback, FnReplySink, ReplyPort};

/// 回执记录器（同步断言面）。
pub(crate) type Receipts = Arc<Mutex<Vec<Feedback>>>;

/// 空记录器。
pub(crate) fn receipts() -> Receipts {
    Arc::new(Mutex::new(Vec::new()))
}

/// 读回已记录回执。
pub(crate) fn recorded(got: &Receipts) -> Vec<Feedback> {
    got.lock().expect("receipts poisoned").clone()
}

/// 铸一个"只记账"的回执口（直接构造 `Show` 的测试用；不经过 actor）。
pub(crate) fn recording_port(got: &Receipts) -> ReplyPort {
    let got = got.clone();
    Arc::new(FnReplySink(move |fb: Feedback| {
        got.lock().expect("receipts poisoned").push(fb)
    }))
}

/// 发起方探针 actor（[`crate::DialogClient`] 的 `me` —— 回执口包的就是
/// 往它 tell [`ProbeMsg::Fb`]）。
pub(crate) struct Probe {
    pub(crate) got: Receipts,
}

/// 探针消息（`wrap: fn(Feedback) -> ProbeMsg` 的目标）。
pub(crate) enum ProbeMsg {
    Fb(Feedback),
}

impl Actor for Probe {
    type Args = Receipts;
    type Error = Infallible;

    async fn on_start(got: Receipts, _me: ActorRef<Self>) -> Result<Self, Self::Error> {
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
pub(crate) fn spawn_probe() -> (ActorRef<Probe>, Receipts) {
    let got = receipts();
    let pair = mailbox::bounded::<Probe>(16);
    let prepared = PreparedActor::new(pair);
    let me = prepared.actor_ref().clone();
    let _join = prepared.spawn(got.clone());
    (me, got)
}

/// `DialogClient::new` 的消息构造器。
pub(crate) fn wrap() -> fn(Feedback) -> ProbeMsg {
    ProbeMsg::Fb
}

/// 业务键（`DlgKey` 永不出发起方 crate —— 测试侧自造一个最小键）。
#[derive(Clone, PartialEq, Eq, Hash, Debug)]
pub(crate) enum K {
    Demo(&'static str),
}
