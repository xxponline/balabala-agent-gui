//! 宿主界面端口（view → host）：槽位可见性读 + 同步窗口动作。
//!
//! 非服务端口：SHALL NOT 暴露服务 actor 句柄或允许直接触达服务。

use crate::vocab::Slot;

/// 宿主界面端口。
pub trait HostUiPort: Send + Sync + 'static {
    /// 槽位是否可见（取代旧 `*Host::right_dock_open` 渲染闸门）。
    fn is_slot_open(&self, slot: Slot) -> bool;
    /// 把键盘焦点交回当前中心面板（同步主线程动作）。
    fn focus_active_center(&self);
    /// 关闭指定坞（同步主线程动作）。
    fn close_dock(&self, slot: Slot);
}
