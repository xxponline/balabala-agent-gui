//! workspace 下每服务一文件的配置约定（change `service-config` D1/D2；
//! 抽取自 `src/settings/config_file.rs` — 见 change `cpp-language-subsystem`
//! design D11: 服务 crate 无法依赖 binary, 故帮助函数住 workspace 共享 crate）。
//!
//! **单一写者纪律 (design D5/D6)**: `.balabala.<service>.json` 只由拥有它的
//! **服务**调用 [`save`] 写入 — 面板/视图没有写路径, 一切修改经总线 ask
//! 交服务落盘 (spec: Each service owns its own workspace config file)。
//!
//! **service id 即文件名**: id 直接拼进文件名 — 改 id = 搁浅旧文件
//! (旧文件不再被读取, 无迁移)。id 是服务的稳定标识, 不应更名。
//!
//! **版本回落 (design D2)**: 文件带 `"version": 1` 信封; 缺失/坏 JSON/
//! 版本不符一律 [`load`] → `None`, 调用方回落默认值 — 永不阻断启动
//! (spec: Unreadable service config resolves to defaults)。

pub mod settings;

use std::path::{Path, PathBuf};

/// 配置文件格式版本。不认识的版本 → [`load`] 返回 `None`。
pub const CONFIG_VERSION: u32 = 1;

/// 服务配置文件路径: `<workspace_dir>/.balabala.<service_id>.json`。
///
/// 文件名即身份 — 见模块文档「service id 即文件名」。
pub fn path(workspace_dir: &Path, service_id: &str) -> PathBuf {
    workspace_dir.join(format!(".balabala.{service_id}.json"))
}

/// 信封: 未知版本可解析出来再判, 坏 JSON 解析即失败 — 两者都回落 `None`。
#[derive(serde::Serialize, serde::Deserialize)]
struct Envelope<T> {
    version: u32,
    value: T,
}

/// 读配置: 缺失 / 读失败 / 坏 JSON / 版本不符 → `None` (回落默认)。
pub fn load<T: serde::de::DeserializeOwned>(path: &Path) -> Option<T> {
    let text = std::fs::read_to_string(path).ok()?;
    let envelope: Envelope<T> = serde_json::from_str(&text).ok()?;
    (envelope.version == CONFIG_VERSION).then_some(envelope.value)
}

/// 写配置 — **服务侧唯一写点** (design D5: 面板无写路径)。
///
/// 文件不存在则创建; 上层不负责建目录 (workspace 目录必然在场)。
pub fn save<T: serde::Serialize>(path: &Path, value: &T) -> Result<(), String> {
    let envelope = Envelope {
        version: CONFIG_VERSION,
        value,
    };
    let text = serde_json::to_string_pretty(&envelope).map_err(|e| e.to_string())?;
    std::fs::write(path, text).map_err(|e| format!("write {}: {e}", path.display()))
}

#[cfg(test)]
mod tests {
    use super::*;

    /// pid 隔离的临时文件 (theme_preference/workspace history 同款纪律)。
    fn temp_file(tag: &str) -> PathBuf {
        std::env::temp_dir().join(format!("scfg-{tag}-{}.json", std::process::id()))
    }

    /// 四路之一: 缺失 → None。
    #[test]
    fn missing_file_loads_none() {
        let p = temp_file("missing");
        let _ = std::fs::remove_file(&p);
        assert_eq!(load::<String>(&p), None, "缺失文件回落默认");
    }

    /// 四路之二: 坏 JSON → None (不阻断)。
    #[test]
    fn corrupt_json_loads_none() {
        let p = temp_file("corrupt");
        std::fs::write(&p, "{oops").expect("写坏文件");
        assert_eq!(load::<String>(&p), None, "坏 JSON 回落默认");
        let _ = std::fs::remove_file(&p);
    }

    /// 四路之三: 版本不符 / 缺版本字段 → None。
    #[test]
    fn unknown_version_loads_none() {
        let p = temp_file("version");
        std::fs::write(&p, r#"{"version": 99, "value": "x"}"#).expect("写未知版本");
        assert_eq!(load::<String>(&p), None, "未知版本回落默认");
        std::fs::write(&p, r#"{"value": "x"}"#).expect("写缺版本");
        assert_eq!(load::<String>(&p), None, "缺版本字段回落默认");
        let _ = std::fs::remove_file(&p);
    }

    /// 四路之四: 正常写读 roundtrip + 路径形状。
    #[test]
    fn save_load_roundtrip() {
        let p = temp_file("roundtrip");
        let _ = std::fs::remove_file(&p);
        save(&p, &"hello".to_string()).expect("写入");
        assert_eq!(load::<String>(&p), Some("hello".to_string()), "写读一致");
        // 信封带版本 (spec: carries a format version)
        let text = std::fs::read_to_string(&p).expect("读回");
        assert!(text.contains(r#""version": 1"#), "信封带当前版本: {text}");
        let _ = std::fs::remove_file(&p);

        // 路径形状: service id 即文件名
        let ws = Path::new("/ws");
        assert_eq!(
            path(ws, "clangd").file_name().unwrap().to_str().unwrap(),
            ".balabala.clangd.json",
            "文件名 = .balabala.<service_id>.json"
        );
    }
}
