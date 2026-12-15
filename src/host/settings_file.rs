//! 应用全局设置文件的**宿主半边**（change add-global-settings design D6：
//! 与 `theme_preference` 同款的 IO/状态拆半）。
//!
//! - **文件镜像 IO** —— `load_at` / `save_at` / `default_path` /
//!   落盘形态（`SETTINGS_VERSION`），与 `theme_preference.json` /
//!   `workspace_history.json` 同目录、同语义（缺失/不可读/不可解析/
//!   版本不符 → 默认值，**永不阻断启动** —— spec
//!   `global-settings`: falls back to defaults）。
//!
//! 纯状态（`AppSettings`）与每 spawn 解析住 `crate::vm::settings` ——
//! 本半边只 import，不回灌状态。
//!
//! **单写者纪律**：`settings.json` 的唯一写入口是
//! [`save_at`]，其唯一生产调用点是 `TerminalApp::save_pi_agent_path`
//! （设置面板 Save 缝）—— 其余组件（含工厂/会话）只读共享句柄。
//!
//! **测试路径纪律**（`workspace/history.rs` / `theme_preference` 同款）：
//! `cfg(test)` 的 [`default_path`] 是**进程独享**临时路径 —— 会写文件的
//! 测试必须注入自己的 temp 路径，默认路径只服务"无文件 → 默认值"前提
//! （同进程共享，不用于断言写入）。

use std::path::{Path, PathBuf};

use crate::vm::settings::AppSettings;

/// 偏好文件格式版本（对齐 `History::version` 的纪律: 不认识 → 默认值）。
pub const SETTINGS_VERSION: u32 = 1;

/// 落盘形态（`version` + 数据字段），结构纪律对齐 `StoredPreference`。
#[derive(Debug, serde::Serialize, serde::Deserialize)]
struct StoredSettings {
    version: u32,
    pi_agent_path: String,
}

/// 读设置: 缺失/解析失败/版本不符 → 默认值（便利数据语义, 永不 Err）。
pub fn load_at(path: &Path) -> AppSettings {
    std::fs::read_to_string(path)
        .ok()
        .and_then(|c| serde_json::from_str::<StoredSettings>(&c).ok())
        .filter(|s| s.version == SETTINGS_VERSION)
        .map(|s| AppSettings {
            pi_agent_path: s.pi_agent_path,
        })
        .unwrap_or_default()
}

/// 写设置: 建父目录 + pretty JSON（失败返回描述, 调用方按便利数据语义
/// 上抛给面板行内错误 —— spec 面向的是"值被持久化", 写失败须点名）。
pub fn save_at(settings: &AppSettings, path: &Path) -> Result<(), String> {
    if let Some(parent) = path.parent().filter(|p| !p.as_os_str().is_empty()) {
        std::fs::create_dir_all(parent).map_err(|e| format!("mkdir {}: {e}", parent.display()))?;
    }
    let stored = StoredSettings {
        version: SETTINGS_VERSION,
        pi_agent_path: settings.pi_agent_path.clone(),
    };
    let json = serde_json::to_string_pretty(&stored).map_err(|e| format!("serialize: {e}"))?;
    std::fs::write(path, json).map_err(|e| format!("write {}: {e}", path.display()))
}

/// 全局设置文件路径。
///
/// - 正式: 平台应用数据目录（macOS: `~/Library/Application Support/
///   com.balabala.balabala-agent-gui/`），`directories` crate 解析 ——
///   与 `theme_preference.json` 同目录（design D2: 全局而非工作区）。
/// - 测试 (`cfg(test)`): 进程独享临时路径（见模块 doc 的写纪律）。
pub fn default_path() -> PathBuf {
    #[cfg(test)]
    {
        std::env::temp_dir().join(format!(
            "balabala-settings-{}.json",
            std::process::id()
        ))
    }
    #[cfg(not(test))]
    {
        directories::ProjectDirs::from("com.balabala", "", "balabala-agent-gui")
            .map(|d| d.data_dir().join("settings.json"))
            .unwrap_or_else(|| PathBuf::from("settings.json"))
    }
}

/// 保存前校验（spec `global-settings`: the value MUST name an existing
/// file to be persisted）: 空串（trim 后）= 未配置语义不成立 → Err 点名；
/// 非空必须指名**已存在且是文件**的路径。
pub fn validate_agent_path(value: &str) -> Result<(), String> {
    let trimmed = value.trim();
    if trimmed.is_empty() {
        return Err("pi agent 路径不能为空（须指名已存在的文件）".to_string());
    }
    if Path::new(trimmed).is_file() {
        Ok(())
    } else {
        Err(format!("pi agent 路径无效 (文件不存在): {trimmed}"))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::{SystemTime, UNIX_EPOCH};

    /// 每测独享文件（pid + 纳秒, theme_preference 同款）—— 并行不互踩。
    fn temp_file(name: &str) -> PathBuf {
        std::env::temp_dir().join(format!(
            "settings-file-{name}-{}-{}.json",
            std::process::id(),
            SystemTime::now()
                .duration_since(UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ))
    }

    #[test]
    fn missing_file_yields_defaults() {
        let path = temp_file("missing");
        let _ = std::fs::remove_file(&path); // 保证不存在
        assert_eq!(
            load_at(&path),
            AppSettings::default(),
            "缺失 = 默认（pi_agent_path 为空）"
        );
    }

    #[test]
    fn invalid_json_yields_defaults() {
        let path = temp_file("corrupt");
        std::fs::write(&path, "{ not json").expect("write");
        assert_eq!(load_at(&path), AppSettings::default(), "损坏 = 默认");
        let _ = std::fs::remove_file(&path);
    }

    #[test]
    fn unknown_version_yields_defaults() {
        let path = temp_file("version");
        std::fs::write(&path, r#"{"version":99,"pi_agent_path":"/x/pi"}"#).expect("write");
        assert_eq!(load_at(&path), AppSettings::default(), "版本不符 = 默认");
        let _ = std::fs::remove_file(&path);
    }

    #[test]
    fn roundtrip_preserves_non_default_pi_agent_path() {
        let path = temp_file("roundtrip");
        let saved = AppSettings {
            pi_agent_path: "/opt/pi/bin/pi".to_string(),
        };
        save_at(&saved, &path).expect("save");
        assert_eq!(load_at(&path), saved, "存后即读 = 同值");
        let _ = std::fs::remove_file(&path);
    }

    #[test]
    fn save_creates_parent_dirs() {
        let dir = std::env::temp_dir().join(format!(
            "settings-dir-{}-{}",
            std::process::id(),
            SystemTime::now()
                .duration_since(UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        let path = dir.join("nested/settings.json");
        save_at(&AppSettings::default(), &path).expect("mkdir + write");
        assert!(path.is_file(), "父目录被创建且文件落盘");
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// spec 场景: valid path persists / invalid 不落 —— 校验口的判决面。
    #[test]
    fn validate_requires_existing_file() {
        let dir = std::env::temp_dir().join(format!(
            "settings-validate-{}-{}",
            std::process::id(),
            SystemTime::now()
                .duration_since(UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        std::fs::create_dir_all(&dir).expect("mkdir");
        let file = dir.join("pi");
        std::fs::write(&file, "#!/bin/sh\n").expect("write");

        assert!(validate_agent_path(file.to_str().unwrap()).is_ok(), "已存在文件 = Ok");
        assert!(
            validate_agent_path(dir.to_str().unwrap()).is_err(),
            "目录不是文件 = Err"
        );
        let missing = dir.join("ghost-pi");
        let err = validate_agent_path(missing.to_str().unwrap()).expect_err("不存在 = Err");
        assert!(
            err.contains(missing.to_str().unwrap()),
            "Err 点名无效路径（spec: error naming the invalid path）: {err}"
        );
        let err = validate_agent_path("   ").expect_err("空 = Err");
        assert!(err.contains("不能为空"), "空串点名: {err}");
        let _ = std::fs::remove_dir_all(&dir);
    }
}
