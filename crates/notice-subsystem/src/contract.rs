//! 跨边界词汇最小集（change `add-notice-module` design D1）。
//!
//! **本模块只放词汇，不放业务**：业务键（`K`）与任何执行逻辑**永不进本
//! crate** —— 发起方只给 [`NoticeSpec`]，本 crate 只认 [`NoticeId`]。
//!
//! 词汇清单（proposal「词汇最小集」）：
//!
//! | 词汇 | 方向 | 形态 |
//! |---|---|---|
//! | [`NoticeSpec`] | 发起 → VM → GUI | 提示条规格（级别 + 单段文案 + 逐条时限） |
//! | [`NoticeLevel`] `Info\|Warning\|Error` | 载荷 | 级别（唯一决定通道与默认时限） |
//! | [`NoticeFeedback`] `{id, kind}` | VM → 发起方 | 消亡反馈（一次性事件，非应答） |
//! | [`NoticeId`] | 全链路 | 进程级唯一提示条标识 |
//! | [`Show`] | 发起方 → VM | 发起（发起即忘，不可达即弃 + 日志） |
//! | [`Effect`] `Show\|Close` | VM → GUI（共享效果队列） | 上屏 / 出槽 |
//! | [`NoticePort`] | VM → 发起方 | 类型擦除反馈口（= 包一个 `tell`） |
//!
//! **反馈不是回执**（design D2）：[`NoticeFeedback`] 是消亡时的一次性事件
//! 通知，不存在 dialog 那种"答案必须配对在途操作"的对账问题 —— 故无
//! `received`/簿记类词汇。

use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::Duration;

/// `info`/`warning` 通道默认时限（spec: 默认时限 5 秒；发起方可按条覆盖）。
pub const INFO_TIMEOUT: Duration = Duration::from_secs(5);

/// `error` 通道默认时限（spec: 默认时限 10 秒；发起方可按条覆盖）。
pub const ERROR_TIMEOUT: Duration = Duration::from_secs(10);

// ---------- 身份 ----------

/// 提示条标识（进程级 `AtomicU64` 分配 —— 与 `DialogId` 同款，design D8
/// 同源的唯一分配点）。
#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug, PartialOrd, Ord)]
pub struct NoticeId(pub u64);

/// 进程级 id 计数（**唯一**分配点，所有 client 共享）。
static NEXT_NOTICE_ID: AtomicU64 = AtomicU64::new(1);

impl NoticeId {
    /// 分配下一个进程级唯一提示条标识（首个 = 1）。
    pub fn next() -> Self {
        NoticeId(NEXT_NOTICE_ID.fetch_add(1, Ordering::Relaxed))
    }
}

impl std::fmt::Display for NoticeId {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "notice#{}", self.0)
    }
}

// ---------- 规格与级别 ----------

/// 提示条级别（spec「消息级别呈现」）：决定**所属通道**（info/warning 同
/// 一通道、error 独立通道）与**默认时限**，并驱动呈现配色；不改变点击
/// 消亡与反馈语义。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum NoticeLevel {
    Info,
    Warning,
    Error,
}

impl NoticeLevel {
    /// 级别的词面（呈现与测试读口）：`info` / `warning` / `error`。
    pub fn as_str(&self) -> &'static str {
        match self {
            NoticeLevel::Info => "info",
            NoticeLevel::Warning => "warning",
            NoticeLevel::Error => "error",
        }
    }

    /// 该级别的默认时限（spec: info/warning 5 秒、error 10 秒）。
    /// `NoticeSpec::new` 取它作初值，发起方可按条覆盖。
    pub fn default_timeout(&self) -> Duration {
        match self {
            NoticeLevel::Info | NoticeLevel::Warning => INFO_TIMEOUT,
            NoticeLevel::Error => ERROR_TIMEOUT,
        }
    }
}

/// 提示条规格（呈现词汇）：**单段文案，不设标题**（spec「无标题单段文案」）。
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct NoticeSpec {
    /// 级别（唯一决定通道与默认时限）。
    pub level: NoticeLevel,
    /// 单段消息文案（不设标题）。
    pub message: String,
    /// 逐条时限（design D4: **上屏才起算**，排队不计时）。
    pub timeout: Duration,
}

impl NoticeSpec {
    /// 按级别默认时限构造（info/warning = 5s，error = 10s）。
    pub fn new(level: NoticeLevel, message: impl Into<String>) -> Self {
        Self {
            level,
            message: message.into(),
            timeout: level.default_timeout(),
        }
    }

    /// 构造并按条覆盖时限（spec「发起方可按条覆盖」）。
    pub fn with_timeout(
        level: NoticeLevel,
        message: impl Into<String>,
        timeout: Duration,
    ) -> Self {
        Self {
            level,
            message: message.into(),
            timeout,
        }
    }
}

// ---------- 反馈 ----------

/// 消亡反馈的种类（spec: 自然消亡 `Expired` / 点击消亡 `Clicked`）。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum NoticeFeedbackKind {
    /// 时限届满，自然消亡。
    Expired,
    /// 用户点击，立即消亡。
    Clicked,
}

/// 消亡反馈（VM → 发起方）：**一次性事件，非应答**（design D2）。
///
/// 每条通知消亡时恰产生一次；发起方可忽略（spec「忽略反馈不影响呈现」）。
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct NoticeFeedback {
    /// 消亡的那条提示条。
    pub id: NoticeId,
    /// 反馈种类（超时 = `Expired`，点击 = `Clicked`）。
    pub kind: NoticeFeedbackKind,
}

/// 反馈口（design D2/D7）：`NoticeVM` 消亡时经它把 [`NoticeFeedback`] tell
/// 回发起方。
///
/// 类型擦除的闭包 = "包一个 tell" —— 由 [`crate::NoticeClient::new`] 用
/// 发起方的消息构造器一次性铸好；本 crate 对反馈的全部动作就是调用它
/// （业务消息类型不进本 crate）。
pub type NoticePort = Arc<dyn Fn(NoticeFeedback) + Send + Sync>;

// ---------- 消息与效果 ----------

/// 发起一条提示条（client → NoticeVM，tell）。
///
/// 成功送达即"发起动作完成"；不可达时由脚手架静默失败 + 留日志（spec:
/// 通知域不可达时发起动作 SHALL 静默失败并留日志，不阻塞、不 panic）。
pub struct Show {
    /// 分配好的提示条标识。
    pub id: NoticeId,
    /// 规格（级别 + 单段文案 + 逐条时限）。
    pub spec: NoticeSpec,
    /// 反馈口（消亡时调用一次；发起方可忽略）。
    pub reply: NoticePort,
}

/// 效果（NoticeVM → 共享效果队列；GUI 前台泵取件执行，VM 侧零面板触碰）。
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Effect {
    /// 上屏：携带规格供 overlay 渲染（级别 + 单段文案）。
    Show {
        id: NoticeId,
        spec: NoticeSpec,
    },
    /// 出槽：泵按 id 关（迟到的 Close 不误关新条）。
    Close {
        id: NoticeId,
    },
}

#[cfg(test)]
mod tests {
    use super::*;

    /// task 1.2：级别词面与默认时限（spec「超时消亡…默认时限 info/warning
    /// 为 5 秒、error 为 10 秒」）。
    #[test]
    fn level_words_and_default_timeouts() {
        assert_eq!(NoticeLevel::Info.as_str(), "info");
        assert_eq!(NoticeLevel::Warning.as_str(), "warning");
        assert_eq!(NoticeLevel::Error.as_str(), "error");

        assert_eq!(NoticeLevel::Info.default_timeout(), Duration::from_secs(5));
        assert_eq!(
            NoticeLevel::Warning.default_timeout(),
            Duration::from_secs(5)
        );
        assert_eq!(
            NoticeLevel::Error.default_timeout(),
            Duration::from_secs(10),
            "error 默认 10 秒"
        );
    }

    /// task 1.2：反馈种类判别（`Expired` / `Clicked` 两态穷举 —— 加变体在
    /// 此编译失败）+ 反馈点名某条提示条。
    #[test]
    fn feedback_kind_discriminates_expired_and_clicked() {
        let fb = NoticeFeedback {
            id: NoticeId(7),
            kind: NoticeFeedbackKind::Expired,
        };
        assert_eq!(fb.id.0, 7);
        let kind_text = match fb.kind {
            NoticeFeedbackKind::Expired => "expired",
            NoticeFeedbackKind::Clicked => "clicked",
        };
        assert_eq!(kind_text, "expired");

        let clicked = NoticeFeedbackKind::Clicked;
        assert_ne!(clicked, NoticeFeedbackKind::Expired, "两态可区分");
        let all = [NoticeFeedbackKind::Expired, NoticeFeedbackKind::Clicked];
        for k in all {
            match k {
                NoticeFeedbackKind::Expired | NoticeFeedbackKind::Clicked => {}
            }
        }
    }

    /// task 1.2：规格词汇 —— 单段文案无标题字段、级别决定默认时限、
    /// 按条覆盖生效；id 跨 client 共享计数唯一。
    #[test]
    fn spec_shape_defaults_and_id_uniqueness() {
        let info = NoticeSpec::new(NoticeLevel::Info, "查询完成");
        assert_eq!(info.message, "查询完成", "单段文案");
        assert_eq!(info.timeout, Duration::from_secs(5), "默认取级别时限");

        let err = NoticeSpec::with_timeout(NoticeLevel::Error, "保存失败", Duration::from_secs(3));
        assert_eq!(err.timeout, Duration::from_secs(3), "按条覆盖");

        // 级别只经 as_str/default_timeout 读口，通道由级别唯一决定
        assert_eq!(err.level.as_str(), "error");

        let mut ids: Vec<u64> = (0..16).map(|_| NoticeId::next().0).collect();
        let before = ids.len();
        ids.sort_unstable();
        ids.dedup();
        assert_eq!(ids.len(), before, "16 个 id 互不相同");

        // Effect 穷举 (Show|Close) —— 加变体在此编译失败。
        let effects = [
            Effect::Show {
                id: NoticeId(1),
                spec: info.clone(),
            },
            Effect::Close { id: NoticeId(1) },
        ];
        for e in effects {
            match e {
                Effect::Show { id, spec } => {
                    assert_eq!(id.0, 1);
                    assert_eq!(spec, info);
                }
                Effect::Close { id } => assert_eq!(id.0, 1),
            }
        }
    }

    /// 反馈口是类型擦除闭包（design D2：闭包只是"包一个 tell"）。
    #[test]
    fn notice_port_is_type_erased_closure() {
        let hits = Arc::new(std::sync::Mutex::new(Vec::new()));
        let h = hits.clone();
        let port: NoticePort = Arc::new(move |fb: NoticeFeedback| {
            h.lock().expect("port").push(fb);
        });
        port(NoticeFeedback {
            id: NoticeId(3),
            kind: NoticeFeedbackKind::Clicked,
        });
        let got = hits.lock().expect("port").clone();
        assert_eq!(got.len(), 1, "反馈口可调用");
        assert_eq!(got[0].kind, NoticeFeedbackKind::Clicked);
    }
}
