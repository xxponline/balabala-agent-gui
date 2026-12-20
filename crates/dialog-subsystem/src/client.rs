//! 使用方脚手架 `DialogClient<K>`（change `add-dialog-module` design D2：
//! **P1 无泵纯封装** —— 三个调用面 `show / received / cancel`，无定时器
//! 无 outbox）。
//!
//! - **回执口类型擦除**：`new(vm, me, wrap)` 一次性铸一个
//!   `Arc<dyn Fn(Feedback)>` = "包一个 tell" —— 由发起方提供消息构造器，
//!   本 crate 对 `Feedback` 的全部动作就是调用该口（业务消息类型不进本
//!   crate）；
//! - **待答簿记是发起方业务状态**（design D1 形态 1 的理由）：`K →
//!   DialogId` 落在本结构里，对账与同键覆盖撤旧都在这里完成；
//! - **P2 出侧泵（弃）**：发起方 actor 的 mailbox 本身就是天然到达点，
//!   多一跳一拍延迟换不到实质收益；失败臂（`try_send` 失败落日志）一行
//!   足够。

use std::collections::HashMap;
use std::hash::Hash;
use std::sync::Arc;
use std::time::Duration;

use app_core::kameo::actor::ActorRef;
use app_core::kameo::message::Message;

use crate::contract::{Answer, Cancel, DialogId, DialogSpec, Feedback, ReplyPort, Show};
use crate::vm::DialogVM;

/// 发起方内嵌的对话脚手架（`K` = 发起方业务键，**永不跨边界**）。
pub struct DialogClient<K> {
    /// 弹框域 actor（发起/撤旧都走它）。
    vm: ActorRef<DialogVM>,
    /// 回执口（`new` 时铸好，每条 `Show` 克隆一份带走）。
    reply: ReplyPort,
    /// 待答簿记：业务键 → 在途弹框 id（对账与同键覆盖的真源）。
    pending: HashMap<K, DialogId>,
}

impl<K> DialogClient<K>
where
    K: Eq + Hash + Clone,
{
    /// 构造脚手架并铸回执口（design D2：`new(vm, me, wrap)`）。
    ///
    /// `wrap` = 发起方的消息构造器（如 `AgentMsg::DialogFb`）；闭包只是
    /// "包一个 `tell`" —— 投递失败（发起方停 / 信箱满）**即弃 + 日志**，
    /// 不重试不阻塞（spec: 回执投递失败不阻塞队列）。
    pub fn new<A, M>(vm: ActorRef<DialogVM>, me: ActorRef<A>, wrap: fn(Feedback) -> M) -> Self
    where
        A: Message<M>,
        M: Send + 'static,
    {
        struct CallerSink<A: app_core::kameo::Actor, M> {
            me: ActorRef<A>,
            wrap: fn(Feedback) -> M,
        }
        impl<A, M> crate::contract::DialogReplySink for CallerSink<A, M>
        where
            A: app_core::kameo::Actor + Message<M>,
            M: Send + 'static,
        {
            fn on_feedback(&self, fb: Feedback) {
                if let Err(err) = self.me.tell((self.wrap)(fb)).try_send() {
                    app_core::log::warn!("dialog: 回执投递失败 (发起方不可达), 丢弃: {err}");
                }
            }
        }
        let reply: ReplyPort = Arc::new(CallerSink { me, wrap });
        Self {
            vm,
            reply,
            pending: HashMap::new(),
        }
    }

    /// 发起一个弹框（spec「发起方经脚手架发起弹框」）。
    ///
    /// - 分配唯一 [`DialogId`]（design D8 进程级计数）、登记待答簿记；
    /// - **同键覆盖撤旧**：该键已有在途框 → 先送 `Show` 再撤旧（送达失败
    ///   则整笔静默失败、不留残簿记）；
    /// - `DialogVM` 不可达 → `None` + 日志留痕，不阻塞不 panic。
    ///
    /// `timeout` 对所有框型生效：需要反馈的框超时按默认值兜底回执；
    /// 通知框超时只关框出队、不铸回执（排队期间不计时，开框才起钟）。
    pub fn show(&mut self, key: K, spec: DialogSpec, timeout: Duration) -> Option<DialogId> {
        let id = DialogId::next();
        let show = Show {
            id,
            spec,
            timeout,
            reply: Arc::clone(&self.reply),
        };
        // 先送达再记账: 不可达 ⇒ 整笔静默失败, 不留残簿记 (spec)。
        if self.vm.tell(show).try_send().is_err() {
            app_core::log::warn!("dialog: DialogVM 不可达, 发起失败 (静默)");
            return None;
        }
        if let Some(old) = self.pending.insert(key, id) {
            // 同键覆盖撤旧: 旧框撤销; 其迟到回执由 `received` 对账丢弃
            // (spec: 已被撤销弹框的迟到回执 SHALL 被对账丢弃)。
            if self.vm.tell(Cancel(old)).try_send().is_err() {
                app_core::log::warn!("dialog: 同键撤旧投递失败: {old}");
            }
        }
        Some(id)
    }

    /// 对账回执：命中在途弹框 → 返回 `(业务键, 答复)` 并**一次性**出账；
    /// 对不上任何在途记录 → `None`（陈旧/迟到回执不触发业务执行）。
    pub fn received(&mut self, fb: &Feedback) -> Option<(K, Answer)> {
        let id = fb.id;
        // 按 id 反查业务键 (在途量 = 并发弹框数, 线性扫足够)。
        let key = self
            .pending
            .iter()
            .find(|entry| *entry.1 == id)
            .map(|(k, _)| (*k).clone())?;
        self.pending.remove(&key);
        Some((key, fb.answer.clone()))
    }

    /// 撤销该键的在途弹框（撤旧 / 发起方主动放弃）。已无在途 → `false`。
    pub fn cancel(&mut self, key: &K) -> bool {
        let Some(id) = self.pending.remove(key) else {
            return false;
        };
        if self.vm.tell(Cancel(id)).try_send().is_err() {
            app_core::log::warn!("dialog: 撤销投递失败: {id}");
            return false;
        }
        true
    }

    /// 簿记读口（测试/诊断：该键当前在途的弹框 id）。
    pub fn pending_id(&self, key: &K) -> Option<DialogId> {
        self.pending.get(key).copied()
    }

    /// 在途条数（测试/诊断）。
    pub fn pending_len(&self) -> usize {
        self.pending.len()
    }
}

#[cfg(test)]
#[path = "client_tests.rs"]
mod tests;
