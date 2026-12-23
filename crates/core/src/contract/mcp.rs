//! `mcp` 域契约（change add-mcp-subsystem）：服务器词汇、快照、租约/闸门
//! 端口与服务端口。
//!
//! 端口形态（同其余域）：
//! - [`McpServicePort`]：请求-响应（`PortFuture`）+ tell 形命令；
//! - [`McpVm`]：VM 端口（tell 形 + 快照读口 + 效果取件）；
//! - [`McpEvents`]：服务 → VM 的命名推口。
//!
//! 纪律：本文件不出现 kameo / oneshot / tokio 类型（门禁见 `gates.rs`）。

use std::any::Any;
use std::path::PathBuf;
use std::sync::Arc;

use serde::{Deserialize, Serialize};

use super::PortFuture;
use crate::vocab::SessionId;

/// 服务器标识（配置内唯一，小写 kebab；进入工具名 `mcp__<id>__<tool>`）。
#[derive(Debug, Clone, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(transparent)]
pub struct ServerId(pub String);

impl ServerId {
    pub fn new(id: impl Into<String>) -> Self {
        Self(id.into())
    }

    /// 配置合法性：非空、小写 kebab（`[a-z0-9]` 起头，含 `-`），无 `__`。
    pub fn is_valid(&self) -> bool {
        let s = self.0.as_str();
        if s.is_empty() || s.contains("__") {
            return false;
        }
        let mut chars = s.chars();
        let Some(first) = chars.next() else {
            return false;
        };
        if !(first.is_ascii_lowercase() || first.is_ascii_digit()) {
            return false;
        }
        chars.all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '-')
    }
}

impl std::fmt::Display for ServerId {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.0)
    }
}

/// 服务器模式：`shared`（无状态共享，默认有租约）/ `exclusive`（有状态独占）。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum McpMode {
    Shared,
    Exclusive,
}

impl McpMode {
    pub fn as_str(self) -> &'static str {
        match self {
            McpMode::Shared => "shared",
            McpMode::Exclusive => "exclusive",
        }
    }
}

/// 传输种类（配置/面板展示用；具体字段在 mcp-subsystem::config）。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum McpTransportKind {
    Stdio,
    StreamableHttp,
    BlenderLab,
}

impl McpTransportKind {
    pub fn as_str(self) -> &'static str {
        match self {
            McpTransportKind::Stdio => "stdio",
            McpTransportKind::StreamableHttp => "streamable-http",
            McpTransportKind::BlenderLab => "blender-lab",
        }
    }
}

/// 服务器连接状态（面板展示）。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "state", rename_all = "lowercase")]
pub enum ServerState {
    Disabled,
    Connected,
    Failed { reason: String },
}

impl ServerState {
    pub fn label(&self) -> String {
        match self {
            ServerState::Disabled => "disabled".to_string(),
            ServerState::Connected => "connected".to_string(),
            ServerState::Failed { reason } => format!("failed: {reason}"),
        }
    }
}

/// 一条注入工具的声明（core 面；宿主/agent 转成 pi `ToolSpec`）。
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct McpToolDef {
    pub name: String,
    pub label: Option<String>,
    pub description: String,
    pub parameters: serde_json::Value,
}

/// 一次工具调用的结果（宿主面；不依赖 pi 类型）。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct McpCallResult {
    pub text: String,
    pub is_error: bool,
}

impl McpCallResult {
    pub fn ok(text: impl Into<String>) -> Self {
        Self {
            text: text.into(),
            is_error: false,
        }
    }
    pub fn error(text: impl Into<String>) -> Self {
        Self {
            text: text.into(),
            is_error: true,
        }
    }
}

/// 服务器行（版本化快照的原子元素）。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct McpServerView {
    pub id: ServerId,
    pub name: String,
    pub mode: McpMode,
    pub transport: McpTransportKind,
    pub enabled: bool,
    pub templates: Arc<[u64]>,
    pub state: ServerState,
    pub tool_count: usize,
    pub holders: Arc<[SessionId]>,
}

/// MCP 面板快照（版本号由 VM 侧统一发布）。
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
pub struct McpSnapshot {
    pub servers: Arc<[McpServerView]>,
}

/// VM 效果（V1 仅失败提示；GUI 前台泵取件）。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub enum Effect {
    Notice(Option<String>, String),
}

/// 服务 → VM 的命名推口。
pub trait McpEvents: Send + Sync + 'static {
    fn on_snapshot(&self, snapshot: McpSnapshot);
}

/// 闭包 → 命名端口适配（内部/测试转换用）。
pub struct FnMcpEvents<F: Fn(McpSnapshot) + Send + Sync + 'static>(pub F);

impl<F: Fn(McpSnapshot) + Send + Sync + 'static> McpEvents for FnMcpEvents<F> {
    fn on_snapshot(&self, snapshot: McpSnapshot) {
        (self.0)(snapshot)
    }
}

/// MCP 服务端口（agent/宿主消费）。
///
/// - `attach_session`：登记会话绑定模板 → 授予默认租约（shared 自动 /
///   exclusive 无）+ 返回反向勾选该模板的服务器工具声明；
/// - `detach_session`：关闭会话 → 释放其全部租约（tell）；
/// - `call_tool`：闸门检查后转上游（无租约/被剥夺 → `is_error` 结果，
///   不触达上游）。
pub trait McpServicePort: Send + Sync + Any + 'static {
    fn attach_session(&self, session: SessionId, template: u64) -> PortFuture<Vec<McpToolDef>>;
    fn detach_session(&self, session: SessionId) -> bool;
    fn call_tool(
        &self,
        session: SessionId,
        tool_name: String,
        args: serde_json::Value,
    ) -> PortFuture<McpCallResult>;
    fn bind_workspace(&self, dir: PathBuf) -> bool;
    fn set_templates(&self, server: ServerId, templates: Vec<u64>) -> bool;
    fn set_enabled(&self, server: ServerId, enabled: bool) -> bool;
    fn grant(&self, server: ServerId, session: SessionId) -> bool;
    fn revoke(&self, server: ServerId, session: SessionId) -> bool;
    fn reconnect(&self, server: ServerId) -> bool;
    fn snapshot(&self) -> PortFuture<McpSnapshot>;
}

/// 面板下拉用的会话候选项（id + 展示名）。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SessionChoice {
    pub id: SessionId,
    pub label: String,
}

/// 面板模板勾选候选项（模板 id + 名字）。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct TemplateChoice {
    pub id: u64,
    pub label: String,
}

/// MCP VM 端口（面板/GUI 消费）。
pub trait McpVm: Send + Sync + Any + 'static {
    fn version(&self) -> u64;
    fn snapshot(&self) -> Option<Arc<McpSnapshot>>;
    fn watch(&self, subscriber: Arc<dyn McpEvents>) -> bool;
    fn take_effects(&self) -> Vec<Effect>;
    fn session_choices(&self) -> Vec<SessionChoice>;
    fn template_choices(&self) -> Vec<TemplateChoice>;
    fn bind_workspace(&self, dir: PathBuf) -> bool;
    fn set_templates(&self, server: ServerId, templates: Vec<u64>) -> bool;
    fn set_enabled(&self, server: ServerId, enabled: bool) -> bool;
    fn grant(&self, server: ServerId, session: SessionId) -> bool;
    fn revoke(&self, server: ServerId, session: SessionId) -> bool;
    fn reconnect(&self, server: ServerId) -> bool;
}

/// MCP 服务端口键（agent 建会话/关会话/执行调用消费）。
pub const MCP_SERVICE_KEY: crate::skeleton::PortKey<dyn McpServicePort> =
    crate::skeleton::PortKey::new("mcp.service");

/// MCP VM 端口键（面板消费）。
pub const MCP_VM_KEY: crate::skeleton::PortKey<dyn McpVm> = crate::skeleton::PortKey::new("mcp.vm");

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn server_id_validation() {
        assert!(ServerId::new("blender").is_valid());
        assert!(ServerId::new("ue-mcp").is_valid());
        assert!(!ServerId::new("").is_valid());
        assert!(!ServerId::new("Blender").is_valid());
        assert!(
            !ServerId::new("a__b").is_valid(),
            "双下划线会破坏工具名切分"
        );
        assert!(!ServerId::new("a_b").is_valid());
        assert!(!ServerId::new("-a").is_valid());
    }

    #[test]
    fn snapshot_round_trip() {
        let snap = McpSnapshot {
            servers: Arc::from(vec![McpServerView {
                id: ServerId::new("blender"),
                name: "Blender".into(),
                mode: McpMode::Exclusive,
                transport: McpTransportKind::BlenderLab,
                enabled: true,
                templates: Arc::from(vec![0u64, 2]),
                state: ServerState::Connected,
                tool_count: 4,
                holders: Arc::from(vec![SessionId(3)]),
            }]),
        };
        let json = serde_json::to_string(&snap).expect("serialize");
        let back: McpSnapshot = serde_json::from_str(&json).expect("deserialize");
        assert_eq!(back, snap);
    }

    #[test]
    fn tool_name_helper_uses_reserved_prefix() {
        assert_eq!(
            tool_name("blender", "execute_code"),
            "mcp__blender__execute_code"
        );
        assert_eq!(
            parse_tool_name("mcp__blender__execute_code"),
            Some(("blender", "execute_code"))
        );
        assert_eq!(parse_tool_name("ask_user"), None);
        assert_eq!(parse_tool_name("mcp__only"), None);
    }
}

/// 拼出 `mcp__<server>__<tool>` 工具名。
pub fn tool_name(server: &str, tool: &str) -> String {
    format!("mcp__{server}__{tool}")
}

/// 拆分 `mcp__<server>__<tool>`；非该形状 → `None`（工具名内的 `__` 归 tool）。
pub fn parse_tool_name(name: &str) -> Option<(&str, &str)> {
    let rest = name.strip_prefix("mcp__")?;
    let (server, tool) = rest.split_once("__")?;
    if server.is_empty() || tool.is_empty() {
        return None;
    }
    Some((server, tool))
}
