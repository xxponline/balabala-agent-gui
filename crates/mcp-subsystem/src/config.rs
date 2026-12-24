//! 工作区 MCP 服务器配置（`.balabala.mcp.json`，信封经 `app_core::config`）。
//!
//! **单一写者**：仅 [`McpService`](crate::service) 调 [`save`]；面板无写路径。
//! **回落**：缺失 / 读失败 / 坏 JSON / 版本不符 / 校验失败（重名、非法 id）
//! 一律解析为空列表（`McpConfig::default()`），不阻断启动。

use std::path::{Path, PathBuf};

use app_core::contract::mcp::{McpMode, ServerId};
use app_core::serde::{Deserialize, Serialize};

/// 传输配置（change add-mcp-settings-panel D2：定义已上移契约，本模块
/// 重导出保持 `config::McpTransportConfig` 旧路径可用；JSON 形状不变）。
pub use app_core::contract::mcp::McpTransportConfig;

/// 服务 id（文件名 = `.balabala.mcp.json`）。
pub const SERVICE_ID: &str = "mcp";

fn default_true() -> bool {
    true
}

/// 单个服务器配置。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(crate = "app_core::serde")]
pub struct McpServerConfig {
    pub id: ServerId,
    pub name: String,
    pub mode: McpMode,
    #[serde(default = "default_true")]
    pub enabled: bool,
    /// 反向勾选的模板 id 列表（模板不带 MCP 字段）。
    #[serde(default)]
    pub templates: Vec<u64>,
    pub transport: McpTransportConfig,
}

/// 配置文件载荷。
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(crate = "app_core::serde")]
pub struct McpConfig {
    #[serde(default)]
    pub servers: Vec<McpServerConfig>,
}

impl McpConfig {
    /// 语义校验：id 合法且唯一、名称非空、stdio command 非空、http url 非空。
    pub fn validate(&self) -> Result<(), String> {
        let mut seen = std::collections::HashSet::new();
        for s in &self.servers {
            if !s.id.is_valid() {
                return Err(format!("invalid server id: {}", s.id.0));
            }
            if !seen.insert(s.id.clone()) {
                return Err(format!("duplicate server id: {}", s.id.0));
            }
            if s.name.trim().is_empty() {
                return Err(format!("empty server name: {}", s.id.0));
            }
            match &s.transport {
                McpTransportConfig::Stdio { command, .. } if command.trim().is_empty() => {
                    return Err(format!("empty stdio command: {}", s.id.0));
                }
                McpTransportConfig::StreamableHttp { url, .. } if url.trim().is_empty() => {
                    return Err(format!("empty streamable-http url: {}", s.id.0));
                }
                _ => {}
            }
        }
        Ok(())
    }
}

/// 配置文件路径：`<ws>/.balabala.mcp.json`。
pub fn path(workspace_dir: &Path) -> PathBuf {
    app_core::config::path(workspace_dir, SERVICE_ID)
}

/// 读配置（缺失/坏/版本不符/校验失败 → 空列表，不阻断启动）。
pub fn load(workspace_dir: &Path) -> McpConfig {
    let p = path(workspace_dir);
    match app_core::config::load::<McpConfig>(&p) {
        Some(cfg) => match cfg.validate() {
            Ok(()) => cfg,
            Err(err) => {
                app_core::log::warn!("mcp config rejected ({}): {err}", p.display());
                McpConfig::default()
            }
        },
        None => {
            if p.exists() {
                app_core::log::warn!(
                    "mcp config unreadable or unknown version ({}), falling back to empty",
                    p.display()
                );
            }
            McpConfig::default()
        }
    }
}

/// 写配置（仅服务调用；写前校验）。
pub fn save(workspace_dir: &Path, cfg: &McpConfig) -> Result<(), String> {
    cfg.validate()?;
    app_core::config::save(&path(workspace_dir), cfg)
}

#[cfg(test)]
mod tests {
    use super::*;
    use app_core::contract::mcp::McpTransportKind;
    use std::collections::BTreeMap;

    fn temp_ws(tag: &str) -> PathBuf {
        let p = std::env::temp_dir().join(format!("mcp-cfg-{tag}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&p);
        std::fs::create_dir_all(&p).expect("create temp ws");
        p
    }

    fn sample() -> McpConfig {
        McpConfig {
            servers: vec![McpServerConfig {
                id: ServerId::new("blender"),
                name: "Blender".into(),
                mode: McpMode::Exclusive,
                enabled: true,
                templates: vec![0, 2],
                transport: McpTransportConfig::BlenderLab {
                    host: "127.0.0.1".into(),
                    port: 9876,
                    connect_timeout_s: 10,
                    timeout_s: 600,
                },
            }],
        }
    }

    #[test]
    fn save_load_round_trip_and_path_shape() {
        let ws = temp_ws("roundtrip");
        assert_eq!(
            path(&ws).file_name().unwrap().to_str().unwrap(),
            ".balabala.mcp.json"
        );
        let cfg = sample();
        save(&ws, &cfg).expect("save");
        assert_eq!(load(&ws), cfg);
        let text = std::fs::read_to_string(path(&ws)).expect("read");
        assert!(text.contains(r#""version": 1"#));
        let _ = std::fs::remove_dir_all(&ws);
    }

    #[test]
    fn missing_corrupt_and_unknown_version_load_empty() {
        let ws = temp_ws("degrade");
        assert_eq!(load(&ws), McpConfig::default(), "missing");
        std::fs::write(path(&ws), "{oops").expect("write corrupt");
        assert_eq!(load(&ws), McpConfig::default(), "corrupt");
        std::fs::write(path(&ws), r#"{"version": 99, "value": {"servers": []}}"#)
            .expect("write unknown version");
        assert_eq!(load(&ws), McpConfig::default(), "unknown version");
        let _ = std::fs::remove_dir_all(&ws);
    }

    #[test]
    fn duplicate_and_invalid_ids_rejected() {
        let mut cfg = sample();
        cfg.servers.push(cfg.servers[0].clone());
        let err = cfg.validate().expect_err("duplicate id");
        assert!(err.contains("duplicate"), "{err}");

        let mut bad = sample();
        bad.servers[0].id = ServerId::new("Bad__Id");
        assert!(bad.validate().is_err());

        let ws = temp_ws("dup-save");
        let mut cfg = sample();
        cfg.servers.push(cfg.servers[0].clone());
        assert!(save(&ws, &cfg).is_err(), "save validates");
        let _ = std::fs::remove_dir_all(&ws);
    }

    #[test]
    fn transports_tagged_shape_round_trip() {
        let cfg = McpConfig {
            servers: vec![
                McpServerConfig {
                    id: ServerId::new("local"),
                    name: "Local".into(),
                    mode: McpMode::Shared,
                    enabled: true,
                    templates: vec![],
                    transport: McpTransportConfig::Stdio {
                        command: "mcp-server".into(),
                        args: vec!["--stdio".into()],
                        env: BTreeMap::new(),
                        cwd: None,
                    },
                },
                McpServerConfig {
                    id: ServerId::new("remote"),
                    name: "Remote".into(),
                    mode: McpMode::Shared,
                    enabled: false,
                    templates: vec![1],
                    transport: McpTransportConfig::StreamableHttp {
                        url: "http://127.0.0.1:8080/mcp".into(),
                        headers: BTreeMap::new(),
                    },
                },
            ],
        };
        let json = app_core::serde_json::to_string(&cfg).expect("serialize");
        assert!(json.contains(r#""type":"stdio""#), "{json}");
        assert!(json.contains(r#""type":"streamable-http""#), "{json}");
        let back: McpConfig = app_core::serde_json::from_str(&json).expect("parse");
        assert_eq!(back, cfg);
        assert_eq!(cfg.servers[0].transport.kind(), McpTransportKind::Stdio);
    }
}

#[cfg(test)]
mod doc_tests {
    use super::*;
    use app_core::contract::mcp::McpTransportKind;

    /// 任务 3.4：`Docs/mcp-subsystem.md` 的配置示例能通过配置加载器解析
    /// （三台服务器、三种传输各一）。
    #[test]
    fn documented_config_example_loads() {
        let doc =
            std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../Docs/mcp-subsystem.md");
        let text = std::fs::read_to_string(&doc).expect("read docs");
        let start = text.find("```json").expect("json fence") + "```json".len();
        let rest = &text[start..];
        let end = rest.find("```").expect("fence end");
        let example = &rest[..end];
        let ws = std::env::temp_dir().join(format!("mcp-doc-ws-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&ws);
        std::fs::create_dir_all(&ws).expect("ws");
        std::fs::write(path(&ws), example).expect("write example");
        let cfg = load(&ws);
        assert_eq!(cfg.servers.len(), 3, "文档示例应解析出三台服务器");
        let kinds: Vec<McpTransportKind> = cfg.servers.iter().map(|s| s.transport.kind()).collect();
        assert_eq!(
            kinds,
            vec![
                McpTransportKind::Stdio,
                McpTransportKind::StreamableHttp,
                McpTransportKind::BlenderLab
            ]
        );
        let _ = std::fs::remove_dir_all(&ws);
    }
}
