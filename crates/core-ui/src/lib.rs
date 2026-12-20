//! core-ui — gpui 面的共享部件（设计 §1/§4）。
//!
//! 只有带 view 的子系统 crate 与宿主依赖本 crate；纯服务 crate 只依赖
//! `core`（保住其零 GUI 依赖）。

pub mod panel;
