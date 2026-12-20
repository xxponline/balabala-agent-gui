//! `notice` 域契约（阶段 A 迁移）：提示条词汇 + 端口 trait + `Effect`。
//!
//! 端口形态：
//! - [`NoticeReplySink`]：反馈口（命名 trait，取代 `Arc<dyn Fn>` 闭包）；
//! - [`NoticeVm`]：VM 端口（tell 形 + 效果取件）。

use std::any::Any;
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::Duration;
use serde::{Deserialize, Serialize};

/// `info`/`warning` 通道默认时限（spec: 默认时限 5 秒；发起方可按条覆盖）。
pub const INFO_TIMEOUT: Duration = Duration::from_secs(5);

/// `error` 通道默认时限（spec: 默认时限 10 秒；发起方可按条覆盖）。
pub const ERROR_TIMEOUT: Duration = Duration::from_secs(10);

// ---------- 身份 ----------

/// 提示条标识（进程级 `AtomicU64` 分配 —— 与 `DialogId` 同款，design D8
/// 同源的唯一分配点）。
#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug, PartialOrd, Ord, Serialize, Deserialize)]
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
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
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
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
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
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum NoticeFeedbackKind {
    /// 时限届满，自然消亡。
    Expired,
    /// 用户点击，立即消亡。
    Clicked,
}

/// 消亡反馈（VM → 发起方）：**一次性事件，非应答**（design D2）。
///
/// 每条通知消亡时恰产生一次；发起方可忽略（spec「忽略反馈不影响呈现」）。
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct NoticeFeedback {
    /// 消亡的那条提示条。
    pub id: NoticeId,
    /// 反馈种类（超时 = `Expired`，点击 = `Clicked`）。
    pub kind: NoticeFeedbackKind,
}

// ---------- 端口 trait（阶段 A 定案：命名 trait，取代闭包通道） ----------

/// 消亡反馈口（NoticeVM 消亡时把 [`NoticeFeedback`] 交回发起方的命名端口）。
pub trait NoticeReplySink: Send + Sync + 'static {
    fn on_feedback(&self, fb: NoticeFeedback);
}

/// 闭包 → 命名端口的便捷适配（测试/内部转换用）。
pub struct FnNoticeSink<F: Fn(NoticeFeedback) + Send + Sync + 'static>(pub F);
impl<F: Fn(NoticeFeedback) + Send + Sync + 'static> NoticeReplySink for FnNoticeSink<F> {
    fn on_feedback(&self, fb: NoticeFeedback) {
        (self.0)(fb)
    }
}

/// VM 端口（tell 形：仅表受理/拒绝入队；效果出 = [`NoticeVm::take_effects`]）。
pub trait NoticeVm: Send + Sync + Any + 'static {
    /// 发起一条提示条（反馈口在消亡时调用一次；发起方可忽略）。
    fn show(&self, id: NoticeId, spec: NoticeSpec, reply: Arc<dyn NoticeReplySink>) -> bool;
    /// 点击消亡（GUI → VM）。
    fn click(&self, id: NoticeId) -> bool;
    /// 取效果（VM → GUI 共享效果队列）。
    fn take_effects(&self) -> Vec<Effect>;
}

/// 效果（NoticeVM → 共享效果队列；GUI 前台泵取件执行，VM 侧零面板触碰）。
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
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


/// notice VM 端口键（`Arc<dyn NoticeVm>`）。
pub const NOTICE_VM_KEY: crate::skeleton::PortKey<dyn NoticeVm> =
    crate::skeleton::PortKey::new("notice.vm");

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

    /// 反馈口是命名 trait 端口（闭包经 `FnNoticeSink` 适配）。
    #[test]
    fn notice_port_is_named_trait_sink() {
        let hits = Arc::new(std::sync::Mutex::new(Vec::new()));
        let h = hits.clone();
        let port: Arc<dyn NoticeReplySink> = Arc::new(FnNoticeSink(move |fb: NoticeFeedback| {
            h.lock().expect("port").push(fb);
        }));
        port.on_feedback(NoticeFeedback {
            id: NoticeId(3),
            kind: NoticeFeedbackKind::Clicked,
        });
        let got = hits.lock().expect("port").clone();
        assert_eq!(got.len(), 1, "反馈口可调用");
        assert_eq!(got[0].kind, NoticeFeedbackKind::Clicked);
    }
}
