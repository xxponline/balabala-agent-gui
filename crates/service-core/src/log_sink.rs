//! 跨 dylib 日志拍平契约（change `add-core-logging`, design D2/D9）。
//!
//! 为什么拍平（D12 同款谨慎）：`log::Record` 是带借用链的格式细节载体，
//! 不作跨界类型；`TypeId` downcast 在依赖链可变时分叉（D12 已踩）。故只传
//! 基本类型拍平参数，布局前提与 [`crate::RuntimeToken`] 裸指针相同——
//! 两侧同 rustc / 同 workspace 构建。

/// 拍平的日志记录参数：插件镜像 Forwarder 从 `log::Record` 拍平产出，
/// 宿主 sink（`logging` crate）还原为记录进入单漏斗。
#[derive(Debug, Clone, Copy)]
pub struct LogRecordArgs<'a> {
    /// 来源实例标签：`plugin:<id>`（loader 装载时注入、Forwarder 随记录带）。
    pub src: &'a str,
    /// 分级判别值：1=Error, 2=Warn, 3=Info, 4=Debug, 5=Trace
    /// （与 `log::Level` 判别值一致；契约 crate 零依赖，不引 `log`）。
    pub level: u8,
    /// 记录 target（module path）。
    pub target: &'a str,
    /// 发射点文件（可无）。
    pub file: Option<&'a str>,
    /// 发射点行号（可无）。
    pub line: Option<u32>,
    /// 拍平的消息文本（`Record::args()` 已格式化为字符串）。
    pub msg: &'a str,
}

/// 宿主日志 sink（宿主实现、插件镜像经注入的 fn ptr 调用）。
pub type LogSinkFn = fn(&LogRecordArgs<'_>);

/// [`crate::ServiceCtx`] 携带的日志注入（design D2）：
/// 宿主 loader 为 DLL 实例填 `sink` + `src`；内部服务与测试 ctx 用默认
/// （`sink = None`，Forwarder 见 None 即不装，镜像保持无 logger）。
#[derive(Clone, Default)]
pub struct LogToken {
    /// 宿主 sink（`None` = 本实例无需跨镜像日志注入）。
    pub sink: Option<LogSinkFn>,
    /// 来源标签（`sink` 为 `Some` 时由 loader 提供，如 `plugin:example_plugin`）。
    pub src: String,
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::Mutex;

    static CAPTURED: Mutex<Vec<(u8, String, String, String)>> = Mutex::new(Vec::new());

    fn mock_sink(args: &LogRecordArgs<'_>) {
        CAPTURED.lock().unwrap().push((
            args.level,
            args.src.to_string(),
            args.target.to_string(),
            args.msg.to_string(),
        ));
    }

    #[test]
    fn sink_receives_flattened_args() {
        // task 2.1 验证: 宿主桩 sink 经 fn ptr 收到拍平参数, 字段无损
        let src = "plugin:example_plugin";
        let token = LogToken { sink: Some(mock_sink), src: src.into() };
        let args = LogRecordArgs {
            src,
            level: 2, // Warn 判别值 (与 log::Level 一致, 编码断言在 logging 侧)
            target: "kameo::actor",
            file: Some("actor.rs"),
            line: Some(7),
            msg: "warn message",
        };
        (token.sink.unwrap())(&args);
        let cap = CAPTURED.lock().unwrap();
        assert_eq!(cap.len(), 1);
        assert_eq!(
            cap[0],
            (2, "plugin:example_plugin".into(), "kameo::actor".into(), "warn message".into())
        );
    }

    #[test]
    fn default_token_carries_no_sink() {
        let t = LogToken::default();
        assert!(t.sink.is_none(), "内部服务/测试 ctx 默认不注入 sink");
    }
}
