//! 共享效果队列（change `add-notice-module` design D5；dialog/asset
//! `take_effects` 同款协议）。
//!
//! **单向写、单向拉**：[`NoticeVM`] 只 `push`（actor 执行流单写者），GUI
//! 的 `notice_wake` 前台泵每拍 `take_effects` 取件应用。全程**零回调跨线
//! 线程** —— 服务侧不持窗口、不触面板实体；测试可用 `advance_clock` 按拍
//! 驱动。

use std::sync::Mutex;

use crate::contract::Effect;

/// 效果队列载体（handle 读 + actor 写）。
///
/// 类型公开仅因 `Actor::Args` 的接口可见性要求（E0446）；字段私有，无
/// 使用面 —— 对外一律经 [`crate::NoticeDomain`]。
#[doc(hidden)]
#[derive(Default)]
pub struct Shared {
    /// 效果消息队列（主线程 wake 泵取件；写者 = actor 执行流单点）。
    effects: Mutex<Vec<Effect>>,
}

impl Shared {
    /// 入队一条效果（actor 侧唯一写口）。
    pub(crate) fn push(&self, effect: Effect) {
        self.effects
            .lock()
            .expect("notice effects poisoned")
            .push(effect);
    }

    /// 取件（GUI 前台泵每拍调用；取空即走 —— dialog `take_effects` 同款）。
    pub fn take_effects(&self) -> Vec<Effect> {
        std::mem::take(&mut *self.effects.lock().expect("notice effects poisoned"))
    }

    /// 积压条数（测试/诊断读口：断言"已入队但泵未走"的相位）。
    pub fn pending(&self) -> usize {
        self.effects.lock().expect("notice effects poisoned").len()
    }

    /// 窥视（测试读口，非破坏）：克隆当前队列，不取走。
    pub fn peek(&self) -> Vec<Effect> {
        self.effects
            .lock()
            .expect("notice effects poisoned")
            .clone()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::contract::{NoticeId, NoticeLevel, NoticeSpec};

    fn show(id: u64) -> Effect {
        Effect::Show {
            id: NoticeId(id),
            spec: NoticeSpec::new(NoticeLevel::Info, "m"),
        }
    }

    /// task 2.3：入队 → 取件 → 取空（dialog 同款协议的基本三拍）+ 计数缝。
    #[test]
    fn push_take_then_empty_with_pending_count() {
        let shared = Shared::default();
        assert!(shared.take_effects().is_empty(), "起点取空");
        assert_eq!(shared.pending(), 0);

        shared.push(show(1));
        shared.push(Effect::Close { id: NoticeId(1) });
        assert_eq!(shared.pending(), 2, "积压计数 (pending_effects 同源)");
        assert_eq!(shared.peek().len(), 2, "窥视不取走");
        assert_eq!(shared.pending(), 2, "窥视非破坏");

        let got = shared.take_effects();
        assert_eq!(got.len(), 2, "一次取件拿全");
        assert!(matches!(got[0], Effect::Show { id, .. } if id.0 == 1));
        assert!(matches!(got[1], Effect::Close { id } if id.0 == 1));

        assert!(shared.take_effects().is_empty(), "取空");
        assert_eq!(shared.pending(), 0, "取空后积压归零");
    }
}
