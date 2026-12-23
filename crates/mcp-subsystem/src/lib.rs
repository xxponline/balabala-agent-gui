//! `mcp-subsystem` — MCP 子系统（change add-mcp-subsystem）。
//!
//! 三分结构对齐 missive / asset：
//! - [`config`] — 工作区 `.balabala.mcp.json`（单一写者 = 服务）；
//! - [`adapter`] — 传输适配（stdio / streamable-http / blender-lab）；
//! - [`service`] — `McpService` actor（连接、工具清单、租约表、调用闸门）；
//! - [`vm`] — `McpDomain`（版本化快照 + 命令转发）；
//! - [`view`] — 右槽 MCP 面板（以服务器为中心）；
//! - [`assembly`] — `export_plugin!` 注册的四个参与者。

pub mod adapter;
pub mod assembly;
pub mod config;
pub mod service;
pub mod view;
pub mod vm;

pub use service::McpService;
pub use vm::{McpDomain, McpVM};

// T1 插件/内置统一注册入口。
app_core::export_plugin!(mcp_register, "mcp");
