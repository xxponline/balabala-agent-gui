//! 设置端口键（阶段 B）：`SettingsHandle` 由宿主在装配期注册为端口，
//! 会话工厂与会话域共享同一份。

use crate::config::settings::SettingsHandle;

/// 全局设置共享句柄端口键。
pub const SETTINGS_HANDLE_KEY: crate::skeleton::PortKey<SettingsHandle> =
    crate::skeleton::PortKey::new("settings.handle");
