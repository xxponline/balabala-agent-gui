//! 签账本端口（view → host）：开签/关签/认领命令。
//!
//! 非服务端口：账本实现与槽位对齐属宿主（阶段 C 接线）。

use crate::contract::host_ui::ViewCall;
use crate::vocab::{OpenObject, PanelKey, PanelKind};

/// 签账本端口。
pub trait TabsPort: Send + Sync + 'static {
    /// 记账开一签（账本记一笔 → 对齐差集 → 工厂建面）。
    fn open_tab(&self, kind: PanelKind, key: String) -> bool;
    /// 按对象认领开签（claims 查询 → 账本）。
    fn open_object(&self, obj: OpenObject) -> bool;
    /// 记账关一签。
    fn close_tab(&self, key: &PanelKey) -> bool;
    /// 视图侧带上下文版本（默认退化为无上下文方法）。
    fn open_tab_in(&self, kind: PanelKind, key: String, _call: &mut ViewCall<'_>) -> bool {
        self.open_tab(kind, key)
    }
    /// 视图侧带上下文版本（默认退化为无上下文方法）。
    fn open_object_in(&self, obj: OpenObject, _call: &mut ViewCall<'_>) -> bool {
        self.open_object(obj)
    }
    /// 视图侧带上下文版本（默认退化为无上下文方法）。
    fn close_tab_in(&self, key: &PanelKey, _call: &mut ViewCall<'_>) -> bool {
        self.close_tab(key)
    }
}

/// 签账本端口键。
pub const TABS_KEY: crate::skeleton::PortKey<dyn TabsPort> =
    crate::skeleton::PortKey::new("host.tabs");
