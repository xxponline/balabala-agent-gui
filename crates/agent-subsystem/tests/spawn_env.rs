//! change `fix-agent-spawn-path` task 3.2：spawn 级验证 ——
//!
//! 1. 子进程**实收**补全后的 PATH（假 pi 经 `rpc-env-dump` 标记落盘
//!    `path-env.txt`，与 `rpc-bridge-dump` 同时序保证：探活应答前已落盘）；
//! 2. 原生 exe 形态不触发 shell 探测（`shell_path_probed()` 取证缝）；
//! 3. 脚本 shim 形态（`#!/usr/bin/env sh`，解释器可解析）同样零探测。
//!
//! 假 pi 走根 crate 共享夹具 `tests/fixtures/fake_pi.rs`（rustc 按需编译，
//! 二进制名含 `rpc` 进 rpc 分支）。预期 PATH 由 `launch_env` 的公开纯核心
//! `merge_path`/`bin_dirs` 计算 —— 判据与生产同源，不漂移。

use agent_subsystem::launch_env;
use agent_subsystem::rpc_io::RpcSessionIo;
use agent_subsystem::template::default_template;
use std::fs;
use std::path::{Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};

/// 跨平台假 pi（二进制名含 `rpc` → rpc 分支；`rpc-env-dump` 标记 = 落盘 PATH）。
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

/// 独立 cwd（夹具落盘取证，各测试互不串）。
fn temp_cwd(tag: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!(
        "spawn-env-{tag}-{}-{}",
        std::process::id(),
        SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap()
            .as_nanos()
    ));
    fs::create_dir_all(&dir).expect("测试 cwd 应可建");
    dir
}

/// 预期 PATH（与生产判据同源：`merge_path("", inherited, bin_dirs)` ——
/// 原生/可解析形态不触发发现，shell 份为空）。
fn expected_path(bin: &Path) -> String {
    let inherited = std::env::var("PATH").unwrap_or_default();
    launch_env::merge_path("", &inherited, &launch_env::bin_dirs(bin))
}

/// 原生 exe：子进程实收补全 PATH + 全程零 shell 探测。
#[test]
fn native_pi_child_receives_augmented_path_without_shell_probe() {
    let bin = ensure_fake_rpc_pi();
    let cwd = temp_cwd("native");
    fs::write(cwd.join("rpc-env-dump"), "").expect("取证标记应写出");
    assert!(
        !launch_env::shell_path_probed(),
        "前置：本进程尚未探测过 shell"
    );

    let io = RpcSessionIo::spawn_with_bin(bin.to_str().unwrap(), &cwd, default_template().recipe())
        .expect("spawn 应成功");
    // 探活返回 ⇒ 取证已落盘（夹具时序保证）。
    let got = fs::read_to_string(cwd.join("path-env.txt")).expect("path-env 取证应落盘");
    assert_eq!(got, expected_path(&bin), "子进程 PATH 应为补全后的合并值");
    assert!(
        !launch_env::shell_path_probed(),
        "原生 exe 形态不应触发 shell 探测"
    );
    drop(io);
}

/// 脚本 shim（`#!/usr/bin/env sh`，解释器在继承 PATH 可解析）：
/// 同样零探测，且 shim 自身目录进 PATH。
#[cfg(unix)]
#[test]
fn script_shim_pi_child_receives_augmented_path_without_shell_probe() {
    use std::os::unix::fs::PermissionsExt;

    let exe = ensure_fake_rpc_pi();
    let shim_dir = temp_cwd("shim-bin");
    let shim = shim_dir.join("pi-shim");
    fs::write(
        &shim,
        format!("#!/usr/bin/env sh\nexec \"{}\" \"$@\"\n", exe.display()),
    )
    .expect("shim 应写出");
    let mut perm = fs::metadata(&shim).unwrap().permissions();
    perm.set_mode(0o755);
    fs::set_permissions(&shim, perm).unwrap();

    let cwd = temp_cwd("shim");
    fs::write(cwd.join("rpc-env-dump"), "").expect("取证标记应写出");
    assert!(
        !launch_env::shell_path_probed(),
        "前置：本进程尚未探测过 shell"
    );

    let io =
        RpcSessionIo::spawn_with_bin(shim.to_str().unwrap(), &cwd, default_template().recipe())
            .expect("shim spawn 应成功");
    let got = fs::read_to_string(cwd.join("path-env.txt")).expect("path-env 取证应落盘");
    assert_eq!(got, expected_path(&shim), "子进程 PATH 应含 shim 目录");
    assert!(
        !launch_env::shell_path_probed(),
        "解释器可解析的脚本 shim 不应触发 shell 探测"
    );
    drop(io);
}
