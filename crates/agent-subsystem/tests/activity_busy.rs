//! change `activity-badge-and-host-quit-intent` task 1.3：`SessionIo::busy`
//! 读口的两半验证——
//!
//! 1. **桩默认**：未覆写的实现回 `false`（"新会话即闲"，零改动可编译）；
//! 2. **生产读口**：`RpcSessionIo::busy()` 直读上游活动观察口，其值来自
//!    探活种子——假 pi 的 `get_state` 回 `isStreaming:true` 时 spawn 即忙，
//!    缺字段时即闲（与上游 `Activity::from_probe` 同口径）。
//!
//! 假 pi 走根 crate 共享夹具 `tests/fixtures/fake_pi.rs`（rustc 按需编译，
//! 二进制名含 `rpc` 才进 rpc 协议分支——`rpc-mode` 标记才生效）。

use agent_subsystem::rpc_io::RpcSessionIo;
use agent_subsystem::session::{Liveness, SessionIo};
use agent_subsystem::template::default_template;
use std::fs;
use std::path::{Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};

/// 跨平台假 pi（二进制名含 `rpc` → 走 `rpc_main`，认 `rpc-mode` 标记）。
fn ensure_fake_rpc_pi() -> PathBuf {
    let src = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("..")
        .join("..")
        .join("tests")
        .join("fixtures")
        .join("fake_pi.rs");
    let mtime = fs::metadata(&src)
        .and_then(|m| m.modified())
        .ok()
        .and_then(|t| t.duration_since(UNIX_EPOCH).ok())
        .map(|d| d.as_millis())
        .unwrap_or(0);
    let exe = if cfg!(windows) { ".exe" } else { "" };
    let out = std::env::temp_dir().join(format!("balabala-fake-pi-rpc-{mtime}{exe}"));
    if out.exists() {
        return out;
    }
    let seq = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap()
        .as_nanos();
    let tmp = std::env::temp_dir().join(format!(
        "balabala-fake-pi-rpc-{mtime}-{}-{seq}.tmp{exe}",
        std::process::id()
    ));
    let st = std::process::Command::new("rustc")
        .arg("--edition")
        .arg("2021")
        .arg(&src)
        .arg("-o")
        .arg(&tmp)
        .status()
        .expect("rustc 应在 PATH（与 cargo 同工具链）");
    assert!(st.success(), "rustc 编译假 pi 应成功: {src:?}");
    let _ = fs::remove_file(tmp.with_extension("pdb"));
    match fs::rename(&tmp, &out) {
        Ok(_) => out,
        Err(_) if out.exists() => {
            let _ = fs::remove_file(&tmp);
            out
        }
        Err(_) => tmp,
    }
}

/// 独立 cwd（夹具会往 cwd 写 `pi-cmds.app_core::log` / `pwd.txt`，各测试互不串）。
fn temp_cwd(tag: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!(
        "activity-busy-{tag}-{}-{}",
        std::process::id(),
        SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap()
            .as_nanos()
    ));
    fs::create_dir_all(&dir).expect("测试 cwd 应可建");
    dir
}

/// 探活种子 = 忙：get_state 回 `isStreaming:true` → spawn 后读口即 `true`。
#[test]
fn production_busy_seeds_from_probe_streaming() {
    let bin = ensure_fake_rpc_pi();
    let cwd = temp_cwd("streaming");
    fs::write(cwd.join("rpc-mode"), "streaming").expect("标记应写出");

    let io = RpcSessionIo::spawn_with_bin(bin.to_str().unwrap(), &cwd, default_template().recipe())
        .expect("spawn 应成功");
    assert!(io.busy(), "探活种子 isStreaming=true → 忙");
    drop(io);
    let _ = fs::remove_dir_all(&cwd);
}

/// 探活种子 = 闲：get_state 缺 isStreaming 字段 → spawn 后读口即 `false`
/// （新会话默认闲，与「等待用户输入」一致）。
#[test]
fn production_busy_seeds_idle_when_probe_lacks_streaming() {
    let bin = ensure_fake_rpc_pi();
    let cwd = temp_cwd("idle");

    let io = RpcSessionIo::spawn_with_bin(bin.to_str().unwrap(), &cwd, default_template().recipe())
        .expect("spawn 应成功");
    assert!(!io.busy(), "探活缺字段 → 闲");
    drop(io);
    let _ = fs::remove_dir_all(&cwd);
}

/// 桩默认：未覆写 `busy` 的实现回 `false`（design D2——测试桩零改动可编译）。
#[test]
fn stub_default_busy_is_false() {
    struct Stub;
    impl SessionIo for Stub {
        fn liveness(&self) -> Liveness {
            Liveness {
                process_alive: true,
                saw_event: false,
                closed: false,
            }
        }
        fn shutdown(&mut self) {}
        fn as_any(&self) -> &dyn std::any::Any {
            self
        }
    }
    assert!(!Stub.busy(), "桩走 trait 默认 false");
}
