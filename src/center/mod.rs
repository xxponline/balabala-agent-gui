//! `center/` —— 中槽 (及右槽) 签族的家。task 3.1 起承载签族注册表;
//! task 3.9: 旧打开系统目录 (D11 退役) 的 handler + editor_panel/md_panel
//! 已并入本目录, 整目录消失 —— `grep property…manager` 字面门清零。
//!
//! 命名取舍: 本目录名对齐 `DockPlacement::Center` 与 specs/center-tabs,
//! 但也承载右槽签族的 KindMeta —— 定名 **签族注册表** 而非中槽专用,
//! `slot` 字段已把落点做成族属性, 目录名不锁死内容。

use gpui_kit::base::dock::{DockArea, PanelId};
use gpui_kit::component::dock::DockPlacement;

use view_model_layer::types::asset::contract::AssetKind;

pub mod editor_panel;
pub mod md_panel;
pub mod registry;
pub mod surface;

// ── task 3.9 (D11): 旧打开系统目录退役, 住户并入 `center/` ──
// (OpenObject + active_center_panel_id 从旧 mod.rs 逐字搬; 测试整块
//  迁 `tab_tests.rs`, editor_panel/md_panel 随目录迁移。)
/// 待打开对象的中立封装——不含 gpui 类型，可跨插件边界
/// （design D2; `kind` 由镜像视图 `find_kind` 给出 —— change asset-service 4.4）。
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct OpenObject {
    /// 对象的绝对路径（去重 key = 其字符串形式）。
    pub path: std::path::PathBuf,
    /// 对象种类（Dir 在认领阶段被天然拒绝）。
    pub kind: AssetKind,
}

/// 当前中心槽 active tab 的面板 id（焦点交回目标, design D6-3）。
///
/// 遍历 center 布局树取第一个 tab 组的 active；单 console 签时即 console。
pub fn active_center_panel_id(area: &DockArea) -> Option<PanelId> {
    let tree = area.layout(DockPlacement::Center)?;
    let mut active = None;
    tree.root().walk(&mut |node| {
        if active.is_none() {
            if let gpui_kit::base::dock::layout::PaneRef::Tabs { panels, active_ix } = node.kind()
            {
                active = panels.get(active_ix).copied();
            }
        }
    });
    active
}

#[cfg(test)]
mod dock_smoke_tests;
#[cfg(test)]
mod tab_tests;
