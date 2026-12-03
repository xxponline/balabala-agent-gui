//! `center/` —— 中槽 (及右槽) 签族的家。task 3.1 起承载签族注册表;
//! task 3.9 将把 property_detail_manager 的 handler + editor_panel/md_panel
//! 迁入本目录, `property_detail_manager` 整目录退役 (D11)。
//!
//! 命名取舍: 本目录名对齐 `DockPlacement::Center` 与 specs/center-tabs,
//! 但也承载右槽签族的 KindMeta —— 定名 **签族注册表** 而非中槽专用,
//! `slot` 字段已把落点做成族属性, 目录名不锁死内容。

pub mod registry;
pub mod surface;
