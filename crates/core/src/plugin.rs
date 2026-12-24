//! T1 插件 ABI（Rust 共享动态库方案的 C 入口最小函数表）。
//!
//! - [`HostApi`]：宿主交给插件的极小函数表（ABI 版本 + 共享 [`Skeleton`]
//!   指针 + 可选 `host_log` 回调）。插件把 `Subsystem` / 端口 / 面板工厂
//!   声明直接登记进宿主拥有的 `Skeleton`（Rust ABI；不压成 C 字节流）。
//! - [`PluginApi`]：插件返回的登记信息（ABI 版本 + 插件域名的 C 字符串）。
//! - [`PluginRegisterFn`]：每个子系统导出
//!   `unsafe extern "C" fn <domain>_register(*const HostApi) -> *const PluginApi`。
//!
//! 纪律：入口内 `catch_unwind`，**绝不跨 C ABI 放 unwind**；失败返回 null
//! 并经 `host_log` 点名。宿主侧校验 ABI 版本与返回表。

use std::ffi::{CStr, c_char};

use crate::skeleton::Skeleton;

/// 宿主/插件共享的 ABI 版本常量（不兼容变更递增）。
pub const ABI_VERSION: u32 = 1;

/// 宿主注入给插件的最小 ABI 表。
#[repr(C)]
pub struct HostApi {
    /// 宿主 ABI 版本；插件入口必须校验等于 [`ABI_VERSION`]。
    pub abi_version: u32,
    /// 宿主拥有的装配表（wire 前由插件经 `declare_subsystem` 登记）。
    pub skeleton: *const Skeleton,
    /// 可选日志回调：UTF-8 字节指针 + 长度，宿主接到统一日志漏斗。
    pub host_log: Option<unsafe extern "C" fn(ptr: *const u8, len: usize)>,
}

/// 插件导出的最小登记信息。
#[repr(C)]
pub struct PluginApi {
    /// 插件编译期 ABI 版本；宿主必须校验等于 [`ABI_VERSION`]。
    pub abi_version: u32,
    /// 插件域名（NUL 结尾的 C 字符串，静态生命周期）。
    pub name: *const c_char,
}

// SAFETY: `PluginApi` 是不可变静态登记描述符（只含 ABI 版本与静态 C
// 字符串指针）；跨线程读取安全。
unsafe impl Send for PluginApi {}
unsafe impl Sync for PluginApi {}

impl PluginApi {
    /// 按静态 C 字符串构造（`c"agent"` 等）。
    pub const fn new(name: &'static CStr) -> Self {
        Self {
            abi_version: ABI_VERSION,
            name: name.as_ptr(),
        }
    }

    /// 按 NUL 结尾的静态字节字面量构造（供 `export_plugin!` 宏使用）。
    pub const fn from_bytes(bytes: &'static [u8]) -> Self {
        Self {
            abi_version: ABI_VERSION,
            name: bytes.as_ptr() as *const c_char,
        }
    }
}

/// 子系统导出入口的函数类型（宿主 dlsym / 内置清单统一使用）。
pub type PluginRegisterFn = unsafe extern "C" fn(host: *const HostApi) -> *const PluginApi;

/// 向宿主日志回调（或 core 日志漏斗）写一条点名诊断。
fn log_host(host_log: Option<unsafe extern "C" fn(*const u8, usize)>, msg: &str) {
    if let Some(cb) = host_log {
        // 回调由宿主提供，不得 panic；此处只把有效字节交出去。
        unsafe { cb(msg.as_ptr(), msg.len()) };
    } else {
        crate::log::error!("{msg}");
    }
}

fn api_name(api: &PluginApi) -> String {
    if api.name.is_null() {
        return "<unnamed>".to_string();
    }
    unsafe { CStr::from_ptr(api.name) }
        .to_string_lossy()
        .into_owned()
}

/// 插件入口公共壳：校验宿主 ABI / skeleton 指针 → `catch_unwind` 执行
/// 声明闭包 → 成功返回 `api` 指针，失败经日志点名并返回 null。
///
/// 该函数自身不跨 FFI 边界 unwind；`extern "C"` 入口只需在 `unsafe` 块里
/// 调用它（见 `export_plugin!`）。
pub unsafe fn run_plugin_register(
    host: *const HostApi,
    api: &'static PluginApi,
    build: impl FnOnce(&Skeleton) -> Result<(), String>,
) -> *const PluginApi {
    let Some(host_ref) = (unsafe { host.as_ref() }) else {
        log_host(None, "plugin register: host 指针为空");
        return std::ptr::null();
    };
    let host_abi = host_ref.abi_version;
    let skeleton_ptr = host_ref.skeleton;
    let host_log = host_ref.host_log;
    let name = api_name(api);

    if host_abi != ABI_VERSION {
        log_host(
            host_log,
            &format!(
                "plugin `{name}` ABI 版本不匹配: plugin={} host={host_abi}（拒绝注册）",
                api.abi_version
            ),
        );
        return std::ptr::null();
    }
    if api.abi_version != ABI_VERSION {
        log_host(
            host_log,
            &format!(
                "plugin `{name}` 编译期 ABI 版本不匹配: plugin={} host={ABI_VERSION}（拒绝注册）",
                api.abi_version
            ),
        );
        return std::ptr::null();
    }
    if skeleton_ptr.is_null() {
        log_host(
            host_log,
            &format!("plugin `{name}` register: skeleton 指针为空"),
        );
        return std::ptr::null();
    }

    let result = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
        let skeleton = unsafe { &*skeleton_ptr };
        build(skeleton)
    }));
    match result {
        Ok(Ok(())) => {
            crate::log::info!(
                target: "plugin",
                "plugin register ok: name={name} abi={ABI_VERSION}"
            );
            api as *const PluginApi
        }
        Ok(Err(err)) => {
            log_host(
                host_log,
                &format!("plugin `{name}` register 失败: {err}（拒绝注册）"),
            );
            std::ptr::null()
        }
        Err(_) => {
            log_host(
                host_log,
                &format!("plugin `{name}` register panic（已由 catch_unwind 拦截，拒绝注册）"),
            );
            std::ptr::null()
        }
    }
}

/// 子系统导出统一 C 注册入口的宏。
///
/// 展开为：
/// `#[unsafe(no_mangle)] pub unsafe extern "C" fn <fn>(host) -> *const PluginApi`，
/// 内部把本 crate 的 `assembly::subsystems()` 逐项声明进宿主共享 `Skeleton`。
#[macro_export]
macro_rules! export_plugin {
    ($fn_name:ident, $plugin_name:literal) => {
        #[unsafe(no_mangle)]
        pub unsafe extern "C" fn $fn_name(
            host: *const $crate::plugin::HostApi,
        ) -> *const $crate::plugin::PluginApi {
            static API: $crate::plugin::PluginApi =
                $crate::plugin::PluginApi::from_bytes(concat!($plugin_name, "\0").as_bytes());
            unsafe {
                $crate::plugin::run_plugin_register(host, &API, |skeleton| {
                    for sub in crate::assembly::subsystems() {
                        skeleton
                            .declare_subsystem(sub.as_ref())
                            .map_err(|e| format!("{}: {e}", sub.id()))?;
                    }
                    Ok(())
                })
            }
        }
    };
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::{AtomicBool, Ordering};
    use std::sync::{Arc, Mutex};

    static TEST_API: PluginApi = PluginApi::new(c"test-plugin");
    static BAD_API: PluginApi = PluginApi {
        abi_version: ABI_VERSION + 1,
        name: TEST_API.name,
    };

    #[test]
    fn host_abi_mismatch_rejects_before_build() {
        let calls = Arc::new(AtomicBool::new(false));
        let records = Arc::new(Mutex::new(Vec::<String>::new()));
        unsafe extern "C" fn cb(ptr: *const u8, len: usize) {
            let bytes = unsafe { std::slice::from_raw_parts(ptr, len) };
            // 测试回调用全局记录集合，见下方 helper 注入替代。
            let _ = bytes;
        }
        let sk = Skeleton::new(
            crate::tokio::runtime::Builder::new_current_thread()
                .enable_all()
                .build()
                .unwrap()
                .handle()
                .clone(),
        );
        let host = HostApi {
            abi_version: ABI_VERSION + 1,
            skeleton: &sk as *const Skeleton,
            host_log: Some(cb),
        };
        let c = calls.clone();
        let ptr = unsafe {
            run_plugin_register(&host, &TEST_API, |_| {
                c.store(true, Ordering::SeqCst);
                Ok(())
            })
        };
        assert!(ptr.is_null(), "宿主 ABI 不匹配必须拒绝");
        assert!(!calls.load(Ordering::SeqCst), "拒绝发生在 build 之前");
        let _ = records;
    }

    #[test]
    fn plugin_abi_mismatch_rejects_before_build() {
        let sk = Skeleton::new(
            crate::tokio::runtime::Builder::new_current_thread()
                .enable_all()
                .build()
                .unwrap()
                .handle()
                .clone(),
        );
        let host = HostApi {
            abi_version: ABI_VERSION,
            skeleton: &sk as *const Skeleton,
            host_log: None,
        };
        let mut called = false;
        let ptr = unsafe {
            run_plugin_register(&host, &BAD_API, |_| {
                called = true;
                Ok(())
            })
        };
        assert!(ptr.is_null());
        assert!(!called);
    }

    #[test]
    fn panic_in_build_is_caught_and_returns_null() {
        let sk = Skeleton::new(
            crate::tokio::runtime::Builder::new_current_thread()
                .enable_all()
                .build()
                .unwrap()
                .handle()
                .clone(),
        );
        let host = HostApi {
            abi_version: ABI_VERSION,
            skeleton: &sk as *const Skeleton,
            host_log: None,
        };
        let ptr = unsafe { run_plugin_register(&host, &TEST_API, |_| panic!("boom in plugin")) };
        assert!(ptr.is_null(), "panic 必须被拦截并返回 null");
    }

    #[test]
    fn host_log_receives_named_diagnostic() {
        use std::sync::OnceLock;
        static LOGS: OnceLock<Mutex<Vec<String>>> = OnceLock::new();
        unsafe extern "C" fn cb(ptr: *const u8, len: usize) {
            let bytes = unsafe { std::slice::from_raw_parts(ptr, len) };
            LOGS.get_or_init(|| Mutex::new(Vec::new()))
                .lock()
                .unwrap()
                .push(String::from_utf8_lossy(bytes).into_owned());
        }
        let sk = Skeleton::new(
            crate::tokio::runtime::Builder::new_current_thread()
                .enable_all()
                .build()
                .unwrap()
                .handle()
                .clone(),
        );
        let host = HostApi {
            abi_version: ABI_VERSION,
            skeleton: &sk as *const Skeleton,
            host_log: Some(cb),
        };
        let ptr = unsafe {
            run_plugin_register(&host, &TEST_API, |_| Err("某个端口声明失败".into()))
        };
        assert!(ptr.is_null());
        let logs = LOGS.get().expect("日志已写入").lock().unwrap();
        assert!(
            logs.iter()
                .any(|l| l.contains("test-plugin") && l.contains("某个端口声明失败")),
            "日志必须点名插件与原因: {logs:?}"
        );
    }

    #[test]
    fn success_returns_api_pointer() {
        let sk = Skeleton::new(
            crate::tokio::runtime::Builder::new_current_thread()
                .enable_all()
                .build()
                .unwrap()
                .handle()
                .clone(),
        );
        let host = HostApi {
            abi_version: ABI_VERSION,
            skeleton: &sk as *const Skeleton,
            host_log: None,
        };
        let mut called = false;
        let ptr = unsafe {
            run_plugin_register(&host, &TEST_API, |_| {
                called = true;
                Ok(())
            })
        };
        assert_eq!(ptr, &TEST_API as *const PluginApi);
        assert!(called);
    }
}
