//! 服务运行时登记件（change `retire-router-vml` design D4；spec
//! `service-lifecycle` ADDED "Runtime service registry"）。
//!
//! - 直起装配的唯一状态面：每个已直起的服务实例恰持 `available` 或
//!   `error` 之一（`loading` 随直起同步化、`offline` 随停用面退役）；
//! - **无状态事件投递通道**（spec REMOVED `State transition event
//!   delivery`）—— 消费 = debug 可见时读快照（design D6）；
//! - 登记件 **不隐式拉起** 服务：起动只经显式直起调用，崩溃后回到
//!   `available` 只经显式重起（`Supervisor-only recovery`：只上报不拉起）；
//! - 无 gpui / 无 tokio 依赖，可无头测。

// TODO(retire-router-vml 3.2): bootstrap 接线即用 —— 3.2 完成后移除本行。
#![allow(dead_code)]

use std::collections::BTreeMap;
use std::sync::{Arc, Mutex};

/// 登记状态（spec：`available` | `error` —— 两态，四态机随直起同步化
/// 与停用面退役）。
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum RegistryState {
    Available,
    Error,
}

impl std::fmt::Display for RegistryState {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(match self {
            RegistryState::Available => "available",
            RegistryState::Error => "error",
        })
    }
}

/// 运行时登记表：服务名 → 状态（`BTreeMap`：快照序稳定，debug 行文可断言）。
#[derive(Default)]
pub struct ServiceRegistry {
    entries: Mutex<BTreeMap<&'static str, RegistryState>>,
}

impl ServiceRegistry {
    pub fn new() -> Self {
        Self::default()
    }

    /// 直起成功 → `available`（spec：Successful start registers available）。
    pub fn mark_available(&self, name: &'static str) {
        self.entries
            .lock()
            .expect("registry poisoned")
            .insert(name, RegistryState::Available);
    }

    /// 起动失败 / 崩溃 → `error`（spec：Start failure lands in error；
    /// Crash lands in error without auto-restart）。**只上报不拉起** ——
    /// 本登记件无任何自动重起路径。
    pub fn mark_error(&self, name: &'static str) {
        self.entries
            .lock()
            .expect("registry poisoned")
            .insert(name, RegistryState::Error);
    }

    /// 登记条目删除：**仅从 `error` 接受**（spec：Deletion only from
    /// error）；`available` 拒绝、未知项拒绝。
    #[allow(dead_code)] // spec ADDED 场景面: 生产删除流随停用面退役, 语义由钉守住
    pub fn remove(&self, name: &'static str) -> Result<(), ()> {
        let mut entries = self.entries.lock().expect("registry poisoned");
        match entries.get(name) {
            Some(RegistryState::Error) => {
                entries.remove(name);
                Ok(())
            }
            _ => Err(()),
        }
    }

    /// 快照（debug 可见时读，design D6 —— 无状态事件推送通道）。
    pub fn snapshot(&self) -> BTreeMap<&'static str, RegistryState> {
        self.entries.lock().expect("registry poisoned").clone()
    }
}

/// `on_crash` 回调工厂（D4）：直起面（`spawn_service`）持有的闭包 ——
/// 崩溃 → `mark_error`（只上报不拉起）。
pub fn on_crash_hook(
    registry: Arc<ServiceRegistry>,
    name: &'static str,
) -> impl FnOnce() + Send + 'static {
    move || registry.mark_error(name)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// 直起成功 → available（spec 场景钉）。
    #[test]
    fn direct_start_success_registers_available() {
        let reg = ServiceRegistry::new();
        reg.mark_available("asset");
        assert_eq!(
            reg.snapshot().get("asset"),
            Some(&RegistryState::Available),
            "直起成功登记 available"
        );
        assert_eq!(RegistryState::Available.to_string(), "available");
    }

    /// 崩溃 → error 且**无自动重起**（spec：Crash lands in error without
    /// auto-restart；登记件结构性无拉起路径 —— 多次快照恒 error）。
    #[test]
    fn crash_lands_in_error_and_never_auto_recovers() {
        let reg = Arc::new(ServiceRegistry::new());
        reg.mark_available("asset");
        let hook = on_crash_hook(reg.clone(), "asset");
        hook(); // 模拟崩溃: spawn_service 的 on_crash 回调
        assert_eq!(reg.snapshot().get("asset"), Some(&RegistryState::Error));
        assert_eq!(RegistryState::Error.to_string(), "error");
        for _ in 0..3 {
            assert_eq!(
                reg.snapshot().get("asset"),
                Some(&RegistryState::Error),
                "无自动重起: 只上报不拉起"
            );
        }
    }

    /// 回到 available 只经**显式重起**（直起重建 = 再次 mark_available）。
    #[test]
    fn error_returns_only_via_explicit_restart() {
        let reg = ServiceRegistry::new();
        reg.mark_error("solution");
        assert_eq!(reg.snapshot().get("solution"), Some(&RegistryState::Error));
        reg.mark_available("solution"); // 显式重起调用
        assert_eq!(
            reg.snapshot().get("solution"),
            Some(&RegistryState::Available)
        );
    }

    /// 登记条目删除：仅从 error 接受（spec：Deletion only from error）。
    #[test]
    fn deletion_only_from_error() {
        let reg = ServiceRegistry::new();
        reg.mark_available("lua");
        assert!(reg.remove("lua").is_err(), "available 拒绝删除");
        assert!(reg.remove("ghost").is_err(), "未知项拒绝删除");
        reg.mark_error("lua");
        assert!(reg.remove("lua").is_ok(), "error 接受删除");
        assert!(!reg.snapshot().contains_key("lua"), "删后不在登记表");
    }
}
