//! 自举诊断出口（change `restore-print-lint-gate` design D1/D2；
//! change `retire-router-vml` design D1 自 `service-core` 迁入本 crate）。
//!
//! 全工作区**唯一**被允许直写 stderr 的函数。它服务于一类路径：此时日志
//! 系统按定义不可用——`log` 全局槽被占用、日志目录不可写、或插件镜像还没
//! 等到宿主注入 sink——因此没有任何 leveled 通道可以承载这条消息。
//!
//! 出口**不得**反向调用 `log::`（否则在"安装 logger 失败"分支里会递归），
//! 也不得承载普通运行时诊断：那类一律走 leveled 记录（`logging` spec:
//! "Production runtime output goes through the logging system"）。
//!
//! 出口只用 std。

use std::io::Write;

/// 写一行 `[{tag}] {msg}` 到 stderr（`tag` 标出镜像/模块来源）。
///
/// 功能：自举期唯一通道，单行原子写（加锁），忽略写失败——stderr 本身坏了
/// 也没有更高一级的通路可回退。
/// 输入：`tag` — 来源标签（如 `"logging"` / `"service-plugin"`）；`msg` — 原文。
/// 输出：无（副作用）。
#[allow(clippy::print_stderr)] // 本函数即 spec 授予的那一次例外: 此刻无 logger 可用
pub fn bootstrap_warn(tag: &str, msg: &str) {
    let _ = writeln!(std::io::stderr().lock(), "[{tag}] {msg}");
}

#[cfg(test)]
mod tests {
    /// 出口存在且可调用（撰写文案：两参数顺序不得颠倒成 `msg, tag`）。
    #[test]
    fn accepts_tag_then_message() {
        super::bootstrap_warn("logging", "目录不可写, 降级无文件输出");
    }
}
