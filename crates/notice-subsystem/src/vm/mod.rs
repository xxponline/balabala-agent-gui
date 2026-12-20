//! `NoticeVM` actor + 域句柄（change `add-notice-module` design D3/D4/D6）。
//!
//! **双通道队列**（D3）：`info`/`warning` 同一通道（同屏 [`INFO_WARNING_SLOTS`]
//! 槽）、`error` 独立通道（同屏 [`ERROR_SLOTS`] 槽）—— 各自 FIFO 排队等待、
//! **互不争位**（通道由级别唯一决定，契约上不存在"选通道"入口）；满位新条
//! 排队，队首出空位（超时或点击）即补位，**不丢任何通知**。
//!
//! **超时钟上屏才起算**（D4）：`present` 时 `spawn(sleep(timeout) →
//! self.tell(Timeout{id}))`；排队期间不计时（否则排队久的条目上屏即死）。
//! 默认 5s（info/warning）/ 10s（error），发起方可按条覆盖。
//!
//! **超时与点击同一出队口**：两者都走 [`NoticeVM::discharge`]，只差反馈
//! 种类（`Expired` vs `Clicked`）—— 队列推进不关心来源；反馈经发起方铸的
//! 反馈口送达，恰一次，投递失败即弃 + 日志、**绝不阻塞队列**。
//!
//! 起法（design D6）：纯内存域不登记服务注册表、无 crash 上报 ——
//! `mailbox::bounded` + `PreparedActor` + bin 共享 `handle.spawn`（无
//! supervision 链）；崩溃后句柄 `try_send` 即败（发起方静默失败 + 留日志，
//! spec「通知域不可达」）。

use std::collections::VecDeque;
use std::sync::Arc;
use std::time::Duration;

use app_core::kameo::actor::{Actor, ActorRef, PreparedActor};
use app_core::kameo::error::{Infallible, SendError};
use app_core::kameo::mailbox;
use app_core::kameo::message::{Context, Message};

use crate::contract::{
    Effect, NoticeFeedback, NoticeFeedbackKind, NoticeId, NoticeLevel, NoticePort, NoticeSpec,
    Show,
};
use crate::vm::shared::Shared;

/// 共享效果队列（actor 写、GUI 前台泵拉；VM 句柄内部输出通道）。
pub mod shared;

/// VM 信箱容量（有界 fail-fast，与既有域同口径；dialog 同款）。
pub const VM_MAILBOX_BOUND: usize = 64;

/// `info`/`warning` 通道同屏槽位（spec: 同屏最多呈现 4 条）。
pub const INFO_WARNING_SLOTS: usize = 4;

/// `error` 通道同屏槽位（spec: 同屏最多呈现 2 条）。
pub const ERROR_SLOTS: usize = 2;

/// 队列中的一格（上屏中或排队等待）。
struct Entry {
    id: NoticeId,
    spec: NoticeSpec,
    reply: NoticePort,
}

/// 单通道（design D3）：同屏槽位 + FIFO 等待队列。
struct Channel {
    /// 同屏容量。
    slots: usize,
    /// 上屏中（队首最先消亡）。
    on_screen: VecDeque<Entry>,
    /// 排队等待（队首出空位立即补位）。
    waiting: VecDeque<Entry>,
}

impl Channel {
    fn new(slots: usize) -> Self {
        Self {
            slots,
            on_screen: VecDeque::new(),
            waiting: VecDeque::new(),
        }
    }
}

/// 通道归属（**级别唯一决定** —— design Risks：契约上不存在"选通道"入口）。
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Lane {
    /// `info`/`warning` 共享通道。
    InfoWarning,
    /// `error` 独立通道。
    Error,
}

fn lane_of(level: NoticeLevel) -> Lane {
    match level {
        NoticeLevel::Error => Lane::Error,
        _ => Lane::InfoWarning,
    }
}

/// 提示条域 actor（**唯一写者**：一切可变状态只在本执行流上改）。
pub struct NoticeVM {
    /// 自身引用（上屏时 arm 超时钟用；`on_start` 注入）。
    me: ActorRef<Self>,
    /// 效果队列出口。
    shared: Arc<Shared>,
    /// `info`/`warning` 通道（4 槽）。
    info_warning: Channel,
    /// `error` 通道（2 槽）。
    error: Channel,
}

/// 超时自投消息（design D4；**仅 VM 内部** —— 不进跨边界词汇表）。
/// crate 内可见是为了测试能直接投（spec「排队不计时」的断言缝）。
pub(crate) struct Timeout(pub(crate) NoticeId);

/// 点击出槽（view → NoticeVM，tell）：与超时**同一出队口**，仅反馈种类
/// 不同（spec「点击与超时消亡 SHALL 走同一出队通路」）。
pub struct Click(pub NoticeId);

// ---------------- Actor ----------------

impl Actor for NoticeVM {
    type Args = Arc<Shared>;
    type Error = Infallible;

    async fn on_start(shared: Arc<Shared>, me: ActorRef<Self>) -> Result<Self, Self::Error> {
        Ok(Self {
            me,
            shared,
            info_warning: Channel::new(INFO_WARNING_SLOTS),
            error: Channel::new(ERROR_SLOTS),
        })
    }
}

impl NoticeVM {
    fn channel(&self, lane: Lane) -> &Channel {
        match lane {
            Lane::InfoWarning => &self.info_warning,
            Lane::Error => &self.error,
        }
    }

    fn channel_mut(&mut self, lane: Lane) -> &mut Channel {
        match lane {
            Lane::InfoWarning => &mut self.info_warning,
            Lane::Error => &mut self.error,
        }
    }

    /// 上屏：落 `Show` 效果 + **此刻** arm 超时钟（design D4 —— 排队不计时）。
    fn present(&mut self, entry: Entry) {
        let id = entry.id;
        let spec = entry.spec.clone();
        let timeout = entry.spec.timeout;
        self.shared.push(Effect::Show { id, spec });
        let lane = lane_of(entry.spec.level);
        self.channel_mut(lane).on_screen.push_back(entry);
        self.arm(id, timeout);
    }

    /// arm 超时钟：`spawn(sleep(timeout) → self.tell(Timeout{id}))`。
    fn arm(&self, id: NoticeId, timeout: Duration) {
        let me = self.me.clone();
        app_core::tokio::spawn(async move {
            app_core::tokio::time::sleep(timeout).await;
            // `try_send` + 有界重投，**不走 `send()`**：有界信箱上的自投会
            // 触发 app_core::kameo 的自死锁告警（误报 —— 本任务不是 actor 执行流），
            // 且禁止在 1-worker 运行时里同步等待。信箱瞬时满 → 短暂重投；
            // actor 已停 → 静默终止（不重试）。
            let mut retries = 0u32;
            loop {
                match me.tell(Timeout(id)).try_send() {
                    Ok(()) => break,
                    Err(SendError::MailboxFull(_)) if retries < 400 => {
                        retries += 1;
                        app_core::tokio::time::sleep(Duration::from_millis(5)).await;
                    }
                    Err(_) => break, // actor 已停: 自投随寿命终止
                }
            }
        });
    }

    /// 收一条发起：按级别入通道 —— 有空位即上屏，满位排队（spec「满位
    /// 时排队等待」）。
    fn accept(&mut self, entry: Entry) {
        let lane = lane_of(entry.spec.level);
        let full = self.channel(lane).on_screen.len() >= self.channel(lane).slots;
        if full {
            self.channel_mut(lane).waiting.push_back(entry);
        } else {
            self.present(entry);
        }
    }

    /// **唯一出队口**（design D4）：超时与点击都走这里，只差反馈种类。
    ///
    /// 1. 按 id 定位上屏中的那一格（查表落空 = 迟到/重复 → 静默丢弃）；
    /// 2. 出槽 → `Close` 效果；
    /// 3. 反馈口恰一次投递（失败即弃 + 日志，不阻塞队列）；
    /// 4. 同通道队首等待者立即补位（spec「出空位后立即补位上屏」）。
    fn discharge(&mut self, id: NoticeId, kind: NoticeFeedbackKind) {
        let Some(lane) = self.find_lane(id) else {
            return; // 不在屏上: 迟到/重复, 静默丢弃
        };
        let entry = {
            let ch = self.channel_mut(lane);
            let pos = ch
                .on_screen
                .iter()
                .position(|e| e.id == id)
                .expect("已定位在屏");
            ch.on_screen.remove(pos).expect("位置有效")
        };
        self.shared.push(Effect::Close { id });
        // 反馈口 = 发起方铸的"包一个 tell"; 投递失败在口内即弃 + 日志 ——
        // 这里**不等不重试**（spec: 反馈 SHALL NOT 影响队列推进）。
        app_core::contract::notice::NoticeReplySink::on_feedback(
            &*entry.reply,
            NoticeFeedback { id, kind },
        );
        self.promote(lane);
    }

    /// id → 所在通道（`discharge` 的定位读口；查表落空 = 不在屏上）。
    fn find_lane(&self, id: NoticeId) -> Option<Lane> {
        [Lane::InfoWarning, Lane::Error].into_iter().find(|lane| {
            self.channel(*lane)
                .on_screen
                .iter()
                .any(|e| e.id == id)
        })
    }

    /// 队首补位（队列推进与反馈种类无关）。
    fn promote(&mut self, lane: Lane) {
        let ch = self.channel_mut(lane);
        if ch.on_screen.len() >= ch.slots {
            return; // 不变量保护: 尚无空位不补
        }
        let next = ch.waiting.pop_front();
        if let Some(entry) = next {
            self.present(entry);
        }
    }
}


// ---------------- typed 消息处理 ----------------

/// 发起（client 脚手架 `notify`）：按级别入通道，满位排队。
impl Message<Show> for NoticeVM {
    type Reply = ();
    async fn handle(&mut self, msg: Show, _ctx: &mut Context<Self, Self::Reply>) -> Self::Reply {
        self.accept(Entry {
            id: msg.id,
            spec: msg.spec,
            reply: msg.reply,
        });
    }
}

/// 点击出槽（GUI overlay → 同一出队口，反馈 `Clicked`）。
impl Message<Click> for NoticeVM {
    type Reply = ();
    async fn handle(&mut self, msg: Click, _ctx: &mut Context<Self, Self::Reply>) -> Self::Reply {
        self.discharge(msg.0, NoticeFeedbackKind::Clicked);
    }
}

/// 超时自投（上屏才起的钟走完 → 同一出队口，反馈 `Expired`）。
impl Message<Timeout> for NoticeVM {
    type Reply = ();
    async fn handle(&mut self, msg: Timeout, _ctx: &mut Context<Self, Self::Reply>) -> Self::Reply {
        self.discharge(msg.0, NoticeFeedbackKind::Expired);
    }
}

// ---------------- 域句柄 + 起法 (design D6) ----------------

/// GUI 侧唯一入口（克隆廉价；装配期注入）：效果取件 + 点击回投。
#[derive(Clone)]
pub struct NoticeDomain {
    vm: ActorRef<NoticeVM>,
    shared: Arc<Shared>,
}

impl NoticeDomain {
    /// 起域 actor（唯一启动面；design D6 —— dialog 同款口径）：纯内存域
    /// 不登记服务注册表、无 crash 上报。
    ///
    /// 有界信箱 `PreparedActor` + bin 共享 `&handle` 裸 spawn（无
    /// supervision 链 ⇒ 自动 restart 结构上不存在；不建私有 runtime）。崩溃
    /// 后句柄 `try_send` 即败 → 发起方静默失败 + 留日志（spec「通知域
    /// 不可达」）。
    pub fn spawn(handle: &app_core::tokio::runtime::Handle) -> Self {
        let shared = Arc::new(Shared::default());
        let pair = mailbox::bounded::<NoticeVM>(VM_MAILBOX_BOUND);
        let prepared = PreparedActor::new(pair);
        let actor_ref = prepared.actor_ref().clone();
        let run_shared = shared.clone();
        handle.spawn(async move {
            // 崩溃随任务寿命终止（无登记件上报 —— 纯内存域）
            let _ = prepared.run(run_shared).await;
        });
        NoticeDomain {
            vm: actor_ref,
            shared,
        }
    }

    /// VM 句柄（脚手架 `NoticeClient::new` 要它；测试直投消息也用它）。
    pub fn vm(&self) -> ActorRef<NoticeVM> {
        self.vm.clone()
    }

    /// 取件效果（`notice_wake` 前台泵每拍调用；取空即走）。
    pub fn take_effects(&self) -> Vec<Effect> {
        self.shared.take_effects()
    }

    /// 积压条数（测试/诊断：断言"已入队、泵未走"的相位）。
    pub fn pending_effects(&self) -> usize {
        self.shared.pending()
    }

    /// 窥视效果队列（测试读口，**非破坏**）：与 [`Self::take_effects`] 同源
    /// 但不取走 —— 泵照常消费。
    pub fn peek_effects(&self) -> Vec<Effect> {
        self.shared.peek()
    }

    /// 点击回投（overlay 提示条点击 → 出槽 + `Clicked` 反馈）。
    /// 返回 `false` = 投递即败（VM 信箱满 / 已停）。
    pub fn click(&self, id: NoticeId) -> bool {
        self.vm.tell(Click(id)).try_send().is_ok()
    }
}

impl app_core::contract::notice::NoticeVm for NoticeDomain {
    fn show(
        &self,
        id: NoticeId,
        spec: NoticeSpec,
        reply: std::sync::Arc<dyn app_core::contract::notice::NoticeReplySink>,
    ) -> bool {
        let show = Show { id, spec, reply };
        match self.vm.tell(show).try_send() {
            Ok(()) => true,
            Err(err) => {
                app_core::log::warn!("notice: NoticeVM 不可达, 发起失败 (静默): {err}");
                false
            }
        }
    }

    fn click(&self, id: NoticeId) -> bool {
        NoticeDomain::click(self, id)
    }

    fn take_effects(&self) -> Vec<Effect> {
        NoticeDomain::take_effects(self)
    }
}

#[cfg(test)]
#[path = "tests.rs"]
mod tests;
