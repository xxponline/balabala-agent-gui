//! 核心日志组件（change `add-core-logging`, design D1-D5）。
//!
//! 职责：
//! - [`init`]：进程第一行接线（`src/main.rs`）——JSONL 落 ProjectDirs、
//!   双条件滚动（Age(Day) ∩ Size 保险丝）、默认 spec（debug=Debug /
//!   release=Info）+ `RUST_LOG` 覆盖；
//! - 单漏斗（D3）：宿主 `log` 宏记录与插件 Forwarder 转发记录经同一
//!   格式器产出同一 schema（ts/level/tag/target/src/msg/file/line）；
//! - 权威过滤（D5 闸3）：唯一过滤点在 [`Funnel`]，插件镜像侧不过滤；
//! - [`ring`]：有界内存保留，日志查看器 live 数据源（全量历史在文件）。

mod bootstrap;
mod entry;
mod funnel;
mod ring;

// 自举诊断出口 (change retire-router-vml design D1: 全工作区唯一
// stderr 豁免点)。
pub use bootstrap::bootstrap_warn;
pub use entry::LogEntry;
pub use funnel::{Funnel, FunnelOptions, DEFAULT_KEEP, DEFAULT_MAX_SIZE};
pub use ring::{Ring, DEFAULT_RING_CAPACITY};

use flexi_logger::LogSpecification;
use app_core::log::LevelFilter;
use std::path::PathBuf;
use std::sync::mpsc::Receiver;
use std::sync::{Arc, OnceLock};

static FUNNEL: OnceLock<Funnel> = OnceLock::new();
static RING: OnceLock<Arc<Ring>> = OnceLock::new();

/// 全局 ring（查看器数据源；init 前也可用——打开查看器早于任何记录时为空）。
pub fn ring() -> &'static Arc<Ring> {
    RING.get_or_init(|| Arc::new(Ring::new(DEFAULT_RING_CAPACITY)))
}

/// 订阅 ring 版本广播（push 时收到当前版本号）。
pub fn subscribe() -> Receiver<u64> {
    ring().subscribe()
}

/// init 选项。生产用 [`InitOptions::production`]；测试直造传临时目录。
#[derive(Debug, Clone)]
pub struct InitOptions {
    /// 日志目录；`None` = 降级无文件输出。
    pub dir: Option<PathBuf>,
    /// spec 字符串（`info`、`debug,foo=trace` 等 RUST_LOG 语法）。
    pub spec: String,
    /// 体积保险丝字节数。
    pub max_size: u64,
    /// 保留份数。
    pub keep: usize,
    /// debug 控制台镜像开关。
    pub console: bool,
}

impl InitOptions {
    /// 生产默认：ProjectDirs data_dir/logs（与 history/theme 同居），
    /// spec 默认 debug 构建 `debug,kameo=warn` / release 构建
    /// `info,kameo=warn`（RUST_LOG 覆盖在 [`init`] 解析），release
    /// 无控制台。`kameo=warn` = 默认档细化（change `retire-router-vml`：
    /// actor runtime 的 INFO 级 span chatter —— `actor.lifecycle` /
    /// `actor.handle_message`（每条消息一行）—— 滤除，warn/error
    /// 照走；单一权威内的目标级默认，整体覆盖仍只走 `RUST_LOG`）。
    pub fn production() -> Self {
        let dir = directories::ProjectDirs::from("com.balabala", "", "balabala-agent-gui")
            .map(|d| d.data_dir().join("logs"));
        InitOptions {
            dir,
            spec: if cfg!(debug_assertions) {
                "debug,kameo=warn".into()
            } else {
                "info,kameo=warn".into()
            },
            max_size: DEFAULT_MAX_SIZE,
            keep: DEFAULT_KEEP,
            console: cfg!(debug_assertions),
        }
    }
}

/// spec 解析：`RUST_LOG` 覆盖 cfg 默认（debug=`debug,kameo=warn` /
/// release=`info,kameo=warn`）。`kameo=warn` 为默认档细化（change
/// `retire-router-vml`：滤掉 actor runtime 的 INFO 级 span chatter
/// —— `actor.lifecycle` 与每条消息一行的 `actor.handle_message`；其
/// warn/error 照走 —— 单一权威内的目标级默认；`RUST_LOG` 仍是整体
/// 覆盖口，设之即可放宽）。[`init`] 与测试同源调用（task 5.2 抽查缝）。
pub fn resolve_spec() -> String {
    std::env::var("RUST_LOG").unwrap_or_else(|_| {
        if cfg!(debug_assertions) {
            "debug,kameo=warn".into()
        } else {
            "info,kameo=warn".into()
        }
    })
}

/// 进程首行初始化（spec: Logging initializes before any other subsystem）。
///
/// 失败不阻断启动：文件目录不可写 → 降级无文件输出（控制台/ring 仍可用）。
/// 幂等：重复调用首次生效。
pub fn init() {
    let mut opts = InitOptions::production();
    opts.spec = resolve_spec();
    init_with(opts);
}

/// 按选项初始化并返回全局漏斗（测试与 [`init`] 共用；首次生效）。
pub fn init_with(opts: InitOptions) -> &'static Funnel {
    let dir_display = opts
        .dir
        .as_ref()
        .map_or_else(|| "<none>".to_string(), |d| d.display().to_string());
    let spec = LogSpecification::parse(&opts.spec).unwrap_or_else(|e| {
        funnel::bootstrap_warn(&format!("spec 解析失败, 回退 info: {e}"));
        LogSpecification::info()
    });
    let built = Funnel::build(
        FunnelOptions {
            dir: opts.dir,
            spec,
            max_size: opts.max_size,
            keep: opts.keep,
            console: opts.console,
        },
        ring().clone(),
    );
    let funnel = FUNNEL.get_or_init(|| built);
    // 已被别处 set (测试) 时忽略; max_level 恒设 Trace:
    // 闸2 放开, 闸1 (STATIC: release=Info) 与 闸3 (spec) 负责收敛。
    let _ = app_core::log::set_logger(funnel);
    app_core::log::set_max_level(LevelFilter::Trace);
    // 启动标记 (spec: Launcher-phase records are captured 的首个消费者)
    app_core::log::info!(
        target: "logging",
        "logging initialized: dir={dir_display}, spec={}",
        opts.spec
    );
    funnel
}

/// 运行时调级（viewer 级别控制, design D5: 宿主权威、插件同样生效）。
/// 未初始化时 no-op。
pub fn set_level_filter(level: LevelFilter) {
    if let Some(f) = FUNNEL.get() {
        f.set_level_filter(level);
    }
}

/// 当前默认级（viewer 显示用）。
pub fn level_filter() -> Option<LevelFilter> {
    FUNNEL.get().map(Funnel::level_filter)
}

