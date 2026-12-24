//! 单漏斗（design D3）：宿主 `log` 宏记录与插件转发记录都经此
//! [`app_core::log::Log`] 实现 → 闸3 权威过滤 → ring → JSONL 文件。
//!
//! 与 flexi 的分工：本类型自持 `app_core::log::Log`（格式、ring、控制台归我们），
//! flexi 的 [`FileLogWriter`] 提供滚动机制（Age∩Size、时间戳命名、保留
//! 份数、阻塞直写），其 [`json_format`] 只做 Record→JSON 行的序列化——
//! 时间戳取共享 `DeferredNow`，与 ring 内条目同源。

use crate::entry::{LogEntry, entry_from};
use crate::ring::Ring;
use app_core::log::{LevelFilter, Metadata, Record};
use flexi_logger::writers::{FileLogWriter, LogWriter};
use flexi_logger::{
    Age, Cleanup, Criterion, DeferredNow, FileSpec, LogSpecification, Naming, WriteMode,
};
use std::cell::RefCell;
use std::io::Write as _;
use std::path::PathBuf;
use std::sync::{Arc, RwLock};

/// 双条件滚动的体积保险丝（design D6：10MB）。
pub const DEFAULT_MAX_SIZE: u64 = 10 * 1024 * 1024;
/// 保留份数（design D6：14 ≈ 两周）。
pub const DEFAULT_KEEP: usize = 14;

thread_local! {
    /// 当前记录的来源标签 —— 恒为 `host`（change `retire-router-vml`
    /// 5.1：`plugin:<id>` 作用域已随插件面退役，字段形状保留）。
    static SRC: RefCell<String> = RefCell::new(String::from("host"));
}

/// 构建选项（生产默认见 [`crate::InitOptions`]；单测直造 Funnel 用）。
pub struct FunnelOptions {
    /// `None` = 无文件输出（降级路径，spec: 启动不被日志阻断）。
    pub dir: Option<PathBuf>,
    /// 已解析的过滤 spec（闸3）。
    pub spec: LogSpecification,
    /// 体积保险丝字节数。
    pub max_size: u64,
    /// 保留份数。
    pub keep: usize,
    /// debug 控制台镜像（release 无控制台，恒 false）。
    pub console: bool,
}

/// 日志漏斗：唯一权威过滤点（D5 闸3）+ 双输出（ring + JSONL 文件）。
pub struct Funnel {
    spec: RwLock<LogSpecification>,
    ring: Arc<Ring>,
    /// 文件写手（`None` = 降级，仅 ring + 控制台）。
    pub(crate) file: Option<FileLogWriter>,
    console: bool,
}

impl Funnel {
    /// 构建（不注册全局）。文件路径失败 → `file = None` 降级，不 panic。
    pub fn build(opts: FunnelOptions, ring: Arc<Ring>) -> Self {
        let file = opts
            .dir
            .and_then(|dir| build_writer(&dir, opts.max_size, opts.keep));
        Funnel {
            spec: RwLock::new(opts.spec),
            ring,
            file,
            console: opts.console,
        }
    }

    /// 运行时整体替换 spec（viewer 级别控制，design D5：宿主权威、插件同样生效）。
    pub fn set_spec(&self, spec: LogSpecification) {
        *self.spec.write().expect("spec poisoned") = spec;
    }

    /// 运行时按单级过滤（`LogSpecification` 默认级）。**默认档细化保留**：
    /// `kameo` 恒 warn+（actor 的 INFO 级 span chatter 不因控件调级
    /// 回灌 —— 整体覆盖仍只走 `RUST_LOG`，change `retire-router-vml`）。
    pub fn set_level_filter(&self, level: LevelFilter) {
        self.set_spec(
            LogSpecification::builder()
                .default(level)
                .module("kameo", LevelFilter::Warn)
                .build(),
        );
    }

    /// 当前默认级（viewer 显示用）。
    pub fn level_filter(&self) -> LevelFilter {
        self.spec
            .read()
            .expect("spec poisoned")
            .level_for_module(None)
            .unwrap_or(LevelFilter::Off)
    }

    /// ring 引用（查看器数据源）。
    pub fn ring(&self) -> &Arc<Ring> {
        &self.ring
    }
}

fn build_writer(dir: &PathBuf, max_size: u64, keep: usize) -> Option<FileLogWriter> {
    if let Err(e) = std::fs::create_dir_all(dir) {
        bootstrap_warn(&format!("日志目录创建失败, 降级无文件输出: {e}"));
        return None;
    }
    let file_spec = FileSpec::default()
        .directory(dir)
        .basename("balabala-agent-gui")
        .suppress_timestamp()
        .suffix("log");
    // D6: 双条件先到先转 (Age(Day) ∩ Size 保险丝), 时间戳命名, keep 14,
    // 阻塞直写 (崩溃前最后几行不丢)。
    match FileLogWriter::builder(file_spec)
        .rotate(
            Criterion::AgeOrSize(Age::Day, max_size),
            Naming::Timestamps,
            Cleanup::KeepLogFiles(keep),
        )
        .write_mode(WriteMode::Direct)
        .format(json_format)
        .try_build()
    {
        Ok(w) => Some(w),
        Err(e) => {
            bootstrap_warn(&format!("日志文件打开失败, 降级无文件输出: {e}"));
            None
        }
    }
}

/// 启动早期的自举警告：此时日志系统尚未接管，直写 stderr 是唯一通道。
///
/// 出口在 [`crate::bootstrap_warn`]（全工作区唯一豁免点，change
/// `restore-print-lint-gate` D1/D2；change `retire-router-vml` D1）；本 crate 只补上 `logging` 标签，不另持
/// `#[allow]`。
pub(crate) fn bootstrap_warn(msg: &str) {
    crate::bootstrap_warn("logging", msg);
}

/// JSONL 序列化（文件路径唯一格式器；ring 条目经同一 [`entry_from`] 同源）。
pub(crate) fn json_format(
    w: &mut dyn std::io::Write,
    now: &mut DeferredNow,
    record: &Record<'_>,
) -> std::io::Result<()> {
    let entry = SRC.with(|c| entry_from(now, record, &c.borrow()));
    let mut line = app_core::serde_json::to_string(&entry).map_err(std::io::Error::other)?;
    line.push('\n');
    w.write_all(line.as_bytes())
}

/// debug 控制台镜像（人读彩色；文件是结构化 JSONL——两种编码同一内容）。
#[allow(clippy::print_stderr)] // 本 crate 即日志系统: 有意直写 stderr
fn write_console(entry: &LogEntry) {
    let color = match entry.level.as_str() {
        "ERROR" => 31,
        "WARN" => 33,
        "INFO" => 32,
        "DEBUG" => 36,
        _ => 90,
    };
    let time = if entry.ts.len() >= 23 {
        &entry.ts[11..23]
    } else {
        &entry.ts
    };
    let loc = match (&entry.file, entry.line) {
        (Some(f), Some(l)) => format!(" {f}:{l}"),
        _ => String::new(),
    };
    let mut err = std::io::stderr().lock();
    let _ = writeln!(
        err,
        "\x1b[{color}m{:<5}\x1b[0m {time} [{}] ({}) {}{loc}",
        entry.level, entry.tag, entry.src, entry.msg
    );
}

impl app_core::log::Log for Funnel {
    fn enabled(&self, metadata: &Metadata<'_>) -> bool {
        self.spec
            .read()
            .expect("spec poisoned")
            .enabled(metadata.level(), metadata.target())
    }

    fn log(&self, record: &Record<'_>) {
        // 闸3: 唯一权威过滤 (插件记录也走这里 —— 镜像侧不过滤)
        if !self.enabled(record.metadata()) {
            return;
        }
        let mut now = DeferredNow::new();
        let entry = SRC.with(|c| entry_from(&mut now, record, &c.borrow()));
        if self.console {
            write_console(&entry);
        }
        self.ring.push(entry);
        if let Some(file) = &self.file {
            // 同一 now/src → format 内重建的 entry 与 ring 条目同源同 ts。
            // 写失败 best-effort: 日志不得反噬业务路径。
            let _ = file.write(&mut now, record);
        }
    }

    fn flush(&self) {
        if let Some(file) = &self.file {
            let _ = file.flush();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use app_core::log::Log as _;
    use std::time::{SystemTime, UNIX_EPOCH};

    fn temp_dir(tag: &str) -> PathBuf {
        let nanos = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        let dir =
            std::env::temp_dir().join(format!("logging-{}-{tag}-{nanos}", std::process::id()));
        let _ = std::fs::create_dir_all(&dir);
        dir
    }

    // 单表达式内建 Record: format_args! 的临时值活到语句末, 不外泄
    fn log_msg(funnel: &Funnel, level: app_core::log::Level, target: &str, msg: &str) {
        funnel.log(
            &Record::builder()
                .level(level)
                .target(target)
                .file(Some("src/x.rs"))
                .line(Some(42))
                .args(format_args!("{msg}"))
                .build(),
        );
    }

    fn opts(dir: Option<PathBuf>, spec: &str, max_size: u64, keep: usize) -> FunnelOptions {
        FunnelOptions {
            dir,
            spec: LogSpecification::parse(spec).unwrap(),
            max_size,
            keep,
            console: false,
        }
    }

    #[test]
    fn record_is_readable_immediately_after_emission() {
        let dir = temp_dir("immediate");
        let funnel = Funnel::build(
            opts(Some(dir.clone()), "debug", DEFAULT_MAX_SIZE, 14),
            Arc::new(Ring::new(8)),
        );
        log_msg(
            &funnel,
            app_core::log::Level::Info,
            "agent_subsystem::shell",
            "立即可读",
        );
        funnel.flush();
        let found = std::fs::read_dir(&dir)
            .unwrap()
            .filter_map(|e| e.ok())
            .any(|e| {
                std::fs::read_to_string(e.path())
                    .map(|c| c.contains("立即可读"))
                    .unwrap_or(false)
            });
        assert!(
            found,
            "记录写出后立即可读 (spec: A record is readable immediately)"
        );
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn jsonl_line_parses_with_required_fields() {
        let dir = temp_dir("schema");
        let funnel = Funnel::build(
            opts(Some(dir.clone()), "debug", DEFAULT_MAX_SIZE, 14),
            Arc::new(Ring::new(8)),
        );
        log_msg(
            &funnel,
            app_core::log::Level::Warn,
            "sample_plugin::foo",
            "插件消息",
        );
        funnel.flush();
        let line = std::fs::read_dir(&dir)
            .unwrap()
            .filter_map(|e| e.ok())
            .flat_map(|e| {
                std::fs::read_to_string(e.path())
                    .unwrap_or_default()
                    .lines()
                    .map(str::to_string)
                    .collect::<Vec<_>>()
            })
            .find(|l| l.contains("插件消息"))
            .expect("应有该行");
        let v: app_core::serde_json::Value = app_core::serde_json::from_str(&line).unwrap();
        assert_eq!(v["level"], "WARN");
        assert_eq!(v["tag"], "sample-plugin");
        assert_eq!(v["target"], "sample_plugin::foo");
        assert_eq!(v["src"], "host");
        assert!(v["ts"].as_str().unwrap().contains('T'));
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn rotation_is_bounded_and_triggered_by_size() {
        let dir = temp_dir("rotate");
        // 体积保险丝调小: 每条 ~200B, 600B 保险丝 → 几条即转
        let funnel = Funnel::build(
            opts(Some(dir.clone()), "debug", 600, 1),
            Arc::new(Ring::new(64)),
        );
        for i in 0..30 {
            log_msg(
                &funnel,
                app_core::log::Level::Info,
                "logging",
                &format!("rotation probe line {i:03} with some padding bytes to grow"),
            );
        }
        funnel.flush();
        let files: Vec<_> = std::fs::read_dir(&dir)
            .unwrap()
            .filter_map(|e| e.ok())
            .filter(|e| e.path().extension().map_or(false, |x| x == "log"))
            .collect();
        assert!(
            files.len() >= 2,
            "体积触发滚动应产生多个文件, got {}",
            files.len()
        );
        // keep=1: 1 归档 + 当前 ≤ 3 (留 slack 防平台命名差异)
        assert!(files.len() <= 3, "保留有界 (keep=1), got {}", files.len());
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn unwritable_dir_degrades_without_panic() {
        // 目标路径被一个文件占住 → create_dir_all 失败 → file=None 降级
        let base = temp_dir("nowrite");
        let blocker = base.join("blocker");
        std::fs::write(&blocker, b"x").unwrap();
        let funnel = Funnel::build(
            opts(Some(blocker.join("logs")), "debug", DEFAULT_MAX_SIZE, 14),
            Arc::new(Ring::new(8)),
        );
        assert!(funnel.file.is_none(), "应降级为无文件输出");
        // 降级下 ring 仍工作 (spec: 启动不被日志阻断)
        log_msg(&funnel, app_core::log::Level::Info, "logging", "降级仍可用");
        assert_eq!(funnel.ring().snapshot().len(), 1);
        let _ = std::fs::remove_dir_all(&base);
    }

    #[test]
    fn level_filter_gates_records() {
        let ring = Arc::new(Ring::new(8));
        let funnel = Funnel::build(opts(None, "info", DEFAULT_MAX_SIZE, 14), ring.clone());
        log_msg(
            &funnel,
            app_core::log::Level::Debug,
            "logging",
            "debug 被过滤",
        );
        log_msg(&funnel, app_core::log::Level::Info, "logging", "info 放行");
        let snap = ring.snapshot();
        assert_eq!(snap.len(), 1);
        assert_eq!(snap[0].msg, "info 放行");
        // 运行时调级 (spec: Runtime filter change affects plugin records 的机制面)
        funnel.set_level_filter(LevelFilter::Debug);
        log_msg(
            &funnel,
            app_core::log::Level::Debug,
            "logging",
            "调级后放行",
        );
        assert_eq!(ring.snapshot().len(), 2);
        assert_eq!(funnel.level_filter(), LevelFilter::Debug);
    }

    /// change `retire-router-vml`: 默认档细化 —— kameo 的 INFO 级 span
    /// chatter (`actor.lifecycle` / 每条消息一行的 `actor.handle_message`)
    /// 被滤 (用户报障刷屏), kameo warn/error 与他域 info/debug 照走;
    /// 控件调级 (`set_level_filter`) 同样保针。
    #[test]
    fn kameo_info_chatter_filtered_by_default_refinement() {
        fn meta(level: app_core::log::Level, target: &str) -> app_core::log::Metadata<'_> {
            app_core::log::Metadata::builder()
                .level(level)
                .target(target)
                .build()
        }
        let funnel = Funnel::build(
            opts(None, "debug,kameo=warn", DEFAULT_MAX_SIZE, 14),
            Arc::new(Ring::new(8)),
        );
        // kameo INFO span chatter → 滤 (原刷屏面: lifecycle/handle_message)
        assert!(!funnel.enabled(&meta(app_core::log::Level::Info, "kameo::actor::kind")));
        assert!(!funnel.enabled(&meta(app_core::log::Level::Debug, "kameo::actor::spawn")));
        // kameo warn/error → 放行 (依赖收集语义保留)
        assert!(funnel.enabled(&meta(app_core::log::Level::Warn, "kameo::actor::kind")));
        // 他域 info/debug → 放行 (gpui 依赖 INFO 一行 / spec: Debug build
        // emits debug records by default)
        assert!(funnel.enabled(&meta(app_core::log::Level::Info, "gpui_macos")));
        assert!(funnel.enabled(&meta(
            app_core::log::Level::Debug,
            "workspace_subsystem::vm"
        )));
        // 控件调级保针 (viewer set_record_level 路径)
        funnel.set_level_filter(LevelFilter::Debug);
        assert!(!funnel.enabled(&meta(app_core::log::Level::Info, "kameo::actor::kind")));
        assert!(funnel.enabled(&meta(
            app_core::log::Level::Debug,
            "workspace_subsystem::vm"
        )));
        assert_eq!(funnel.level_filter(), LevelFilter::Debug, "默认级读数不变");
    }
}
