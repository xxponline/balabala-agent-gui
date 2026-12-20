//! 生命周期上报端口（阶段 B：`CrashReporter`）。
//!
//! 服务直起/崩溃的上报面从宿主 `ServiceRegistry`（cfg(debug_assertions) 的
//! 两态登记件）抽象为 core 端口：子系统在 `provide_with` 内拿到
//! `Arc<dyn CrashReporter>`，崩溃时调用 [`CrashReporter::service_crashed`]；
//! **只上报不拉起**的纪律不变。生产实现由宿主提供（`ServiceRegistry::
//! mark_error` + error 日志）；release 为空实现 + `log::error!`。

/// 服务崩溃/起动失败上报口。
///
/// 调用语义 = 只上报（登记 `error` 两态 + 留日志），实现 SHALL NOT 自动
/// 重启或重新拉起服务。
pub trait CrashReporter: Send + Sync + 'static {
    /// 服务 `service` 已崩（或直起失败）—— 上报为 `error` 态。
    fn service_crashed(&self, service: &'static str);
}

/// 崩溃上报口端口键。
pub const CRASH_REPORTER_KEY: crate::skeleton::PortKey<dyn CrashReporter> =
    crate::skeleton::PortKey::new("lifecycle.crash-reporter");
