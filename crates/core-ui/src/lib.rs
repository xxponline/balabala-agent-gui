//! core-ui — gpui 面的共享部件与第三方 gpui facade（设计 §1/§4）。
//!
//! 只有带 view 的子系统 crate 与宿主依赖本 crate；纯服务 crate 只依赖
//! `core`（保住其零 GUI 依赖）。
//!
//! facade（T1 spike 定案 §1.2）：`gpui-kit` 只在本 crate 引入并 re-export；
//! 宿主与各子系统经 `core_ui::gpui_kit::…` 使用，不得直接依赖 gpui-kit。

pub mod panel;

// 第三方 facade re-export。
pub use app_core;
pub use gpui_kit;
pub use gpui_kit::*;

#[cfg(test)]
mod tests {
    #[test]
    fn reexports_gpui_kit_and_core() {
        let _ = crate::gpui_kit::px;
        let _ = crate::app_core::vocab::Slot::Center;
        let _: crate::app_core::serde_json::Value = crate::app_core::serde_json::json!({"ok": true});
    }
}
