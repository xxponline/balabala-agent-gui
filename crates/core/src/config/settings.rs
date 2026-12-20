//! 应用全局设置的**纯状态半边**（原 `src/vm/settings.rs`，阶段 A 迁入
//! `core::config::settings`）。
//!
//! - 全局便利数据存 `<ProjectDirs>/settings.json`（IO 半边住宿主
//!   `crate::host::settings_file`）：缺失/损坏/版本不符一律回落默认
//!   （`pi_agent_path` 空 = 未配置），不致命。
//! - 单写者纪律：`AppSettings` 真源是 `Arc<RwLock<AppSettings>>` 共享句柄
//!   （装配期建于宿主装配，工厂与面板共持一份）——写入点只有两处：启动
//!   回灌 [`AppSettings::note_loaded`] 与面板保存。会话工厂只读，且每次
//!   spawn 重读（晚绑定）。
//! - 平台默认解析（`pi_shell_rs::rpc::resolve_binary`）不进 core：本模块
//!   提供 [`resolve_agent_bin_with`]（注入平台解析闭包，纯函数），宿主的
//!   `crate::vm::settings::resolve_agent_bin` 是它的薄壳。

use std::path::Path;
use std::sync::{Arc, RwLock};

/// 应用全局设置状态（数据本体）。
///
/// `pi_agent_path` 默认空串 = 未配置（回落 `PI_BIN` → 平台解析）。
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct AppSettings {
    /// pi agent 二进制路径（空 = 未配置；保存时必须指名已存在文件）。
    pub pi_agent_path: String,
}

/// 共享句柄（晚绑定）：工厂每 spawn 读、面板保存写。
pub type SettingsHandle = Arc<RwLock<AppSettings>>;

impl AppSettings {
    /// 启动回灌：宿主读盘结果作参数进来（只回灌不发起；落盘语义在宿主
    /// 半边）。
    pub fn note_loaded(&mut self, loaded: AppSettings) {
        *self = loaded;
    }
}

/// 保存前校验（spec `global-settings`: the value MUST name an existing
/// file to be persisted）：空串（trim 后）= 未配置语义不成立 → Err 点名；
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

/// 每 spawn 的二进制解析（优先序 + 硬失败，注入平台默认解析闭包）：
///
/// 1. 配置路径**非空** → 必须指名已存在文件，否则 `Err` 点名该路径
///    （**不回退** `PI_BIN`/PATH）；
/// 2. 配置为空 → 非空 `PI_BIN` → 用它；
/// 3. 否则 `platform_default()`（宿主传 `pi_shell_rs::rpc::resolve_binary()`）。
pub fn resolve_agent_bin_with(
    configured: &str,
    env_pi_bin: Option<&str>,
    platform_default: impl FnOnce() -> String,
) -> Result<String, String> {
    if !configured.is_empty() {
        // 硬失败: 校验不过即 Err 点名（无回退）。
        validate_agent_path(configured)?;
        return Ok(configured.to_string());
    }
    if let Some(bin) = env_pi_bin.filter(|b| !b.is_empty()) {
        return Ok(bin.to_string());
    }
    Ok(platform_default())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::{SystemTime, UNIX_EPOCH};

    fn temp_file(name: &str) -> std::path::PathBuf {
        std::env::temp_dir().join(format!(
            "core-settings-{name}-{}-{}.json",
            std::process::id(),
            SystemTime::now()
                .duration_since(UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ))
    }

    fn platform() -> String {
        "pi-platform-default".to_string()
    }

    /// 例 1: 配置路径赢过 `PI_BIN`（已存在文件的配置路径压过注入的环境值）。
    #[test]
    fn configured_path_wins_over_env() {
        let dir = std::env::temp_dir().join(format!(
            "resolve-win-{}-{}",
            std::process::id(),
            SystemTime::now()
                .duration_since(UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        std::fs::create_dir_all(&dir).expect("mkdir");
        let file = dir.join("pi");
        std::fs::write(&file, "#!/bin/sh\n").expect("write");

        let got = resolve_agent_bin_with(file.to_str().unwrap(), Some("/env/bin/pi"), platform)
            .expect("有效配置路径");
        assert_eq!(got, file.to_string_lossy(), "配置路径压过 PI_BIN");

        let _ = std::fs::remove_dir_all(&dir);
    }

    /// 例 2: 配置为空 → 非空 `PI_BIN`；空串 PI_BIN = 未设置 → 平台解析。
    #[test]
    fn empty_configured_keeps_env_bin() {
        let got = resolve_agent_bin_with("", Some("/env/bin/pi"), platform).expect("PI_BIN 生效");
        assert_eq!(got, "/env/bin/pi", "空配置 → PI_BIN");
        let got = resolve_agent_bin_with("", Some(""), platform).expect("空串视为未设置");
        assert_eq!(got, platform(), "空串 PI_BIN → 平台解析");
    }

    /// 例 3: 全空 → 直接走平台默认解析。
    #[test]
    fn nothing_configured_reproduces_todays_behavior() {
        let got = resolve_agent_bin_with("", None, platform).expect("平台解析");
        assert_eq!(got, platform(), "空配置 + 无 PI_BIN = 平台解析");
    }

    /// 硬失败：非空配置指名不存在的文件 → `Err` 点名该路径，不回退环境变量。
    #[test]
    fn stale_configured_path_fails_without_fallback() {
        let stale = "/nonexistent/stale-pi-binary-xyz";
        let err = resolve_agent_bin_with(stale, Some("/env/bin/pi"), platform)
            .expect_err("陈旧路径必须失败");
        assert!(err.contains(stale), "Err 点名无效路径: {err}");
    }

    /// 晚绑定：句柄值在两次解析之间被改 → 第二次用新值。
    #[test]
    fn handle_value_change_between_resolutions_is_picked_up() {
        let handle: SettingsHandle = Arc::new(RwLock::new(AppSettings::default()));

        let first = {
            let s = handle.read().expect("settings lock");
            resolve_agent_bin_with(&s.pi_agent_path, None, platform).expect("resolve")
        };
        assert_eq!(first, platform(), "初值 = 平台解析");

        let dir = std::env::temp_dir().join(format!(
            "late-bind-{}-{}",
            std::process::id(),
            SystemTime::now()
                .duration_since(UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        std::fs::create_dir_all(&dir).expect("mkdir");
        let file = dir.join("pi");
        std::fs::write(&file, "#!/bin/sh\n").expect("write");
        handle
            .write()
            .expect("settings lock")
            .note_loaded(AppSettings {
                pi_agent_path: file.to_string_lossy().into_owned(),
            });

        let second = {
            let s = handle.read().expect("settings lock");
            resolve_agent_bin_with(&s.pi_agent_path, None, platform).expect("resolve")
        };
        assert_eq!(second, file.to_string_lossy(), "第二次解析用上改后的新值");

        let _ = std::fs::remove_dir_all(&dir);
    }

    /// 校验函数：空串拒绝、不存在文件拒绝、存在文件接受。
    #[test]
    fn validate_agent_path_rules() {
        assert!(validate_agent_path("   ").is_err());
        assert!(validate_agent_path("/nonexistent/x").is_err());
        let f = temp_file("validate");
        std::fs::write(&f, "x").expect("write");
        assert!(validate_agent_path(f.to_str().unwrap()).is_ok());
        let _ = std::fs::remove_file(&f);
    }
}
