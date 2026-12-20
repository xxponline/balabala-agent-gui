//! 应用全局设置（薄壳）：纯状态与解析优先序已迁 `core::config::settings`
//! （阶段 A task 2.3）；平台默认解析（`pi_shell_rs::rpc::resolve_binary`）
//! 由宿主在此注入，既有 `crate::vm::settings::*` 路径保持不变。

pub use app_core::config::settings::{AppSettings, SettingsHandle};

/// 每 spawn 的二进制解析（优先序见 `core::config::settings::resolve_agent_bin_with`；
/// 平台默认分支 = `pi_shell_rs::rpc::resolve_binary()`）。
pub fn resolve_agent_bin(configured: &str, env_pi_bin: Option<&str>) -> Result<String, String> {
    app_core::config::settings::resolve_agent_bin_with(configured, env_pi_bin, || {
        pi_shell_rs::rpc::resolve_binary()
    })
}

#[cfg(test)]
mod vm_tests {
    use super::*;
    use std::time::{SystemTime, UNIX_EPOCH};

    fn temp_file(name: &str) -> std::path::PathBuf {
        std::env::temp_dir().join(format!(
            "vm-settings-{name}-{}-{}.json",
            std::process::id(),
            SystemTime::now()
                .duration_since(UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ))
    }

    /// 启动无文件 → 默认 `pi_agent_path` 空; 存盘值 → 回灌进 VM。
    #[test]
    fn startup_load_yields_default_or_saved_value() {
        let path = temp_file("startup");
        let _ = std::fs::remove_file(&path);

        let mut vm = AppSettings::default();
        vm.note_loaded(crate::host::settings_file::load_at(&path));
        assert_eq!(vm.pi_agent_path, "", "无设置文件 = 默认空 (未配置)");

        let saved = AppSettings {
            pi_agent_path: "/opt/pi/bin/pi".to_string(),
        };
        crate::host::settings_file::save_at(&saved, &path).expect("save");
        let mut vm2 = AppSettings::default();
        vm2.note_loaded(crate::host::settings_file::load_at(&path));
        assert_eq!(vm2, saved, "存盘值加载进 VM");

        let _ = std::fs::remove_file(&path);
    }

    /// 平台默认分支逐字节等于 `pi_shell_rs::rpc::resolve_binary()`。
    #[test]
    fn platform_branch_matches_pi_resolver() {
        let got = resolve_agent_bin("", None).expect("平台解析");
        assert_eq!(got, pi_shell_rs::rpc::resolve_binary());
    }
}
