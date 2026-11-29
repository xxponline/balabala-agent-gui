//! 插件镜像 Forwarder（change `add-core-logging`, design D2 方案 A）。
//!
//! 跨 dylib 的 `log` 全局是 **per-image** 静态：cdylib 镜像里的
//! `LOGGER` 恒为 `NopLogger`、`max_level` 恒为 `Off`——插件自己的日志与
//! 依赖（kameo 的 tracing 经 `tracing/log`、mio 的 `log`）会**静默黑洞**。
//! 本模块在镜像首次拿到宿主注入时 `Once` 装一次本镜像 logger：
//!
//! - 记录拍平为 [`LogRecordArgs`]（基本类型，不跨界传 `log::Record`、
//!   不走 TypeId——D12 同款谨慎）经宿主注入的 fn ptr 送宿主 sink；
//! - 镜像侧 `max_level` 放开到 Trace、`enabled` 恒 true——**过滤下沉宿主**
//!   （D5 闸3 权威在宿主，运行时调级对插件同样生效）。

use service_core::{LogRecordArgs, LogSinkFn, ServiceCtx};
use std::sync::OnceLock;

/// 每镜像一次的注入：宿主 sink + 来源标签（`plugin:<id>`，loader 提供）。
static INSTALL: OnceLock<(LogSinkFn, String)> = OnceLock::new();

struct Forwarder;
static FORWARDER: Forwarder = Forwarder;

impl log::Log for Forwarder {
    fn enabled(&self, _metadata: &log::Metadata<'_>) -> bool {
        // 镜像侧不过滤: 闸3 权威过滤在宿主 sink (design D5)
        true
    }

    fn log(&self, record: &log::Record<'_>) {
        let Some((sink, src)) = INSTALL.get() else {
            return; // 未注入 (内部 ctx / 未装载): 维持 Nop 语义
        };
        sink(&LogRecordArgs {
            src: src.as_str(),
            level: record.level() as u8, // log::Level 判别值 1..=5 (契约编码)
            target: record.target(),
            file: record.file(),
            line: record.line(),
            msg: &record.args().to_string(),
        });
    }

    fn flush(&self) {}
}

/// 镜像级安装（幂等）：宿主注入了 sink 才装。建议插件脚手架在构造期调用
/// （本 crate 的 [`crate::actor_service`] 已接线），裸 `Service` 实现者可手动调。
pub fn ensure_forwarder(ctx: &ServiceCtx) {
    let Some(sink) = ctx.log.sink else {
        return; // 内部服务/测试 ctx: 无注入, 不装
    };
    ensure_with(sink, ctx.log.src.clone());
}

/// 内部安装核心（单测直接喂 mock sink 用）。
fn ensure_with(sink: LogSinkFn, src: String) {
    INSTALL.get_or_init(|| (sink, src));
    static INSTALLED: std::sync::Once = std::sync::Once::new();
    INSTALLED.call_once(|| {
        if log::set_logger(&FORWARDER).is_err() {
            // 镜像已有 logger (插件自带): log 单设语义防双设——显式告警,
            // Forwarder 未接管, 插件日志走其自带 logger (spec 不覆盖)。
            #[allow(clippy::print_stderr)] // 脚手架自举诊断, 无日志系统可用
            eprintln!("[service-plugin] 镜像 logger 已被占用, Forwarder 未接管 (插件自带 logger?)");
        }
        // 闸2: 镜像放开到 Trace (过滤下沉宿主; 闸1 STATIC 在 release 仍封顶 Info)
        log::set_max_level(log::LevelFilter::Trace);
    });
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::Mutex;

    static CAPTURED: Mutex<Vec<(u8, String, String, Option<String>, Option<u32>, String)>> =
        Mutex::new(Vec::new());

    fn capture(args: &LogRecordArgs<'_>) {
        CAPTURED.lock().unwrap().push((
            args.level,
            args.src.to_string(),
            args.target.to_string(),
            args.file.map(str::to_string),
            args.line,
            args.msg.to_string(),
        ));
    }

    fn captured_for(msg: &str) -> (u8, String, String, Option<String>, Option<u32>, String) {
        CAPTURED
            .lock()
            .unwrap()
            .iter()
            .find(|c| c.5 == msg)
            .cloned()
            .unwrap_or_else(|| panic!("sink 应收到 msg={msg} 的记录"))
    }

    #[test]
    fn level_discriminants_match_contract_encoding() {
        // 契约编码 (service-core::LogRecordArgs::level 文档): 1=Error..5=Trace
        assert_eq!(log::Level::Error as u8, 1);
        assert_eq!(log::Level::Warn as u8, 2);
        assert_eq!(log::Level::Info as u8, 3);
        assert_eq!(log::Level::Debug as u8, 4);
        assert_eq!(log::Level::Trace as u8, 5);
    }

    #[test]
    fn forwarder_flattens_record_and_forwards_to_sink() {
        // task 2.2 验证: 拍平字段无损 + 镜像不过滤 + src 随记录
        ensure_with(capture, "plugin:test-plugin".into());

        log::warn!(target: "kameo::actor", "警告消息");
        let (level, src, target, file, line, msg) = captured_for("警告消息");
        assert_eq!(level, 2, "Warn 判别值");
        assert_eq!(src, "plugin:test-plugin");
        assert_eq!(target, "kameo::actor");
        assert_eq!(msg, "警告消息");
        // file/line 由 log 宏注入 (本测试模块位置)
        assert!(file.unwrap().ends_with("log_forward.rs"));
        assert!(line.unwrap() > 0);

        // 镜像不过滤: set_max_level(Trace) 后 debug 级同样转发 (过滤在宿主)
        log::debug!(target: "mio::poll", "debug 也转发");
        let (_, src2, _, _, _, msg2) = captured_for("debug 也转发");
        assert_eq!(msg2, "debug 也转发");
        assert_eq!(src2, "plugin:test-plugin");
    }
}
