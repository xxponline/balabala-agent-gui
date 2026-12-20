//! 使用方脚手架 `NoticeClient`（change `add-notice-module` design D2/D7：
//! **O1 发起即忘** —— 一个调用面 `notify`，**无**待办簿记、无回执对账、
//! 无撤旧）。
//!
//! - **反馈口类型擦除**：`new(vm, me, wrap)` 一次性铸一个
//!   `Arc<dyn Fn(NoticeFeedback)>` = "包一个 tell" —— 由发起方提供消息构造
//!   器，本 crate 对反馈的全部动作就是调用该口（业务消息类型不进本 crate）；
//! - **反馈是一次性事件，非应答**（design D2 的理由）：`Expired`/`Clicked`
//!   不存在 dialog 那种"答案必须配对在途操作、迟到回执必须丢"的对账问题，
//!   故不需要任何在途登记 —— 发起返回即忘，后续状态发起方无需跟踪；
//! - **投递失败即弃 + 日志**（D7）：反馈口 `try_send` 失败落日志，不重试、
//!   不阻塞；域不可达时 `notify` 返回 `None` + 日志，不 panic。

use std::sync::Arc;

use app_core::kameo::actor::ActorRef;
use app_core::kameo::message::Message;

use crate::contract::{NoticeFeedback, NoticeId, NoticePort, NoticeSpec, Show};
use crate::vm::NoticeVM;

/// 发起方内嵌的提示条脚手架（**无业务键泛型** —— notice 无对账问题）。
pub struct NoticeClient {
    /// 提示条域 actor（发起走它）。
    vm: ActorRef<NoticeVM>,
    /// 反馈口（`new` 时铸好，每条 `Show` 克隆一份带走）。
    reply: NoticePort,
}

impl NoticeClient {
    /// 构造脚手架并铸反馈口（design D2：`new(vm, me, wrap)`）。
    ///
    /// `wrap` = 发起方的消息构造器（如 `AgentMsg::NoticeFb`）；闭包只是
    /// "包一个 `tell`" —— 投递失败（发起方停 / 信箱满）**即弃 + 日志**，
    /// 不重试不阻塞（spec: 反馈 SHALL NOT 影响队列推进）。
    pub fn new<A, M>(vm: ActorRef<NoticeVM>, me: ActorRef<A>, wrap: fn(NoticeFeedback) -> M) -> Self
    where
        A: Message<M>,
        M: Send + 'static,
    {
        struct CallerSink<A: app_core::kameo::Actor, M> {
            me: ActorRef<A>,
            wrap: fn(NoticeFeedback) -> M,
        }
        impl<A, M> crate::contract::NoticeReplySink for CallerSink<A, M>
        where
            A: app_core::kameo::Actor + Message<M>,
            M: Send + 'static,
        {
            fn on_feedback(&self, fb: NoticeFeedback) {
                if let Err(err) = self.me.tell((self.wrap)(fb)).try_send() {
                    app_core::log::warn!("notice: 反馈投递失败 (发起方不可达), 丢弃: {err}");
                }
            }
        }
        let reply: NoticePort = Arc::new(CallerSink { me, wrap });
        Self { vm, reply }
    }

    /// 发起一条提示条（spec「发起即忘」）：返回标识后发起方**无需跟踪**
    /// 该条的后续状态；反馈经 `wrap` 直达发起方 mailbox（可忽略）。
    ///
    /// - `NoticeVM` 不可达 → `None` + 日志留痕，不阻塞不 panic（spec「通知
    ///   域不可达」），后续发起不受影响。
    pub fn notify(&self, spec: NoticeSpec) -> Option<NoticeId> {
        let id = NoticeId::next();
        let show = Show {
            id,
            spec,
            reply: Arc::clone(&self.reply),
        };
        if self.vm.tell(show).try_send().is_err() {
            app_core::log::warn!("notice: NoticeVM 不可达, 发起失败 (静默)");
            return None;
        }
        Some(id)
    }
}

#[cfg(test)]
#[path = "client_tests.rs"]
mod tests;
