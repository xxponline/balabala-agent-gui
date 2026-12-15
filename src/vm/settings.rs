//! 应用全局设置的**纯状态半边**（change add-global-settings design D6：
//! 原 IO 半边住 `crate::host::settings_file`）。
//!
//! add-global-settings design D2/D3: 全局便利数据存
//! `<ProjectDirs>/settings.json`（路径与读写语义见宿主半边）：缺失/损坏/
//! 版本不符一律回落默认（`pi_agent_path` 空 = 未配置），不致命。首个设置
//! 是 **pi agent 二进制路径**（spec `global-settings`: resolution of the
//! pi agent binary path including precedence and failure semantics）。
//!
//! **单写者纪律**（宿主半边模块 doc 同款点名）：`AppSettings` 真源是
//! `Arc<RwLock<AppSettings>>` 共享句柄（装配期建于 `Domains::bootstrap`，
//! 工厂与面板共持一份）——写入点只有两处：启动回灌
//! [`AppSettings::note_loaded`] 与面板保存（`TerminalApp::
//! save_pi_agent_path`）。会话工厂**只读**，且每次 spawn 重读（design D4
//! 晚绑定：保存 → 下一个会话即用，无需重启）。
//!
//! **测试路径纪律**：写文件的测试必须注入自己的 temp 路径（同进程共享
//! 的 `default_path` 只服务"无文件 → 默认值"前提）——见宿主半边 doc。

use std::sync::{Arc, RwLock};

/// 应用全局设置状态（数据本体；change add-global-settings 落位模型区）。
///
/// `pi_agent_path` 默认空串 = 未配置（spec: Nothing configured keeps
/// today's behavior —— 回落 `PI_BIN` → 平台解析）。serde 形状由宿主半边
/// 的 `StoredSettings` 承担，本类型零迁移负担。
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct AppSettings {
    /// pi agent 二进制路径（空 = 未配置；保存时必须指名已存在文件）。
    pub pi_agent_path: String,
}

/// 共享句柄（design D4 晚绑定）：工厂每 spawn 读、面板保存写。
pub type SettingsHandle = Arc<RwLock<AppSettings>>;

impl AppSettings {
    /// 启动回灌: shell 宿主读盘结果作参数进来（D25 "只回灌不发起" ——
    /// `ThemePrefVM::note_loaded` 同款形状；VM 零 IO，落盘语义在宿主半边）。
    pub fn note_loaded(&mut self, loaded: AppSettings) {
        *self = loaded;
    }
}

/// 每 spawn 的二进制解析（design D3 优先序 + 硬失败）：
///
/// 1. 配置路径**非空** → 必须指名已存在文件，否则 `Err` 点名该路径
///    （**不回退** `PI_BIN`/PATH —— spec: Invalid configured path fails
///    session creation visibly；手输文件路径的全部意义就是被 honored，
///    与 clangd「目录存在才用、否则 PATH」的回落先例刻意不同）；
/// 2. 配置为空 → 非空 `PI_BIN` → 用它；
/// 3. 否则 `pi_shell_rs::rpc::resolve_binary()`（今日行为逐字节：
///    `PI_BIN` → Windows PATH 搜索 → `"pi"`）。
///
/// `env_pi_bin` 注入环境（`resolve_binary_in` 同款纯核心纪律）：生产传
/// `std::env::var("PI_BIN").ok().as_deref()`，测试注入钉优先序而不碰
/// 真实环境（并行测试纪律）。
pub fn resolve_agent_bin(configured: &str, env_pi_bin: Option<&str>) -> Result<String, String> {
    if !configured.is_empty() {
        // 硬失败: 校验不过即 Err 点名（无回退）。
        crate::host::settings_file::validate_agent_path(configured)?;
        return Ok(configured.to_string());
    }
    if let Some(bin) = env_pi_bin.filter(|b| !b.is_empty()) {
        return Ok(bin.to_string());
    }
    Ok(pi_shell_rs::rpc::resolve_binary())
}

#[cfg(test)]
mod vm_tests {
    use super::*;
    use std::time::{SystemTime, UNIX_EPOCH};

    /// 每测独享文件（pid + 纳秒,宿主半边同款）—— 并行不互踩。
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

    /// task 1.2 验收: 启动无文件 → 默认 `pi_agent_path` 空; 存盘值 → 回灌
    /// 进 VM（宿主读盘 → `note_loaded` 的启动接线, D25 只回灌不发起）。
    #[test]
    fn startup_load_yields_default_or_saved_value() {
        let path = temp_file("startup");
        let _ = std::fs::remove_file(&path); // 保证不存在

        // 无文件 → 默认
        let mut vm = AppSettings::default();
        vm.note_loaded(crate::host::settings_file::load_at(&path));
        assert_eq!(vm.pi_agent_path, "", "无设置文件 = 默认空 (未配置)");

        // 存盘值 → 回灌进 VM
        let saved = AppSettings {
            pi_agent_path: "/opt/pi/bin/pi".to_string(),
        };
        crate::host::settings_file::save_at(&saved, &path).expect("save");
        let mut vm2 = AppSettings::default();
        vm2.note_loaded(crate::host::settings_file::load_at(&path));
        assert_eq!(vm2, saved, "存盘值加载进 VM");

        let _ = std::fs::remove_file(&path);
    }

    // ---------- task 2.1: 解析优先序三例 (纯注入, 不碰真实环境) ----------

    /// 例 1: 配置路径赢过 `PI_BIN`（spec: Configured path wins over the
    /// environment）—— 已存在文件的配置路径压过注入的环境值。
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

        let got = resolve_agent_bin(file.to_str().unwrap(), Some("/env/bin/pi"))
            .expect("有效配置路径");
        assert_eq!(got, file.to_string_lossy(), "配置路径压过 PI_BIN");

        let _ = std::fs::remove_dir_all(&dir);
    }

    /// 例 2: 配置为空 → 非空 `PI_BIN`（spec: Empty setting keeps the
    /// environment variable）。
    #[test]
    fn empty_configured_keeps_env_bin() {
        let got = resolve_agent_bin("", Some("/env/bin/pi")).expect("PI_BIN 生效");
        assert_eq!(got, "/env/bin/pi", "空配置 → PI_BIN");
        // 空串 PI_BIN = 未设置（上游 resolve_binary 同口径）→ 落平台解析
        let got = resolve_agent_bin("", Some("")).expect("空串视为未设置");
        assert_eq!(got, pi_shell_rs::rpc::resolve_binary(), "空串 PI_BIN → 平台解析");
    }

    /// 例 3: 全空 → 今日行为逐字节（spec: Nothing configured keeps today's
    /// behavior —— 直接转调 `resolve_binary()`）。
    #[test]
    fn nothing_configured_reproduces_todays_behavior() {
        let got = resolve_agent_bin("", None).expect("平台解析");
        assert_eq!(
            got,
            pi_shell_rs::rpc::resolve_binary(),
            "空配置 + 无 PI_BIN = 与改动前 spawn 路径同一解析"
        );
    }

    /// 硬失败（task 2.2 判决面）: 非空配置指名不存在的文件 → `Err` 点名
    /// 该路径，**不回退**注入的 `PI_BIN`（spec: fails rather than fall
    /// back to the environment variable or PATH）。
    #[test]
    fn stale_configured_path_fails_without_fallback() {
        let stale = "/nonexistent/stale-pi-binary-xyz";
        let err = resolve_agent_bin(stale, Some("/env/bin/pi"))
            .expect_err("陈旧路径必须失败");
        assert!(err.contains(stale), "Err 点名无效路径: {err}");
    }

    /// 晚绑定（task 2.3）: 句柄值在两次解析之间被改 → 第二次用新值
    /// （design D4: 工厂每 spawn 重读, 保存 → 下一个会话即用）。
    #[test]
    fn handle_value_change_between_resolutions_is_picked_up() {
        let handle: SettingsHandle = Arc::new(RwLock::new(AppSettings::default()));

        // 第一次: 空配置 → 平台解析
        let first = {
            let s = handle.read().expect("settings lock");
            resolve_agent_bin(&s.pi_agent_path, None).expect("resolve")
        };
        assert_eq!(first, pi_shell_rs::rpc::resolve_binary(), "初值 = 平台解析");

        // 改值（面板保存的写路径等价）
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

        // 第二次: 读到新值
        let second = {
            let s = handle.read().expect("settings lock");
            resolve_agent_bin(&s.pi_agent_path, None).expect("resolve")
        };
        assert_eq!(second, file.to_string_lossy(), "第二次解析用上改后的新值");

        let _ = std::fs::remove_dir_all(&dir);
    }
}
