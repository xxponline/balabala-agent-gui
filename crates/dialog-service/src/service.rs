//! `DialogVM` actor + 直起面 + GUI 句柄（change `add-dialog-module`
//! design D3/D4/D7/D9）。
//!
//! **排队串行**（D7）：单队列、队首才开框，同时至多一框 —— 与既有
//! `dialog_op` 单槽纪律一致。
//!
//! **超时 = sleep 自投消息 + pending 查表裁决单赢家**（D3）：开框时
//! `spawn(sleep(timeout) → self.tell(Timeout{id}))`；人答（GUI tell
//! [`Feedback`]）与超时都成普通消息，actor 串行处理天然无共享竞态 ——
//! 先到者赢（关框效果 + 回执 + 出队开下一框），后到者查表落空静默丢弃。
//!
//! **超时钟在开框时起，不在发起时起**（D4）：排队等待不计时，否则用户会
//! 收到一个从未见过的框的默认反馈（spec: 弹框在队列中等待期间 SHALL NOT
//! 启动超时时钟）。
//!
//! **回执 = 回执口**（D1 形态 1）：[`Show`] 携带发起方铸好的
//! [`ReplyPort`](crate::contract::ReplyPort)，VM 裁决后调用它 —— 投递失败
//! 由口内 `try_send` 即弃 + 日志，**绝不阻塞队列**（Risks [1]：1-worker
//! 运行时内禁止同步等待 / `block_on`）。
//!
//! 装配同域范本（D9）：`mailbox::bounded` + `PreparedActor` + 裸
//! `handle.spawn`（无 supervision 链），crash → `log::error` + `on_crash`
//! **只上报不拉起**。

use std::collections::VecDeque;
use std::sync::Arc;
use std::time::Duration;

use kameo::actor::{Actor, ActorRef, PreparedActor};
use kameo::error::{ActorStopReason, Infallible, SendError};
use kameo::mailbox;
use kameo::message::{Context, Message};

use crate::contract::{
    Answer, Cancel, DialogId, DialogSpec, Effect, Feedback, ReplyPort, Show,
};
use crate::shared::Shared;

/// VM 信箱容量（有界 fail-fast，与既有域同口径）。
pub const SERVICE_MAILBOX_BOUND: usize = 64;

/// 队列中的一格（开框或排队中）。
struct Entry {
    id: DialogId,
    spec: DialogSpec,
    timeout: Duration,
    reply: ReplyPort,
}

/// 弹框域 actor（**唯一写者**：一切可变状态只在本执行流上改）。
pub struct DialogVM {
    /// 自身引用（开框时 arm 超时钟用；`on_start` 注入）。
    me: ActorRef<Self>,
    /// 效果队列出口。
    shared: Arc<Shared>,
    /// 当前呈现中的弹框（同时至多一框，design D7 单槽）。
    open: Option<Entry>,
    /// 排队中（队首才开框）。
    queue: VecDeque<Entry>,
}

/// 超时自投消息（design D3；**仅 VM 内部** —— 不进跨边界词汇表）。
/// crate 内可见是为了测试能直接投（spec「排队期间不计时」的断言缝）。
pub(crate) struct Timeout(pub(crate) DialogId);

// ---------------- Actor ----------------

impl Actor for DialogVM {
    type Args = Arc<Shared>;
    type Error = Infallible;

    async fn on_start(shared: Arc<Shared>, me: ActorRef<Self>) -> Result<Self, Self::Error> {
        Ok(Self {
            me,
            shared,
            open: None,
            queue: VecDeque::new(),
        })
    }
}

impl DialogVM {
    /// 开框：落 `Open` 效果 + **此刻** arm 超时钟（design D4/D7）。
    fn open_now(&mut self, entry: Entry) {
        self.shared.push(Effect::Open {
            id: entry.id,
            spec: entry.spec.clone(),
        });
        if entry.spec.needs_feedback() {
            // design D3: spawn(sleep(timeout) → self.tell(Timeout{id}))。
            // 起在**开框时**而非发起时 —— 排队期间不计时。
            let me = self.me.clone();
            let id = entry.id;
            let timeout = entry.timeout;
            tokio::spawn(async move {
                tokio::time::sleep(timeout).await;
                // `try_send` + 有界重投，**不走 `send()`**：有界信箱上的
                // 自投会触发 kameo 的自死锁告警（误报 —— 本任务不是 actor
                // 执行流），且 Risks [1] 禁止在 1-worker 运行时里同步等待。
                // 信箱瞬时满 → 短暂重投；actor 已停 → 静默终止（不重试）。
                let mut retries = 0u32;
                loop {
                    match me.tell(Timeout(id)).try_send() {
                        Ok(()) => break,
                        Err(SendError::MailboxFull(_)) if retries < 400 => {
                            retries += 1;
                            tokio::time::sleep(Duration::from_millis(5)).await;
                        }
                        Err(_) => break, // actor 已停: 自投随寿命终止
                    }
                }
            });
        }
        self.open = Some(entry);
    }

    /// 队首出队开框（`open` 必须为空 —— 单槽不变量）。
    fn open_next(&mut self) {
        debug_assert!(self.open.is_none(), "单槽不变量: 开着时不得出队");
        if let Some(next) = self.queue.pop_front() {
            self.open_now(next);
        }
    }

    /// 取走**正呈现**的这一格（id 对不上 = 迟到/输家 → 归位并返回 `None`）。
    ///
    /// 这就是 design D3 的"pending 查表"：只有开框中的那一格可被裁决，
    /// 排队中/已裁决的 id 一律查表落空（spec「排队期间不计时」「迟到者
    /// 零动作」的判据）。
    fn take_open(&mut self, id: DialogId) -> Option<Entry> {
        let open = self.open.take()?;
        if open.id != id {
            self.open = Some(open); // 不是它: 归位, 静默丢弃来件
            return None;
        }
        Some(open)
    }

    /// 裁决单赢家：Close 效果 + 回执（可无）+ 出队开下一框。
    ///
    /// `answer = None` 表示无回执（通知框 dismiss / 撤旧）。
    fn resolve(&mut self, id: DialogId, answer: Option<Answer>) {
        let Some(entry) = self.take_open(id) else {
            return; // 输家/迟到: 查表落空, 静默丢弃 (spec)
        };
        self.shared.push(Effect::Close { id: entry.id });
        if let Some(answer) = answer {
            // 回执口 = 发起方铸的"包一个 tell"; 投递失败在口内即弃 + 日志,
            // 这里**不等不重试** —— 队列照常推进 (spec: 不阻塞队列)。
            (entry.reply)(Feedback {
                id: entry.id,
                answer,
            });
        }
        self.open_next();
    }
}

// ---------------- typed 消息处理 ----------------

/// 发起（client 脚手架 `show`）：队首空则开框，否则排队。
impl Message<Show> for DialogVM {
    type Reply = ();
    async fn handle(&mut self, msg: Show, _ctx: &mut Context<Self, Self::Reply>) -> Self::Reply {
        let entry = Entry {
            id: msg.id,
            spec: msg.spec,
            timeout: msg.timeout,
            reply: msg.reply,
        };
        if self.open.is_none() {
            // 不变量: 单槽空 ⇒ 队列空 (出队即开, 见 open_next)
            self.open_now(entry);
        } else {
            self.queue.push_back(entry); // 排队串行: 队首产生结果前不开下一个
        }
    }
}

/// 人答（GUI overlay 确认/提交/取消键 → 送默认值经同一回执, design D6）。
impl Message<Feedback> for DialogVM {
    type Reply = ();
    async fn handle(&mut self, msg: Feedback, _ctx: &mut Context<Self, Self::Reply>) -> Self::Reply {
        self.resolve(msg.id, Some(msg.answer));
    }
}

/// 超时自投（design D3；先到者赢, 后到者查表落空）。
impl Message<Timeout> for DialogVM {
    type Reply = ();
    async fn handle(&mut self, msg: Timeout, _ctx: &mut Context<Self, Self::Reply>) -> Self::Reply {
        // 超时兜底按**发起时指定的默认值**回执 —— 与人工选默认值不可区分。
        let answer = self
            .open
            .as_ref()
            .filter(|e| e.id == msg.0)
            .and_then(|e| e.spec.default_answer());
        self.resolve(msg.0, answer);
    }
}

/// 撤销/关闭（client 撤旧、通知框 dismiss）—— **无回执**（task 2.4）。
///
/// 排队中被撤 = 静默移除（从未开框 ⇒ 无 `Close` 效果）；开框中被撤 = 落
/// `Close` 效果 + 出队开下一框。未知 id 静默丢弃。
impl Message<Cancel> for DialogVM {
    type Reply = ();
    async fn handle(&mut self, msg: Cancel, _ctx: &mut Context<Self, Self::Reply>) -> Self::Reply {
        let Cancel(id) = msg;
        if self.take_open(id).is_some() {
            self.shared.push(Effect::Close { id });
            self.open_next();
            return;
        }
        if let Some(pos) = self.queue.iter().position(|e| e.id == id) {
            self.queue.remove(pos);
        }
        // 未知 id: 静默丢弃
    }
}

// ---------------- 直起面 (design D9) ----------------

/// GUI 侧唯一入口（克隆廉价；装配期注入）：效果取件 + 答复回投。
#[derive(Clone)]
pub struct DialogDomain {
    vm: ActorRef<DialogVM>,
    shared: Arc<Shared>,
}

impl DialogDomain {
    /// VM 句柄（脚手架 `DialogClient::new` 要它；测试直投消息也用它）。
    pub fn vm(&self) -> ActorRef<DialogVM> {
        self.vm.clone()
    }

    /// 取件效果（`dialog_wake` 前台泵每拍调用；取空即走）。
    pub fn take_effects(&self) -> Vec<Effect> {
        self.shared.take_effects()
    }

    /// 积压条数（测试/诊断：断言"已入队、泵未走"的相位）。
    pub fn pending_effects(&self) -> usize {
        self.shared.pending()
    }

    /// 人答回投（overlay 确认/提交/**取消**键 —— 取消送 default 值,
    /// design D6）。返回 `false` = 投递即败（VM 信箱满 / 已停）。
    pub fn answer(&self, id: DialogId, answer: Answer) -> bool {
        self.vm.tell(Feedback { id, answer }).try_send().is_ok()
    }

    /// 关闭且**无回执**（通知框 dismiss / 宿主撤旧）。返回 `false` 同上。
    pub fn cancel(&self, id: DialogId) -> bool {
        self.vm.tell(Cancel(id)).try_send().is_ok()
    }
}

/// 直起（design D9）：唯一起动面。
///
/// - 有界信箱 `PreparedActor` + 裸 `handle.spawn`（无 supervision 链 ⇒
///   自动 restart 结构上不存在，与既有六域同款纪律）；
/// - **crash 监视随 spawn 走**：`Panicked`/任务级 panic → `log::error`
///   留痕 + `on_crash()`（登记件落 `error` —— **只上报不拉起**）；
/// - 正常停止（kill/stop）与运行时取消（关窗）零动作。
pub fn spawn_service(
    handle: &tokio::runtime::Handle,
    on_crash: impl FnOnce() + Send + 'static,
) -> Result<DialogDomain, String> {
    let shared = Arc::new(Shared::default());
    let pair = mailbox::bounded::<DialogVM>(SERVICE_MAILBOX_BOUND);
    let prepared = PreparedActor::new(pair);
    let actor_ref = prepared.actor_ref().clone();
    let run_shared = shared.clone();
    handle.spawn(async move {
        let outcome = match prepared.run(run_shared).await {
            Ok((_, ActorStopReason::Panicked(err))) => Some(err),
            Err(err) if err.is_panic() => Some(err),
            _ => None, // 正常停 (kill/stop) / 运行时取消 (关窗) —— 零动作
        };
        if let Some(err) = outcome {
            let detail = err
                .with_str(str::to_string)
                .unwrap_or_else(|| format!("actor stopped: {:?}", err.reason()));
            log::error!("dialog actor 异常终止: {detail}"); // 日志留痕 (spec: Crash)
            on_crash(); // 登记件落 error —— 只上报不拉起 (D9)
        }
    });
    Ok(DialogDomain { vm: actor_ref, shared })
}

/// 崩溃注入钉（task 2.5）：往 actor 执行流投一条**必炸**消息 —— panic 在
/// actor 任务内发生，验证直起壳只上报不拉起。仅测试编译，正常边零生产表面。
#[cfg(test)]
pub(crate) struct CrashProbe;

#[cfg(test)]
impl Message<CrashProbe> for DialogVM {
    type Reply = ();
    async fn handle(
        &mut self,
        _msg: CrashProbe,
        _ctx: &mut Context<Self, Self::Reply>,
    ) -> Self::Reply {
        panic!("dialog actor crash injection (task 2.5)");
    }
}

#[cfg(test)]
#[path = "service_tests.rs"]
mod tests;
