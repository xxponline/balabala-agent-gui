//! 跨边界词汇最小集（change `add-dialog-module` design D10）。
//!
//! **本模块只放词汇，不放业务**：`DlgKey`（发起方业务键）与任何执行逻辑
//! 永不出发起方 crate —— 本 crate 只认 `DialogId` 与 `DialogSpec`。
//!
//! 词汇清单（design D10 的"仅"）：
//!
//! | 词汇 | 方向 | 形态 |
//! |---|---|---|
//! | [`DialogSpec`] `Confirm\|Input\|Notice` | 发起 → VM → GUI | 弹框规格（含发起时指定的默认值） |
//! | [`Answer`] `Confirm\|Input` | 载荷 | 答复值 |
//! | [`Feedback`] `{id, answer}` | GUI → VM（人答）**与** VM → 发起方（回执），**双向同型** | 点名弹框的答复 |
//! | [`DialogId`] | 全链路 | 进程级唯一弹框标识 |
//! | [`Show`] / [`Cancel`] | 发起方/GUI → VM | 发起 / 撤销（无回执） |
//! | [`Effect`] `Open\|Close` | VM → GUI（共享效果队列） | 开框 / 关框 |
//!
//! **双向同型注记**：[`Feedback`] 既是 GUI 投给 VM 的人答（含"取消 = 发起时
//! 指定的默认值"，design D6），也是 VM 经回执口投给发起方的回执（design
//! D1）。两者同型让"取消与超时不可区分"（spec: 与人工选择默认值 SHALL
//! 不可区分）在类型层面就成立 —— 发起方只见 `Answer`，无"被取消"分支。

use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::Duration;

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

/// 弹框规格（呈现词汇；`Notice` = 无需反馈的通知框）。
///
/// **发起时指定的默认值内嵌在规格里**：`Confirm.default` / `Input.default`
/// 既是超时兜底与"取消/X"的回执值（spec: 以发起时指定的默认值产生回执），
/// 也是 `Input` 框的预填文本。
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum DialogSpec {
    /// 确认框：明确的确认/取消两键（design D6：结构上保证必须给答案）。
    Confirm {
        title: String,
        message: String,
        /// 取消 / 超时的默认回执值。
        default: bool,
    },
    /// 输入框：提交 = 当前文本，取消 = `default`（预填同值）。
    Input {
        title: String,
        message: String,
        /// 预填文本 + 取消 / 超时的默认回执值。
        default: String,
    },
    /// 通知框：无回执、无超时钟（spec: 通知框无回执），dismiss 即出队。
    Notice { title: String, message: String },
}

impl DialogSpec {
    /// 框标题（GUI 渲染用）。
    pub fn title(&self) -> &str {
        match self {
            DialogSpec::Confirm { title, .. }
            | DialogSpec::Input { title, .. }
            | DialogSpec::Notice { title, .. } => title,
        }
    }

    /// 框正文（GUI 渲染用）。
    pub fn message(&self) -> &str {
        match self {
            DialogSpec::Confirm { message, .. }
            | DialogSpec::Input { message, .. }
            | DialogSpec::Notice { message, .. } => message,
        }
    }

    /// 是否需要反馈（`Notice` = 否 —— 无回执、不起超时钟）。
    pub fn needs_feedback(&self) -> bool {
        !matches!(self, DialogSpec::Notice { .. })
    }

    /// 发起时指定的默认值（`Notice` = `None`）。
    ///
    /// 超时兜底与"取消/X"都走它 —— 两者对发起方不可区分（spec）。
    pub fn default_answer(&self) -> Option<Answer> {
        match self {
            DialogSpec::Confirm { default, .. } => Some(Answer::Confirm(*default)),
            DialogSpec::Input { default, .. } => Some(Answer::Input(default.clone())),
            DialogSpec::Notice { .. } => None,
        }
    }
}

/// 答复值（design D10：`Answer(Confirm|Input)`）。
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Answer {
    /// 确认框答复。
    Confirm(bool),
    /// 输入框答复。
    Input(String),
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
    /// 呈现时起钟的超时时长（design D4：**排队不计时**；`Notice` 忽略）。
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
            default: "orig".into(),
        };
        let notice = DialogSpec::Notice {
            title: "t".into(),
            message: "m".into(),
        };

        // 三型齐备: needs_feedback 只有 Notice 为否。
        assert!(confirm.needs_feedback() && input.needs_feedback());
        assert!(!notice.needs_feedback(), "通知框无回执无超时");

        // 默认值: 发起时指定 (D6 取消 = default 值); 通知框无。
        assert_eq!(confirm.default_answer(), Some(Answer::Confirm(false)));
        assert_eq!(input.default_answer(), Some(Answer::Input("orig".into())));
        assert_eq!(notice.default_answer(), None, "通知框无默认值");

        // Answer 穷举 (Confirm|Input) —— 加变体在此编译失败。
        let answers = [Answer::Confirm(true), Answer::Input("x".into())];
        for a in answers {
            match a {
                Answer::Confirm(_) | Answer::Input(_) => {}
            }
        }

        // 规格取词面 (GUI 渲染读口)。
        assert_eq!(confirm.title(), "t");
        assert_eq!(input.message(), "m");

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
            answer: Answer::Input("v".into()),
        });
        assert_eq!(*hits.lock().expect("port"), 1, "回执口可调用");
    }
}
