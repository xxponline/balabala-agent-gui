//! core — 子系统与宿主共用的中立层（facade dylib）。
//!
//! 内容：
//! - [`vocab`]：跨域共享词汇与纯数据（并入 shared-vocab，含面板族/槽位/
//!   打开对象等跨域数据）
//! - [`schema`]：结构化操作层（并入 op-schema：`OpSpec` + 字段级校验）
//! - [`config`]：每服务一文件配置约定（并入 service-config）+ 全局设置词汇
//! - [`contract`]：每域端口契约（serde 数据 + 端口 trait + 每域 `Effect`）
//! - [`skeleton`]：注册式装配（`PortKey` / `Subsystem` / `Skeleton` 双向对账
//!   + 拓扑序 wire + 封表）
//!
//! 第三方 facade（T1 spike 定案 §1.2）：`tokio` / `kameo` / `log` / `serde` /
//! `serde_json` 只在本 crate 引入并 re-export；宿主与各子系统经
//! `app_core::…` 使用它们，**不得**直接依赖这些第三方 crate（否则会在插件
//! dylib 里静态编入第二份副本）。gpui 面（gpui-kit）由 `core-ui` 折叠
//! re-export。

pub mod config;
pub mod plugin;
pub mod contract;
pub mod schema;
pub mod skeleton;
pub mod vocab;

// 第三方 facade re-export（见模块 doc / 设计 §1.2）。
pub use kameo;
pub use schemars;
pub use log;
pub use serde;
pub use serde_json;
pub use tokio;

#[cfg(test)]
mod gates;
