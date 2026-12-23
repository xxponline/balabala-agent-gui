//! T1 宿主插件加载器（`src/host/plugins.rs`）。
//!
//! 统一协议：内置子系统清单与 dlopen 加载的插件走**同一注册循环**——
//! 每个域一个 `extern "C" fn <domain>_register(*const HostApi) -> *const PluginApi`
//! 入口，内部把该域的 `Subsystem`/端口/面板工厂声明进宿主共享 `Skeleton`。
//!
//! - 打包形态（或 `BALABALA_PLUGIN_DIR` 指定目录）：`libloading` 逐插件
//!   dlopen → 校验工具链指纹 → 校验 `abi_version` → 调 `register` →
//!   记录句柄（进程常驻不 dlclose：端口对象/Entity 的析构代码在插件 dylib 里）。
//! - 开发/测试形态（无插件目录）：同一清单的「内置」函数指针直接调用；
//!   注册顺序、HostApi、ABI 校验与对账行为与插件形态完全一致。
//! - 入口 `catch_unwind` 拦截 panic，失败经 `host_log` 与统一日志漏斗点名；
//!   加载失败/ABI 不匹配/入口 panic 三条诊断路径各有单测。

use std::ffi::CStr;
use std::path::{Path, PathBuf};
use std::sync::{Mutex, OnceLock};

use app_core::plugin::{ABI_VERSION, HostApi, PluginApi, PluginRegisterFn};
use app_core::skeleton::Skeleton;

/// 当前构建的工具链指纹（`build.rs` 写入；rustc --version + cargo --version）。
pub const TOOLCHAIN_FINGERPRINT: &str = env!("BALABALA_TOOLCHAIN_FINGERPRINT");

/// 一个插件域的清单元数据（内置函数指针 + 动态库文件名 + 导出符号）。
pub struct PluginEntry {
    pub domain: &'static str,
    pub lib_file: &'static str,
    pub symbol: &'static [u8],
    pub builtin: PluginRegisterFn,
}

fn strip_symbol(symbol: &[u8]) -> &str {
    let end = symbol.iter().position(|&b| b == 0).unwrap_or(symbol.len());
    std::str::from_utf8(&symbol[..end]).unwrap_or("<symbol>")
}

/// 插件清单元数据（顺序 = 阶段 B 既有装配顺序，保证注册顺序/对账不变）。
pub const PLUGINS: &[PluginEntry] = &[
    PluginEntry {
        domain: "dialog",
        lib_file: "libdialog_subsystem.dylib",
        symbol: b"dialog_register\0",
        builtin: dialog_subsystem::dialog_register,
    },
    PluginEntry {
        domain: "notice",
        lib_file: "libnotice_subsystem.dylib",
        symbol: b"notice_register\0",
        builtin: notice_subsystem::notice_register,
    },
    PluginEntry {
        domain: "file",
        lib_file: "libfile_subsystem.dylib",
        symbol: b"file_register\0",
        builtin: file_subsystem::file_register,
    },
    PluginEntry {
        domain: "asset",
        lib_file: "libasset_subsystem.dylib",
        symbol: b"asset_register\0",
        builtin: asset_subsystem::asset_register,
    },
    PluginEntry {
        domain: "lua",
        lib_file: "liblua_language_subsystem.dylib",
        symbol: b"lua_register\0",
        builtin: lua_language_subsystem::lua_register,
    },
    PluginEntry {
        domain: "cpp",
        lib_file: "libcpp_language_subsystem.dylib",
        symbol: b"cpp_register\0",
        builtin: cpp_language_subsystem::cpp_register,
    },
    PluginEntry {
        domain: "workspace",
        lib_file: "libworkspace_subsystem.dylib",
        symbol: b"workspace_register\0",
        builtin: workspace_subsystem::workspace_register,
    },
    PluginEntry {
        domain: "agent",
        lib_file: "libagent_subsystem.dylib",
        symbol: b"agent_register\0",
        builtin: agent_subsystem::agent_register,
    },
    PluginEntry {
        domain: "missive",
        lib_file: "libmissive_subsystem.dylib",
        symbol: b"missive_register\0",
        builtin: missive_subsystem::missive_register,
    },
    PluginEntry {
        domain: "detail",
        lib_file: "libdetail_content_subsystem.dylib",
        symbol: b"detail_register\0",
        builtin: detail_content_subsystem::detail_register,
    },
    PluginEntry {
        domain: "mcp",
        lib_file: "libmcp_subsystem.dylib",
        symbol: b"mcp_register\0",
        builtin: mcp_subsystem::mcp_register,
    },
];

/// 动态加载的插件句柄：`Library` 用 `ManuallyDrop` 常驻（永不 dlclose）。
/// 字段不读亦须持有 —— `library` 钉住 dlopen 存活, 其余留作对账名面。
#[allow(dead_code)]
struct LoadedPlugin {
    domain: &'static str,
    path: PathBuf,
    api_name: String,
    library: std::mem::ManuallyDrop<libloading::Library>,
}

static LOADED_PLUGINS: OnceLock<Mutex<Vec<LoadedPlugin>>> = OnceLock::new();
static LAST_REPORT: Mutex<Option<PluginReport>> = Mutex::new(None);

fn loaded_slot() -> &'static Mutex<Vec<LoadedPlugin>> {
    LOADED_PLUGINS.get_or_init(|| Mutex::new(Vec::new()))
}

fn record_report(report: &PluginReport) {
    if let Ok(mut slot) = LAST_REPORT.lock() {
        *slot = Some(report.clone());
    }
}

/// 最近一次 `register_plugins` 的结果（验收 smoke 报告用）。
pub fn last_report() -> Option<PluginReport> {
    LAST_REPORT.lock().ok().and_then(|g| g.clone())
}

/// 加载/注册结果（供启动日志与验收脚本报告）。
#[derive(Clone, Debug)]
pub struct PluginReport {
    pub mode: PluginMode,
    pub plugins: Vec<String>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum PluginMode {
    Embedded,
    Dynamic(PathBuf),
}

fn current_fingerprint_trimmed() -> String {
    TOOLCHAIN_FINGERPRINT.trim().to_string()
}

/// 插件日志回调：把插件入口日志接进宿主统一日志漏斗。
unsafe extern "C" fn host_log_cb(ptr: *const u8, len: usize) {
    if ptr.is_null() || len == 0 {
        return;
    }
    let bytes = unsafe { std::slice::from_raw_parts(ptr, len) };
    let text = String::from_utf8_lossy(bytes);
    app_core::log::info!(target: "host.plugins", "{text}");
}

/// 解析工具链指纹所在目录：构建输出目录用自身；macOS bundle 的
/// `Contents/Frameworks` 用 `Contents/Resources/toolchain`（sidecar 放进
/// Frameworks 会被 codesign 当作未签名子组件，故资源目录存放）。
pub(crate) fn toolchain_slot_dir(dir: &Path) -> std::path::PathBuf {
    if dir.join(".toolchain").is_file() {
        return dir.to_path_buf();
    }
    if let Some(contents) = dir.parent() {
        let resources = contents.join("Resources").join("toolchain");
        if resources.join(".toolchain").is_file() {
            return resources;
        }
    }
    dir.to_path_buf()
}

/// 校验目录工具链指纹（与宿主构建指纹必须一致；混用工具链产物拒绝加载）。
pub fn validate_toolchain_dir(dir: &Path) -> Result<(), String> {
    let slot = toolchain_slot_dir(dir);
    let path = slot.join(".toolchain");
    validate_fingerprint_file(&path)
}

fn validate_fingerprint_file(path: &Path) -> Result<(), String> {
    let text = std::fs::read_to_string(path).map_err(|e| {
        format!(
            "插件/共享库目录缺少工具链指纹文件 {}（{e}）；拒绝加载可能混用工具链的产物",
            path.display()
        )
    })?;
    let actual = text.trim();
    let expected = current_fingerprint_trimmed();
    if actual != expected {
        return Err(format!(
            "工具链指纹不匹配: 宿主={expected:?}，产物({})={actual:?}（拒绝混用不同工具链的产物，请整批重建）",
            path.display()
        ));
    }
    Ok(())
}

/// 逐个工件侧车指纹校验（`<lib>.toolchain`，位于指纹目录内）。
fn validate_artifact_fingerprint(path: &Path, slot_dir: &Path) -> Result<(), String> {
    let file = path
        .file_name()
        .map(|s| s.to_string_lossy().into_owned())
        .unwrap_or_default();
    let sidecar = slot_dir.join(format!("{file}.toolchain"));
    validate_fingerprint_file(&sidecar)
}

/// 发现插件目录：`BALABALA_PLUGIN_DIR` 优先；否则识别 macOS `.app`
/// bundle 的 `Contents/Frameworks`（exe 在 `Contents/MacOS`）。
pub fn discover_plugin_dir() -> Option<PathBuf> {
    if let Some(dir) = std::env::var_os("BALABALA_PLUGIN_DIR") {
        let p = PathBuf::from(dir);
        if p.as_os_str().is_empty() {
            return None;
        }
        return Some(p);
    }
    let exe = std::env::current_exe().ok()?;
    let macos_dir = exe.parent()?;
    // Contents/MacOS/<host> -> Contents/Frameworks
    let bundle_frameworks = macos_dir.parent()?.join("Frameworks");
    if bundle_frameworks.is_dir() {
        return Some(bundle_frameworks);
    }
    // 兼容 exe 与 Frameworks 同级（测试 bundle 布局）。
    let sibling_frameworks = macos_dir.join("Frameworks");
    if sibling_frameworks.is_dir() {
        return Some(sibling_frameworks);
    }
    None
}

fn host_api(skeleton: &Skeleton) -> HostApi {
    HostApi {
        abi_version: ABI_VERSION,
        skeleton: skeleton as *const Skeleton,
        host_log: Some(host_log_cb),
    }
}

/// 调用入口并拦截 unwind（入口自身也有 `catch_unwind`；这里是宿主侧第二
/// 道闸，保证诊断路径可测且绝不把 panic 传出加载器）。
pub(crate) fn call_entry_catching<F>(domain: &str, f: F) -> Result<*const PluginApi, String>
where
    F: FnOnce() -> *const PluginApi,
{
    let result = std::panic::catch_unwind(std::panic::AssertUnwindSafe(f));
    match result {
        Ok(ptr) => Ok(ptr),
        Err(_) => Err(format!(
            "插件入口 panic: `{domain}` 的 register 入口 panic（已由 catch_unwind 拦截，拒绝加载）"
        )),
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct PluginApiInfo {
    pub abi_version: u32,
    pub name: String,
}

/// 校验插件返回的 `PluginApi`：空指针 / ABI 版本不匹配均点名拒绝。
pub(crate) fn validate_returned_api(
    domain: &str,
    ptr: *const PluginApi,
    expected_abi: u32,
) -> Result<PluginApiInfo, String> {
    if ptr.is_null() {
        return Err(format!(
            "插件入口失败: `{domain}` 的 register 返回 null（见日志中的插件诊断）"
        ));
    }
    let api = unsafe { &*ptr };
    if api.abi_version != expected_abi {
        return Err(format!(
            "插件 ABI 版本不匹配: `{domain}` plugin={} host={expected_abi}（拒绝加载）",
            api.abi_version
        ));
    }
    if api.name.is_null() {
        return Err(format!("插件 `{domain}` 返回的 name 为空指针"));
    }
    let name = unsafe { CStr::from_ptr(api.name) }
        .to_string_lossy()
        .into_owned();
    Ok(PluginApiInfo {
        abi_version: api.abi_version,
        name,
    })
}

fn register_embedded(skeleton: &Skeleton) -> Result<PluginReport, String> {
    let host = host_api(skeleton);
    let mut plugins = Vec::new();
    for entry in PLUGINS {
        let register = entry.builtin;
        let ptr = call_entry_catching(entry.domain, || unsafe { register(&host) })?;
        let api = validate_returned_api(entry.domain, ptr, ABI_VERSION)?;
        plugins.push(api.name);
    }
    app_core::log::info!(
        target: "host.plugins",
        "插件注册完成: mode=embedded count={} domains={:?}",
        plugins.len(),
        PLUGINS.iter().map(|p| p.domain).collect::<Vec<_>>()
    );
    let report = PluginReport {
        mode: PluginMode::Embedded,
        plugins,
    };
    record_report(&report);
    Ok(report)
}

/// 从指定目录按清单 dlopen 全部插件并注册进共享 `Skeleton`（严格模式：
/// 缺任一插件/指纹不符/ABI 不符/入口失败都返回点名错误）。
pub(crate) fn register_dynamic(skeleton: &Skeleton, dir: &Path) -> Result<PluginReport, String> {
    validate_toolchain_dir(dir)?;
    let fp_dir = toolchain_slot_dir(dir);
    let host = host_api(skeleton);
    let mut loaded = Vec::new();
    let mut names = Vec::new();
    for entry in PLUGINS {
        let path = dir.join(entry.lib_file);
        if !path.is_file() {
            return Err(format!(
                "插件文件缺失: `{}` 需要 {}（实际不存在: {}）",
                entry.domain,
                entry.lib_file,
                path.display()
            ));
        }
        validate_artifact_fingerprint(&path, &fp_dir)?;
        let library = unsafe { libloading::Library::new(&path) }.map_err(|e| {
            format!(
                "插件加载失败: `{}` dlopen {} 失败: {e}",
                entry.domain,
                path.display()
            )
        })?;
        // 从 dlopen 成功起就按进程常驻处理：即使后续注册失败，Skeleton 中
        // 可能已落下插件闭包/vtable，提前 dlclose 会导致析构悬空。
        let library = std::mem::ManuallyDrop::new(library);
        let register: PluginRegisterFn = unsafe {
            let sym = library.get::<PluginRegisterFn>(entry.symbol).map_err(|e| {
                format!(
                    "插件符号缺失: `{}`（{} 中找不到 `{}`）: {e}",
                    entry.domain,
                    path.display(),
                    strip_symbol(entry.symbol)
                )
            })?;
            *sym
        };
        let ptr = call_entry_catching(entry.domain, || unsafe { register(&host) })?;
        let api = validate_returned_api(entry.domain, ptr, ABI_VERSION)?;
        app_core::log::info!(
            target: "host.plugins",
            "插件注册: domain={} name={} path={}",
            entry.domain,
            api.name,
            path.display()
        );
        names.push(api.name.clone());
        loaded.push(LoadedPlugin {
            domain: entry.domain,
            path,
            api_name: api.name,
            library,
        });
    }
    {
        let mut slot = loaded_slot().lock().unwrap_or_else(|p| p.into_inner());
        slot.extend(loaded);
    }
    let domains: Vec<&str> = PLUGINS.iter().map(|p| p.domain).collect();
    app_core::log::info!(
        target: "host.plugins",
        "插件注册完成: mode=dynamic dir={} count={} domains={:?}",
        dir.display(),
        names.len(),
        domains
    );
    let report = PluginReport {
        mode: PluginMode::Dynamic(dir.to_path_buf()),
        plugins: names,
    };
    record_report(&report);
    Ok(report)
}

/// 统一注册入口：有插件目录 (bundle/Frameworks 或 BALABALA_PLUGIN_DIR) 时
/// dlopen 插件；否则用同一清单的内置函数直接调用（开发/测试形态）。
pub fn register_plugins(skeleton: &Skeleton) -> Result<PluginReport, String> {
    match discover_plugin_dir() {
        Some(dir) => register_dynamic(skeleton, &dir),
        None => register_embedded(skeleton),
    }
}

/// 供验收用的摘要行（不依赖日志初始化）。
pub fn verify_marker(report: &PluginReport) -> String {
    let mode = match &report.mode {
        PluginMode::Embedded => "embedded".to_string(),
        PluginMode::Dynamic(dir) => format!("dynamic:{}", dir.display()),
    };
    format!(
        "PLUGINS_REGISTERED mode={mode} count={} names={}",
        report.plugins.len(),
        report.plugins.join(",")
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::{AtomicBool, Ordering};

    fn rt() -> app_core::tokio::runtime::Handle {
        app_core::tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .expect("rt")
            .handle()
            .clone()
    }

    fn temp_dir(tag: &str) -> PathBuf {
        let nanos = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        let dir =
            std::env::temp_dir().join(format!("balabala-t1-{tag}-{}-{nanos}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    static GOOD_API: PluginApi = PluginApi::new(c"good-plugin");
    static BAD_ABI_API: PluginApi = PluginApi {
        abi_version: ABI_VERSION + 7,
        name: GOOD_API.name,
    };

    #[test]
    fn abi_version_mismatch_is_rejected_with_versions() {
        let ptr = &BAD_ABI_API as *const PluginApi;
        let err = validate_returned_api("bad-abi", ptr, ABI_VERSION).unwrap_err();
        assert!(err.contains("ABI"), "必须点名 ABI: {err}");
        assert!(
            err.contains(&format!("plugin={}", ABI_VERSION + 7)),
            "{err}"
        );
        assert!(err.contains(&format!("host={ABI_VERSION}")), "{err}");
    }

    #[test]
    fn null_api_pointer_is_rejected() {
        let err = validate_returned_api("null-plugin", std::ptr::null(), ABI_VERSION).unwrap_err();
        assert!(err.contains("null-plugin") && err.contains("null"), "{err}");
    }

    #[test]
    fn valid_api_returns_name() {
        let ptr = &GOOD_API as *const PluginApi;
        let info = validate_returned_api("good", ptr, ABI_VERSION).unwrap();
        assert_eq!(info.name, "good-plugin");
    }

    #[test]
    fn entry_panic_is_caught_and_named() {
        let err = call_entry_catching("panic-plugin", || panic!("boom")).unwrap_err();
        assert!(err.contains("panic-plugin"), "{err}");
        assert!(err.contains("panic"), "{err}");
        assert!(err.contains("catch_unwind"), "{err}");
    }

    #[test]
    fn missing_plugin_file_fails_with_named_artifact() {
        let dir = temp_dir("missing");
        std::fs::write(
            dir.join(".toolchain"),
            format!("{}\n", current_fingerprint_trimmed()),
        )
        .unwrap();
        let sk = Skeleton::new(rt());
        let err = register_dynamic(&sk, &dir).unwrap_err();
        assert!(err.contains("dialog"), "必须点名缺失插件: {err}");
        assert!(err.contains("libdialog_subsystem.dylib"), "{err}");
        assert!(err.contains("缺失"), "{err}");
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn invalid_dylib_fails_with_named_diagnostic() {
        let dir = temp_dir("baddylib");
        let fp = format!("{}\n", current_fingerprint_trimmed());
        std::fs::write(dir.join(".toolchain"), &fp).unwrap();
        let lib = dir.join("libdialog_subsystem.dylib");
        std::fs::write(&lib, b"not a mach-o library").unwrap();
        std::fs::write(format!("{}.toolchain", lib.display()), &fp).unwrap();
        let sk = Skeleton::new(rt());
        let err = register_dynamic(&sk, &dir).unwrap_err();
        assert!(
            err.contains("插件加载失败") && err.contains("dialog"),
            "{err}"
        );
        assert!(err.contains("libdialog_subsystem.dylib"), "{err}");
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn toolchain_fingerprint_mismatch_is_rejected() {
        let dir = temp_dir("badfp");
        std::fs::write(
            dir.join(".toolchain"),
            "rustc 0.0.0 (deadbeef)\ncargo 0.0.0\n",
        )
        .unwrap();
        let sk = Skeleton::new(rt());
        let err = register_dynamic(&sk, &dir).unwrap_err();
        assert!(err.contains("工具链指纹不匹配"), "{err}");
        assert!(err.contains("0.0.0"), "{err}");
        assert!(err.contains("整批重建"), "{err}");
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn embedded_registration_uses_unified_protocol_and_registers_all() {
        let sk = Skeleton::new(rt());
        // 仅登记一个子系统（dialog）验证内置入口协议；完整 bootstrap 由
        // host 集成测试覆盖。这里只校验同一清单顺序/入口不 panic。
        let host = host_api(&sk);
        let called = AtomicBool::new(false);
        let ptr = call_entry_catching("dialog", || {
            called.store(true, Ordering::SeqCst);
            unsafe { (PLUGINS[0].builtin)(&host) }
        })
        .expect("entry catch");
        let api = validate_returned_api("dialog", ptr, ABI_VERSION).expect("api valid");
        assert_eq!(api.name, "dialog");
        assert!(called.load(Ordering::SeqCst));
        assert!(PLUGINS.iter().map(|p| p.domain).eq([
            "dialog",
            "notice",
            "file",
            "asset",
            "lua",
            "cpp",
            "workspace",
            "agent",
            "missive",
            "detail",
            "mcp"
        ]));
    }

    #[test]
    fn plugin_manifest_matches_scripts_plugins_list() {
        let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("scripts/plugins.list");
        let text = std::fs::read_to_string(&path).expect("read scripts/plugins.list");
        let entries: Vec<(String, String, String)> = text
            .lines()
            .map(str::trim)
            .filter(|l| !l.is_empty() && !l.starts_with('#'))
            .map(|l| {
                let mut it = l.split_whitespace();
                (
                    it.next().unwrap().to_string(),
                    it.next().unwrap().to_string(),
                    it.next().unwrap().to_string(),
                )
            })
            .collect();
        let manifest: Vec<(String, String, String)> = PLUGINS
            .iter()
            .map(|p| {
                (
                    p.domain.to_string(),
                    p.lib_file.to_string(),
                    strip_symbol(p.symbol).to_string(),
                )
            })
            .collect();
        assert_eq!(
            manifest, entries,
            "src/host/plugins.rs 与 scripts/plugins.list 必须一致"
        );
    }
}
