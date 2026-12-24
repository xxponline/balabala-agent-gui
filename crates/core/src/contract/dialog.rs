//! `dialog` 域契约（阶段 A 迁移）：弹框词汇 + 端口 trait + `Effect`。
//!
//! 端口形态：
//! - [`DialogReplySink`]：回执口（命名 trait，取代 `Arc<dyn Fn>` 闭包）；
//! - [`DialogVm`]：VM 端口（tell 形，仅表受理 + 效果取件）。

use serde::{Deserialize, Serialize};
use std::any::Any;
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::Duration;

/// 通知框默认超时时长（change `retire-notice-merge-dialog` design D5：
/// 失败连发时串行弹框不得堆积待关 —— 呈现即起钟、超时关框出队）。
///
/// 8s 取「可读完两行文案的下限余量」：发起点无人认领回执，过长 = 遮挡、
/// 过短 = 看不清文案。**可被发起点覆盖**（`Show.timeout` 是逐次指定的
/// 时限，本常量只是统一默认值）；失败文案同步 `log::info!` 镜像留档。
/// spec 层不锁死时限（时限 = 发起时指定）。
pub const NOTICE_TIMEOUT: Duration = Duration::from_secs(8);

// ---------- 身份 ----------

/// 弹框标识（design D8：进程级 `AtomicU64` 分配 —— 多发起方 client 共享
/// 计数，避免各自计数撞 id 造成对账错配）。
#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug, PartialOrd, Ord, Serialize, Deserialize)]
pub struct DialogId(pub u64);

/// 进程级 id 计数（design D8：**唯一**分配点，所有 client 共享）。
static NEXT_DIALOG_ID: AtomicU64 = AtomicU64::new(1);

impl DialogId {
    /// 分配下一个进程级唯一弹框标识（首个 = 1）。
    pub fn next() -> Self {
        DialogId(NEXT_DIALOG_ID.fetch_add(1, Ordering::Relaxed))
    }
}

impl std::fmt::Display for DialogId {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "dialog#{}", self.0)
    }
}

// ---------- 规格与答复 ----------

/// 单选弹框的选项（change `iterate-handoff-forward-dialog` 2.1）：
/// `label` 展示、`id` 隐藏并随确认回执返回。
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct DialogOption {
    /// 不显示的标识（发起方对账/业务寻址用）。
    pub id: String,
    /// 呈现给用户的展示文本。
    pub label: String,
}

/// 弹框规格（呈现词汇；`NoticeError` = 无需反馈的错误通知框）。
///
/// **默认反馈分散在两处**：`Confirm.default` 是发起时指定的布尔值（取消/
/// 超时的回执值）；`Input.prefill` 只是输入框的初始文本，**不是**回执值 ——
/// 输入框的默认反馈结构固定为 `{Cancel, None}`；单选框的默认反馈固定为
/// `{Cancel, None}`（见 [`DialogSpec::default_answer`]）。
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum DialogSpec {
    /// 确认框：明确的确认/取消两键（design D6：结构上保证必须给答案）。
    Confirm {
        title: String,
        message: String,
        /// 取消 / 超时的默认回执值。
        default: bool,
    },
    /// 输入框：提交 = `{Confirm, Some(文本)}`，取消/超时 = `{Cancel, None}`。
    Input {
        title: String,
        message: String,
        /// 输入框初始预填文本（仅呈现用，不作回执值）。
        prefill: String,
    },
    /// 单选框（change `iterate-handoff-forward-dialog` 2.1）：一列单选项
    /// （展示 label、隐藏 id），底部确认/取消；确认 = `{Confirm, Some(id)}`
    /// （未选中时确认不生效），取消/关闭/超时 = `{Cancel, None}`。
    Select {
        title: String,
        message: String,
        options: Vec<DialogOption>,
    },
    /// 错误通知框（级别由变体名承担 —— dialog 只剩错误级一型）：
    /// **无回执**；呈现时起超时钟，超时关框出队、不铸回执（spec: 通知框无回执
    /// —— 用户关闭与超时出队不可区分），出队后立即呈现下一个。
    NoticeError { title: String, message: String },
}

impl DialogSpec {
    /// 框标题（GUI 渲染用）。
    pub fn title(&self) -> &str {
        match self {
            DialogSpec::Confirm { title, .. }
            | DialogSpec::Input { title, .. }
            | DialogSpec::Select { title, .. }
            | DialogSpec::NoticeError { title, .. } => title,
        }
    }

    /// 框正文（GUI 渲染用）。
    pub fn message(&self) -> &str {
        match self {
            DialogSpec::Confirm { message, .. }
            | DialogSpec::Input { message, .. }
            | DialogSpec::Select { message, .. }
            | DialogSpec::NoticeError { message, .. } => message,
        }
    }

    /// 单选框选项（非单选框 = `None`）。
    pub fn options(&self) -> Option<&[DialogOption]> {
        match self {
            DialogSpec::Select { options, .. } => Some(options),
            _ => None,
        }
    }

    /// 是否需要反馈（`NoticeError` = 否 —— 无回执；超时对它同样生效，
    /// 但只关框出队、不铸回执）。
    pub fn needs_feedback(&self) -> bool {
        !matches!(self, DialogSpec::NoticeError { .. })
    }

    /// 该框型的默认反馈（`NoticeError` = `None`）。
    ///
    /// 超时兜底与"取消/X"都走它 —— 两者对发起方不可区分（spec）。确认框取
    /// 发起时指定的布尔值；输入框与单选框固定 `{Cancel, None}`（`prefill`
    /// 不是回执值）。
    pub fn default_answer(&self) -> Option<Answer> {
        match self {
            DialogSpec::Confirm { default, .. } => Some(Answer::Confirm(*default)),
            DialogSpec::Input { .. } => Some(Answer::Input {
                decision: InputDecision::Cancel,
                value: None,
            }),
            DialogSpec::Select { .. } => Some(Answer::Select {
                decision: InputDecision::Cancel,
                id: None,
            }),
            DialogSpec::NoticeError { .. } => None,
        }
    }
}

/// 输入框回执的判决位（spec: 回执携带判决位与可选文本）。
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum InputDecision {
    /// 用户点了确认（可能提交空文本 = `value: None`）。
    Confirm,
    /// 用户点了取消/关框，或超时兜底。
    Cancel,
}

/// 答复值（design D10：`Answer(Confirm|Input|Select)`）。
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Answer {
    /// 确认框答复。
    Confirm(bool),
    /// 输入框答复：判决位 + 可选文本（空提交/取消为 `None`）。
    Input {
        decision: InputDecision,
        value: Option<String>,
    },
    /// 单选框答复（change `iterate-handoff-forward-dialog` 2.1）：判决位 +
    /// 选中项的隐藏标识（确认必带 `Some(id)`；取消/超时 = `{Cancel, None}`）。
    Select {
        decision: InputDecision,
        id: Option<String>,
    },
}

/// 点名某个弹框的答复 —— **双向同型**（见模块文档）。
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Feedback {
    /// 目标弹框。
    pub id: DialogId,
    /// 答复值。
    pub answer: Answer,
}

// ---------- 端口 trait（阶段 A 定案：命名 trait，取代闭包通道） ----------

/// 回执口（DialogVM 裁决后把 [`Feedback`] 交回发起方的命名端口）。
pub trait DialogReplySink: Send + Sync + 'static {
    fn on_feedback(&self, fb: Feedback);
}

/// 闭包 → 命名端口的便捷适配（测试/内部转换用）。
pub struct FnReplySink<F: Fn(Feedback) + Send + Sync + 'static>(pub F);
impl<F: Fn(Feedback) + Send + Sync + 'static> DialogReplySink for FnReplySink<F> {
    fn on_feedback(&self, fb: Feedback) {
        (self.0)(fb)
    }
}

/// VM 端口（tell 形：仅表受理/拒绝入队；效果出 = [`DialogVm::take_effects`]）。
pub trait DialogVm: Send + Sync + Any + 'static {
    /// 发起弹框（`reply` 在裁决时被调用一次；`NoticeError` 忽略回执）。
    fn show(
        &self,
        id: DialogId,
        spec: DialogSpec,
        timeout: Duration,
        reply: Arc<dyn DialogReplySink>,
    ) -> bool;
    /// 撤销 / 关闭（无回执）。
    fn cancel(&self, id: DialogId) -> bool;
    /// 用户答复（GUI → VM）。
    fn answer(&self, id: DialogId, answer: Answer) -> bool;
    /// 取效果（VM → GUI 共享效果队列）。
    fn take_effects(&self) -> Vec<Effect>;
}

/// 效果（DialogVM → 共享效果队列；GUI 前台泵取件执行，服务侧零面板触碰）。
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Effect {
    /// 开框：携带规格供 overlay 渲染（含 `Input` 预填默认值）。
    Open { id: DialogId, spec: DialogSpec },
    /// 关框：泵按 id 关（迟到的 Close 不误关新框）。
    Close { id: DialogId },
}

/// 发起方内嵌对话脚手架（`K` = 发起方业务键，永不跨边界）。
///
/// 阶段 B 从 `dialog-subsystem::client::DialogClient` 的 kameo 版迁入 core
/// 端口面：`vm: Arc<dyn DialogVm>` + 发起方回执口 `Arc<dyn DialogReplySink>`；
/// agent / missive 经各自 actor 的 reply sink 使用同一份待答簿记与对账逻辑。
pub struct DialogClient<K> {
    vm: Arc<dyn DialogVm>,
    reply: Arc<dyn DialogReplySink>,
    pending: std::collections::HashMap<K, DialogId>,
}

impl<K> DialogClient<K>
where
    K: Eq + std::hash::Hash + Clone,
{
    /// 构造脚手架（`reply` = 发起方回执口，裁决时投回发起方 mailbox）。
    pub fn new(vm: Arc<dyn DialogVm>, reply: Arc<dyn DialogReplySink>) -> Self {
        Self {
            vm,
            reply,
            pending: std::collections::HashMap::new(),
        }
    }

    /// 发起一个弹框；同键覆盖撤旧；VM 不可达 → `None` + 日志留痕。
    pub fn show(
        &mut self,
        key: K,
        spec: DialogSpec,
        timeout: std::time::Duration,
    ) -> Option<DialogId> {
        let id = DialogId::next();
        // 先送达再记账: 不可达 ⇒ 整笔静默失败, 不留残簿记。
        if !self.vm.show(id, spec, timeout, Arc::clone(&self.reply)) {
            crate::log::warn!("dialog: DialogVM 不可达, 发起失败 (静默)");
            return None;
        }
        if let Some(old) = self.pending.insert(key, id) {
            if !self.vm.cancel(old) {
                crate::log::warn!("dialog: 同键撤旧投递失败: {old}");
            }
        }
        Some(id)
    }

    /// 对账回执：命中在途弹框 → 返回 `(业务键, 答复)` 并一次性出账；
    /// 陈旧/迟到回执 → `None`。
    pub fn received(&mut self, fb: &Feedback) -> Option<(K, Answer)> {
        let id = fb.id;
        let key = self
            .pending
            .iter()
            .find(|entry| *entry.1 == id)
            .map(|(k, _)| (*k).clone())?;
        self.pending.remove(&key);
        Some((key, fb.answer.clone()))
    }

    /// 撤销该键的在途弹框；已无在途 → `false`。
    pub fn cancel(&mut self, key: &K) -> bool {
        let Some(id) = self.pending.remove(key) else {
            return false;
        };
        if !self.vm.cancel(id) {
            crate::log::warn!("dialog: 撤销投递失败: {id}");
            return false;
        }
        true
    }

    /// 簿记读口（测试/诊断）。
    pub fn pending_id(&self, key: &K) -> Option<DialogId> {
        self.pending.get(key).copied()
    }

    /// 在途条数（测试/诊断）。
    pub fn pending_len(&self) -> usize {
        self.pending.len()
    }
}

/// dialog VM 端口键（`Arc<dyn DialogVm>`）。
pub const DIALOG_VM_KEY: crate::skeleton::PortKey<dyn DialogVm> =
    crate::skeleton::PortKey::new("dialog.vm");

#[cfg(test)]
mod tests {
    use super::*;

    /// task 1.2：id 跨 client 共享计数唯一（design D8 —— 两个"client"各自
    /// 连续取号，全局不撞；撞号会让对账错配）。
    #[test]
    fn ids_are_unique_across_clients() {
        // 模拟两个互不相识的发起方 client 连续分配。
        let client_a: Vec<DialogId> = (0..8).map(|_| DialogId::next()).collect();
        let client_b: Vec<DialogId> = (0..8).map(|_| DialogId::next()).collect();
        let mut all: Vec<u64> = client_a
            .iter()
            .chain(client_b.iter())
            .map(|id| id.0)
            .collect();
        let before = all.len();
        all.sort_unstable();
        all.dedup();
        assert_eq!(all.len(), before, "16 个 id 互不相同 (跨 client 共享计数)");
        assert!(
            client_a.iter().all(|id| !client_b.contains(id)),
            "两 client 不撞号"
        );
    }

    /// task 1.3：类型形状符合 spec「跨边界词汇最小集」—— 四型规格、
    /// 两值答复、通知框无默认值（穷举 match = 新增变体在此编译失败）。
    #[test]
    fn vocabulary_shape_matches_minimal_set() {
        let confirm = DialogSpec::Confirm {
            title: "t".into(),
            message: "m".into(),
            default: false,
        };
        let input = DialogSpec::Input {
            title: "t".into(),
            message: "m".into(),
            prefill: "orig".into(),
        };
        let select = DialogSpec::Select {
            title: "t".into(),
            message: "m".into(),
            options: vec![DialogOption {
                id: "hidden-1".into(),
                label: "选项一".into(),
            }],
        };
        let notice = DialogSpec::NoticeError {
            title: "t".into(),
            message: "m".into(),
        };

        // 四型齐备: needs_feedback 只有 NoticeError 为否。
        assert!(confirm.needs_feedback() && input.needs_feedback() && select.needs_feedback());
        assert!(!notice.needs_feedback(), "通知框无回执无超时");
        assert_eq!(
            select.options().map(|o| o[0].label.as_str()),
            Some("选项一"),
            "单选项读口"
        );

        // 默认反馈: 确认框取发起时指定; 输入框固定 {Cancel, None}（prefill 不是回执值）；通知框无。
        assert_eq!(confirm.default_answer(), Some(Answer::Confirm(false)));
        assert_eq!(
            input.default_answer(),
            Some(Answer::Input {
                decision: InputDecision::Cancel,
                value: None,
            }),
            "输入框默认反馈是 {{取消, 无文本}}，不回传预填文本 prefill"
        );
        assert_eq!(
            select.default_answer(),
            Some(Answer::Select {
                decision: InputDecision::Cancel,
                id: None,
            }),
            "单选框默认反馈是 {{取消, 无标识}}"
        );
        assert_eq!(notice.default_answer(), None, "通知框无默认值");

        // Answer 穷举 (Confirm|Input|Select) —— 加变体在此编译失败；判决位两态。
        let answers = [
            Answer::Confirm(true),
            Answer::Input {
                decision: InputDecision::Confirm,
                value: Some("x".into()),
            },
            Answer::Input {
                decision: InputDecision::Cancel,
                value: None,
            },
            Answer::Select {
                decision: InputDecision::Confirm,
                id: Some("hidden-1".into()),
            },
            Answer::Select {
                decision: InputDecision::Cancel,
                id: None,
            },
        ];
        for a in answers {
            match a {
                Answer::Confirm(_) | Answer::Input { .. } | Answer::Select { .. } => {}
            }
        }
        for d in [InputDecision::Confirm, InputDecision::Cancel] {
            match d {
                InputDecision::Confirm | InputDecision::Cancel => {}
            }
        }

        // 规格取词面 (GUI 渲染读口)。
        assert_eq!(confirm.title(), "t");
        assert_eq!(input.message(), "m");
        assert_eq!(select.title(), "t");
        assert_eq!(select.message(), "m");
        assert_eq!(notice.title(), "t");
        assert_eq!(notice.message(), "m");

        // Effect 穷举 (Open|Close) —— 加变体在此编译失败。
        let effects = [
            Effect::Open {
                id: DialogId(1),
                spec: notice.clone(),
            },
            Effect::Close { id: DialogId(1) },
        ];
        for e in effects {
            match e {
                Effect::Open { id, spec } => {
                    assert_eq!(id.0, 1);
                    assert_eq!(spec, notice);
                }
                Effect::Close { id } => assert_eq!(id.0, 1),
            }
        }

        // Feedback 点名弹框 + 答复 (双向同型)。
        let fb = Feedback {
            id: DialogId(7),
            answer: Answer::Confirm(true),
        };
        assert_eq!(fb.id.0, 7);
    }

    /// 回执口是命名 trait 端口（闭包经 `FnReplySink` 适配）。
    #[test]
    fn reply_port_is_named_trait_sink() {
        let hits = std::sync::Arc::new(std::sync::Mutex::new(0usize));
        let h = hits.clone();
        let port: Arc<dyn DialogReplySink> = Arc::new(FnReplySink(move |_fb: Feedback| {
            *h.lock().expect("port") += 1;
        }));
        port.on_feedback(Feedback {
            id: DialogId(3),
            answer: Answer::Input {
                decision: InputDecision::Confirm,
                value: Some("v".into()),
            },
        });
        assert_eq!(*hits.lock().expect("port"), 1, "回执口可调用");
    }
}
