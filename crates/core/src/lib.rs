//! core — 子系统共用的中立层（无 gpui / 无 kameo / 无 logging）。
//!
//! 内容：
//! - [`vocab`]：跨域共享词汇与纯数据（并入 shared-vocab，含面板族/槽位/
//!   打开对象等跨域数据）
//! - [`schema`]：结构化操作层（并入 op-schema：`OpSpec` + 字段级校验）
//! - [`config`]：每服务一文件配置约定（并入 service-config）+ 全局设置词汇
//! - [`contract`]：每域端口契约（serde 数据 + 端口 trait + 每域 `Effect`）

pub mod config;
pub mod contract;
pub mod schema;
pub mod vocab;

#[cfg(test)]
mod gates;
