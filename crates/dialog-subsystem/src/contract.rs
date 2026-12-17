//! 跨边界词汇最小集（change `add-dialog-module` design D10）。
//!
//! **本模块只放词汇，不放业务**：`DlgKey`（发起方业务键）与任何执行逻辑
//! 永不出发起方 crate —— 本 crate 只认 `DialogId` 与 `DialogSpec`。
//!
//! 词汇清单（design D10 的"仅"）：
//!
//! | 词汇 | 方向 | 形态 |
//! |---|---|---|
//! | [`DialogSpec`] `Confirm\|Input\|Select\|Notice` | 发起 → VM → GUI | 弹框规格（含预填文本 / 确认框默认值 / 单选项 / 通知级别） |
//! | [`Answer`] `Confirm\|Input\|Select` | 载荷 | 答复值（输入框带判决位与可选文本；单选框带判决位与隐藏标识） |
//! | [`Feedback`] `{id, answer}` | GUI → VM（人答）**与** VM → 发起方（回执），**双向同型** | 点名弹框的答复 |
//! | [`DialogId`] | 全链路 | 进程级唯一弹框标识 |
//! | [`Show`] / [`Cancel`] | 发起方/GUI → VM | 发起 / 撤销（无回执） |
//! | [`Effect`] `Open\|Close` | VM → GUI（共享效果队列） | 开框 / 关框 |
//!
//! **双向同型注记**：[`Feedback`] 既是 GUI 投给 VM 的人答，也是 VM 经回执口
//! 投给发起方的回执（design D1）。「取消/关框/超时 = 该框型的默认反馈」走
//! 同一 `default_answer()` 通路 —— 「取消与超时不可区分」在类型层面成立；但
//! 输入框的回执带判决位（[`InputDecision`]），发起方能区分「确认」与「取消」，
//! 只是分不清「人工取消」与「超时」。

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
#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug, PartialOrd, Ord)]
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

/// 通知框的消息级别（change `iterate-handoff-forward-dialog` 2.1）：
/// 供呈现面区分信息 / 警告 / 错误；不改变无回执与超时自动关闭语义。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum MessageLevel {
    Info,
    Warning,
    Error,
}

impl MessageLevel {
    /// 级别的词面（呈现与测试读口）：`info` / `warning` / `error`。
    pub fn as_str(&self) -> &'static str {
        match self {
            MessageLevel::Info => "info",
            MessageLevel::Warning => "warning",
            MessageLevel::Error => "error",
        }
    }
}

/// 单选弹框的选项（change `iterate-handoff-forward-dialog` 2.1）：
/// `label` 展示、`id` 隐藏并随确认回执返回。
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DialogOption {
    /// 不显示的标识（发起方对账/业务寻址用）。
    pub id: String,
    /// 呈现给用户的展示文本。
    pub label: String,
}

/// 弹框规格（呈现词汇；`Notice` = 无需反馈的通知框）。
///
/// **默认反馈分散在两处**：`Confirm.default` 是发起时指定的布尔值（取消/
/// 超时的回执值）；`Input.prefill` 只是输入框的初始文本，**不是**回执值 ——
/// 输入框的默认反馈结构固定为 `{Cancel, None}`；单选框的默认反馈固定为
/// `{Cancel, None}`（见 [`DialogSpec::default_answer`]）。
#[derive(Clone, Debug, PartialEq, Eq)]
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
    /// 通知框：带消息级别，**无回执**；呈现时起超时钟，超时关框出队、
    /// 不铸回执（spec: 通知框无回执 —— 用户关闭与超时出队不可区分），
    /// 出队后立即呈现下一个。
    Notice {
        level: MessageLevel,
        title: String,
        message: String,
    },
}

impl DialogSpec {
    /// 框标题（GUI 渲染用）。
    pub fn title(&self) -> &str {
        match self {
            DialogSpec::Confirm { title, .. }
            | DialogSpec::Input { title, .. }
            | DialogSpec::Select { title, .. }
            | DialogSpec::Notice { title, .. } => title,
        }
    }

    /// 框正文（GUI 渲染用）。
    pub fn message(&self) -> &str {
        match self {
            DialogSpec::Confirm { message, .. }
            | DialogSpec::Input { message, .. }
            | DialogSpec::Select { message, .. }
            | DialogSpec::Notice { message, .. } => message,
        }
    }

    /// 通知框消息级别（非通知框 = `None`）。
    pub fn level(&self) -> Option<MessageLevel> {
        match self {
            DialogSpec::Notice { level, .. } => Some(*level),
            _ => None,
        }
    }

    /// 单选框选项（非单选框 = `None`）。
    pub fn options(&self) -> Option<&[DialogOption]> {
        match self {
            DialogSpec::Select { options, .. } => Some(options),
            _ => None,
        }
    }

    /// 是否需要反馈（`Notice` = 否 —— 无回执；超时对它同样生效，
    /// 但只关框出队、不铸回执）。
    pub fn needs_feedback(&self) -> bool {
        !matches!(self, DialogSpec::Notice { .. })
    }

    /// 该框型的默认反馈（`Notice` = `None`）。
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
            DialogSpec::Notice { .. } => None,
        }
    }
}

/// 输入框回执的判决位（spec: 回执携带判决位与可选文本）。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum InputDecision {
    /// 用户点了确认（可能提交空文本 = `value: None`）。
    Confirm,
    /// 用户点了取消/关框，或超时兜底。
    Cancel,
}

/// 答复值（design D10：`Answer(Confirm|Input|Select)`）。
#[derive(Clone, Debug, PartialEq, Eq)]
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
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Feedback {
    /// 目标弹框。
    pub id: DialogId,
    /// 答复值。
    pub answer: Answer,
}

// ---------- 回执口 ----------

/// 回执口（design D1/D2）：DialogVM 裁决后经它把 [`Feedback`] tell 回发起方。
///
/// 类型擦除的闭包 = "包一个 tell" —— 由 [`crate::DialogClient::new`] 用
/// 发起方的消息构造器一次性铸好；本 crate 对 `Feedback` 的全部动作就是调用
/// 它（业务消息类型不进本 crate）。
pub type ReplyPort = Arc<dyn Fn(Feedback) + Send + Sync>;

// ---------- 消息 ----------

/// 发起弹框（client → DialogVM，tell）。
///
/// 成功送达即"发起动作完成"；不可达时由脚手架静默失败 + 留日志（spec:
/// 目标不可达时发起动作 SHALL 静默失败并留日志）。
pub struct Show {
    /// 分配好的弹框标识（design D8：client 分配，VM 只认）。
    pub id: DialogId,
    /// 规格（含默认值）。
    pub spec: DialogSpec,
    /// 呈现时起钟的超时时长（design D4：**排队不计时**）。
    ///
    /// 通知框同样生效（change `retire-notice-merge-dialog` D4/D5）：
    /// 超时触发 = 关框出队、不铸回执；发起点可用 [`NOTICE_TIMEOUT`] 作
    /// 统一默认值，也可逐次覆盖。
    pub timeout: Duration,
    /// 回执口（裁决时调用；`Notice` 忽略 —— 通知框无回执）。
    pub reply: ReplyPort,
}

/// 撤销/关闭（client 撤旧、GUI 通知框 dismiss；tell）—— **无回执**。
///
/// 需要反馈的框被用户取消时走 [`Feedback`]（送默认值经同一回执，design
/// D6），不走本消息；本消息只做"关掉它，别回话"。
pub struct Cancel(pub DialogId);

/// 效果（DialogVM → 共享效果队列；GUI 前台泵取件执行，服务侧零面板触碰）。
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Effect {
    /// 开框：携带规格供 overlay 渲染（含 `Input` 预填默认值）。
    Open {
        id: DialogId,
        spec: DialogSpec,
    },
    /// 关框：泵按 id 关（迟到的 Close 不误关新框）。
    Close {
        id: DialogId,
    },
}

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
        assert!(client_a.iter().all(|id| !client_b.contains(id)), "两 client 不撞号");
    }

    /// task 1.2：类型形状符合 spec「跨边界词汇最小集」—— 三型规格、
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
        let notice = DialogSpec::Notice {
            level: MessageLevel::Info,
            title: "t".into(),
            message: "m".into(),
        };

        // 四型齐备: needs_feedback 只有 Notice 为否。
        assert!(confirm.needs_feedback() && input.needs_feedback() && select.needs_feedback());
        assert!(!notice.needs_feedback(), "通知框无回执无超时");
        assert_eq!(notice.level(), Some(MessageLevel::Info), "通知级别读口");
        assert_eq!(confirm.level(), None);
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
        assert_eq!(notice.level(), Some(MessageLevel::Info));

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

    /// 回执口是类型擦除闭包（design D2：闭包只是"包一个 tell"）。
    #[test]
    fn reply_port_is_type_erased_closure() {
        let hits = std::sync::Arc::new(std::sync::Mutex::new(0usize));
        let h = hits.clone();
        let port: ReplyPort = Arc::new(move |_fb: Feedback| {
            *h.lock().expect("port") += 1;
        });
        port(Feedback {
            id: DialogId(3),
            answer: Answer::Input {
                decision: InputDecision::Confirm,
                value: Some("v".into()),
            },
        });
        assert_eq!(*hits.lock().expect("port"), 1, "回执口可调用");
    }
}
