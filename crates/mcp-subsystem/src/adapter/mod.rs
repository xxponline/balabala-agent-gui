//! 传输适配层：把三种传输统一成 [`Adapter`] 端口（`list_tools` /
//! `call_tool`）。
//!
//! 适配器自身不持租约、不做闸门（那是服务层职责）；连接失败/协议错误一律
//! 折成 `Err(String)` 由服务层落成服务器状态或工具 `is_error` 结果。

pub mod blender;
pub mod http;
pub mod stdio;

use app_core::contract::mcp::McpTransportConfig;
use app_core::serde_json::Value;

/// 上游声明的一条工具（名字为上游原名；前缀 `mcp__<server>__` 由服务层加）。
#[derive(Debug, Clone, PartialEq)]
pub struct RemoteTool {
    pub name: String,
    pub description: String,
    pub parameters: Value,
}

/// 传输适配器端口（`Send + Sync`；内部按需同步）。
pub trait Adapter: Send + Sync + 'static {
    /// 列出上游工具（连接/握手失败 → `Err`）。
    fn list_tools(&self) -> Result<Vec<RemoteTool>, String>;

    /// 调用一条工具：成功返回文本内容；工具级错误（含 `isError`）→ `Err(文本)`。
    fn call_tool(&self, tool: &str, args: &Value) -> Result<String, String>;
}

impl std::fmt::Debug for dyn Adapter {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("<mcp adapter>")
    }
}

/// 按配置构造适配器（不做 IO；连接在首次 `list_tools` 时建立）。
pub fn create_adapter(cfg: &McpTransportConfig) -> Result<std::sync::Arc<dyn Adapter>, String> {
    match cfg {
        McpTransportConfig::Stdio {
            command,
            args,
            env,
            cwd,
        } => Ok(std::sync::Arc::new(stdio::StdioAdapter::new(
            command,
            args,
            env,
            cwd.as_deref(),
        ))),
        McpTransportConfig::StreamableHttp { url, headers } => Ok(std::sync::Arc::new(
            http::StreamableHttpAdapter::new(url, headers),
        )),
        McpTransportConfig::BlenderLab {
            host,
            port,
            connect_timeout_s,
            timeout_s,
        } => Ok(std::sync::Arc::new(blender::BlenderLabAdapter::new(
            host,
            *port,
            *connect_timeout_s,
            *timeout_s,
        ))),
    }
}
