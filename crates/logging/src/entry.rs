//! 结构化记录 schema（spec: Every record is a structured JSON object /
//! DisplayTag identifies the emitting crate；design D4）。
//!
//! 单点构造：宿主 `log` 宏记录与插件 Forwarder 转发记录都经
//! [`entry_from`] 产出同一形状——形状一致是结构性保证而非约定。

use app_core::log::Record;
use app_core::serde::Serialize;
use flexi_logger::DeferredNow;

/// 一条日志记录（JSONL 行的内存形态，也是查看器 ring 的元素）。
#[derive(Clone, Debug, PartialEq, Serialize)]
#[serde(crate = "app_core::serde")]
pub struct LogEntry {
    /// RFC3339 本地时间（毫秒精度 + 时区偏移）。
    pub ts: String,
    /// 分级，大写（`ERROR`..`TRACE`）；构造时必有（spec 分级保证）。
    pub level: String,
    /// DisplayTag：发射 crate（当前 = target 第一段，`_`→`-`，design D4）。
    pub tag: String,
    /// 完整 module path（tag 分组后的下钻细节）。
    pub target: String,
    /// 来源实例：`host` 或 `plugin:<id>`（消歧共享依赖同名 target）。
    pub src: String,
    /// 拍平的消息文本（kv 结构化字段 v1 丢弃——Non-Goal）。
    pub msg: String,
    /// 发射点文件（log Record 携带时才有）。
    #[serde(skip_serializing_if = "Option::is_none")]
    pub file: Option<String>,
    /// 发射点行号。
    #[serde(skip_serializing_if = "Option::is_none")]
    pub line: Option<u32>,
}

/// flexi `DeferredNow` 时间格式：RFC3339 毫秒 + 偏移（与 flexi 内建格式同款）。
pub(crate) const TS_FORMAT: &str = "%Y-%m-%dT%H:%M:%S%.3f%:z";

/// DisplayTag 派生（design D4 单点）：target 第一段，`_`→`-` 对齐包名。
///
/// workspace 现无包名含下划线的成员，全量替换安全；后续细化（显式注册表）
/// 只改本函数，调用点零迁移。
pub(crate) fn tag_for(target: &str) -> String {
    target
        .split("::")
        .next()
        .unwrap_or(target)
        .replace('_', "-")
}

/// 单点构造：Record → LogEntry（ts 取共享 `DeferredNow`，与文件格式一致）。
pub(crate) fn entry_from(now: &mut DeferredNow, record: &Record<'_>, src: &str) -> LogEntry {
    LogEntry {
        ts: now.format(TS_FORMAT).to_string(),
        level: record.level().as_str().to_string(),
        tag: tag_for(record.target()),
        target: record.target().to_string(),
        src: src.to_string(),
        msg: record.args().to_string(),
        file: record.file().map(str::to_string),
        line: record.line(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn tag_is_first_target_segment_hyphenated() {
        assert_eq!(tag_for("agent_subsystem::shell"), "agent-subsystem");
        assert_eq!(tag_for("balabala_agent_gui::app"), "balabala-agent-gui");
        assert_eq!(tag_for("sample_plugin::foo"), "sample-plugin");
        // 共享依赖无 `::` 前缀段: 原样 (无下划线可换)
        assert_eq!(tag_for("kameo"), "kameo");
        // 显式非 module-path target 也走同一规则
        assert_eq!(tag_for("my_target::x"), "my-target");
    }

    #[test]
    fn entry_shape_carries_required_fields() {
        let record = Record::builder()
            .level(app_core::log::Level::Warn)
            .target("agent_subsystem::shell")
            .file(Some("src/shell.rs"))
            .line(Some(313))
            .args(format_args!("pi 不在 PATH 上, 跳过"))
            .build();
        let mut now = DeferredNow::new();
        let e = entry_from(&mut now, &record, "host");
        assert_eq!(e.level, "WARN");
        assert_eq!(e.tag, "agent-subsystem");
        assert_eq!(e.target, "agent_subsystem::shell");
        assert_eq!(e.src, "host");
        assert_eq!(e.msg, "pi 不在 PATH 上, 跳过");
        assert_eq!(e.file.as_deref(), Some("src/shell.rs"));
        assert_eq!(e.line, Some(313));
        assert!(e.ts.contains('T'), "RFC3339 必含日期时间分隔: {}", e.ts);
        // serde 形状: 必需字段全在
        let v = app_core::serde_json::to_value(&e).unwrap();
        for key in ["ts", "level", "tag", "target", "src", "msg", "file", "line"] {
            assert!(v.get(key).is_some(), "缺少字段 {key}");
        }
    }
}
