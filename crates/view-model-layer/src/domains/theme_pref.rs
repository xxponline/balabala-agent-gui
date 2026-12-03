//! ThemePrefVM —— 主题偏好域 (task 2.10, design D16 修正/D25)。
//!
//! D16 修正钉死的边界: **VM 只持 `mode` 与判决**;
//! - `theme_preference::load_at` / `save_at` 是磁盘 IO → 宿主能力
//!   (`src/theme_preference.rs` 本体), 启动时 shell 读完以参数灌入
//!   ([`ThemePrefVM::note_loaded`]), 存失败以参数回灌成状态
//!   ([`ThemePrefVM::note_save_err`]);
//! - 系统外观是窗口事实 (gpui) → shell 在每个触发点折算成
//!   [`Appearance`] 作参数进来, VM 不持窗口句柄;
//! - "已应用位" [`ThemePrefVM::applied`] 是 D16 收敛型对齐的判据
//!   (比对已应用值, 不等才 apply) —— 3.x 接观察器后成为对齐环的
//!   状态源, 本任务先落判决本体。

use serde::{Deserialize, Serialize};

/// 三态主题偏好 (自 `src/theme_preference.rs` 迁入模型区 — 它本就是
/// 数据; `resolve`/`apply` 那半边吃 gpui 类型的留在宿主)。
///
/// `System` 为默认: 无文件/坏文件即此值 (spec: Missing or unreadable
/// preference falls back to the default)。serde 形状与退役前一致
/// (lowercase), 文件镜像零迁移。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum ThemePreference {
    /// 跟随系统外观 (默认)。
    #[default]
    System,
    /// 钉住浅色 (系统外观变化不影响)。
    Light,
    /// 钉住深色 (同上)。
    Dark,
}

/// 折算后的外观/渲染目标值 (gpui `WindowAppearance`/`ThemeMode` 的 VM 侧
/// 替身 —— 判决不需要知道它们存在)。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Appearance {
    Light,
    Dark,
}

impl ThemePreference {
    /// 相对给定外观的**期望渲染值**: pinned → 自身; System → 跟随。
    pub fn target(self, appearance: Appearance) -> Appearance {
        match self {
            ThemePreference::System => appearance,
            ThemePreference::Light => Appearance::Light,
            ThemePreference::Dark => Appearance::Dark,
        }
    }
}

/// 主题偏好域状态。
#[derive(Debug, Default)]
pub struct ThemePrefVM {
    /// 当前偏好 (三态)。
    pub mode: ThemePreference,
    /// 已应用位 (D16 对齐判据; None = 从未 apply)。
    pub applied: Option<Appearance>,
    /// 最近一次存盘失败 (便利数据: 今天只进日志, 无红条 UI ——
    /// 状态入 VM 供对齐与 debug 读, 不改变可见行为)。
    pub save_error: Option<String>,
}

impl ThemePrefVM {
    /// 启动回灌: shell 宿主读盘结果作参数进来 (D25 "只回灌不发起")。
    pub fn note_loaded(&mut self, mode: ThemePreference) {
        self.mode = mode;
    }

    /// 菜单三选一的判决入口: 返回 `true` = 值真的翻转 (同值重选 = no-op,
    /// 壳据此省掉 apply/save/rebuild 的无事三板斧)。
    pub fn set_mode(&mut self, mode: ThemePreference) -> bool {
        if self.mode == mode {
            return false;
        }
        self.mode = mode;
        true
    }

    /// 对齐判据: 给定现场外观, 期望值与已应用位不等 → Some(目标),
    /// 相等 → None (不重绘)。钉住态下外观翻转不改目标 = 系统变化
    /// 天然被吸收 (spec: Pinned preference holds against system changes)。
    pub fn should_apply(&self, appearance: Appearance) -> Option<Appearance> {
        let target = self.mode.target(appearance);
        (self.applied != Some(target)).then_some(target)
    }

    /// 记已应用 (apply 成功后由壳回灌)。
    pub fn note_applied(&mut self, applied: Appearance) {
        self.applied = Some(applied);
    }

    /// 存盘失败回灌 (含成功清位: `None` = 上次失败已不复存在)。
    pub fn note_save_err(&mut self, err: Option<String>) {
        self.save_error = err;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// D16 修正验收: load 结果以参数进, 失败以参数回灌成状态 —— VM
    /// 全程不碰磁盘 (无头直断)。
    #[test]
    fn loaded_and_save_errors_flow_in_as_parameters() {
        let mut vm = ThemePrefVM::default();
        assert_eq!(vm.mode, ThemePreference::System, "缺省即 System (同今)");
        vm.note_loaded(ThemePreference::Dark);
        assert_eq!(vm.mode, ThemePreference::Dark);
        vm.note_save_err(Some("write /x: ro".into()));
        assert!(vm.save_error.is_some());
        vm.note_save_err(None);
        assert!(vm.save_error.is_none(), "成功回灌清位");
    }

    /// 钉住不放 + 同值翻转位: set_mode 返回 false 即"无事三板斧"判据;
    /// 钉住态下系统外观翻转不改目标 (spec 场景, 判决级)。
    #[test]
    fn pinned_mode_holds_against_appearance_changes() {
        let mut vm = ThemePrefVM::default();
        assert!(vm.set_mode(ThemePreference::Light));
        assert!(!vm.set_mode(ThemePreference::Light), "同值 = no-op");
        vm.note_applied(Appearance::Light);
        // 外观翻 Dark: 目标仍是 Light, applied==Light → 不该重绘
        assert_eq!(vm.should_apply(Appearance::Dark), None);
    }

    /// System 跟随: 未应用过 → 给目标; applied 已等 → None (脏门)。
    #[test]
    fn system_mode_follows_appearance_once_per_flip() {
        let mut vm = ThemePrefVM::default();
        assert_eq!(vm.should_apply(Appearance::Light), Some(Appearance::Light));
        vm.note_applied(Appearance::Light);
        assert_eq!(vm.should_apply(Appearance::Light), None, "同值不重绘");
        assert_eq!(vm.should_apply(Appearance::Dark), Some(Appearance::Dark), "翻转才动");
    }

    /// 文件镜像兼容: serde 形状与退役前一致 (lowercase, 零迁移)。
    #[test]
    fn serde_shape_is_unchanged() {
        let j = serde_json::to_string(&ThemePreference::Dark).unwrap();
        assert_eq!(j, "\"dark\"");
        let back: ThemePreference = serde_json::from_str("\"system\"").unwrap();
        assert_eq!(back, ThemePreference::System);
    }
}
