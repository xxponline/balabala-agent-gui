//! 签账本端口（view → host）：开签/关签/认领命令。
//!
//! 非服务端口：账本实现与槽位对齐属宿主（阶段 C 接线）。

use crate::vocab::{OpenObject, PanelKey, PanelKind};

/// 签账本端口。
pub trait TabsPort: Send + Sync + 'static {
    /// 记账开一签（账本记一笔 → 对齐差集 → 工厂建面）。
    fn open_tab(&self, kind: PanelKind, key: String) -> bool;
    /// 按对象认领开签（claims 查询 → 账本）。
    fn open_object(&self, obj: OpenObject) -> bool;
    /// 记账关一签。
    fn close_tab(&self, key: &PanelKey) -> bool;
}
