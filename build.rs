//! T1 task 4.1：构建期工具链断言 + 工具链指纹（供宿主运行时校验插件目录）。
//!
//! 工具链固定不靠 `rust-toolchain.toml`（本地/CI 的 stable 通道命名不一致，
//! 且任务允许“构建断言 rustc --version”），而是 `scripts/toolchain.lock`
//! 记录最低限度的 `rustc <version>` / `cargo <version>` 两行；不匹配立即
//! 失败点名。升级流程 = 改 `scripts/toolchain.lock` → 整批重建 → 复跑
//! `scripts/verify-shared.sh`（见 `Docs/t1-dylib-rollout.md`）。

use std::path::Path;
use std::process::Command;

fn version_line(cmd: &str, arg: &str) -> String {
    let out = Command::new(cmd)
        .arg(arg)
        .output()
        .unwrap_or_else(|e| panic!("无法执行 `{cmd} {arg}` 读取工具链版本: {e}"));
    assert!(
        out.status.success(),
        "`{cmd} {arg}` 失败: {}",
        String::from_utf8_lossy(&out.stderr)
    );
    String::from_utf8_lossy(&out.stdout).trim().to_string()
}

fn main() {
    println!("cargo:rerun-if-changed=build.rs");
    println!("cargo:rerun-if-changed=scripts/toolchain.lock");

    let rustc = version_line(
        &std::env::var("RUSTC").unwrap_or_else(|_| "rustc".into()),
        "--version",
    );
    let cargo = version_line(
        &std::env::var("CARGO").unwrap_or_else(|_| "cargo".into()),
        "--version",
    );

    let lock_path = Path::new(env!("CARGO_MANIFEST_DIR")).join("scripts/toolchain.lock");
    let lock = std::fs::read_to_string(&lock_path)
        .unwrap_or_else(|e| panic!("缺少工具链 pin 文件 {}: {e}", lock_path.display()));
    let want_rustc = lock
        .lines()
        .find(|l| l.starts_with("rustc "))
        .unwrap_or_else(|| panic!("{} 缺少 `rustc` 行", lock_path.display()))
        .trim();
    let want_cargo = lock
        .lines()
        .find(|l| l.starts_with("cargo "))
        .unwrap_or_else(|| panic!("{} 缺少 `cargo` 行", lock_path.display()))
        .trim();

    assert!(
        rustc.starts_with(want_rustc),
        "工具链不匹配：期望 `{want_rustc}`，实际 `{rustc}`。请安装 pinned 工具链，或按升级流程修改 scripts/toolchain.lock 后整批重建。"
    );
    assert!(
        cargo.starts_with(want_cargo),
        "工具链不匹配：期望 `{want_cargo}`，实际 `{cargo}`。请安装 pinned 工具链，或按升级流程修改 scripts/toolchain.lock 后整批重建。"
    );

    println!("cargo:rustc-env=BALABALA_RUSTC_VERSION={rustc}");
    println!("cargo:rustc-env=BALABALA_CARGO_VERSION={cargo}");
    println!("cargo:rustc-env=BALABALA_TOOLCHAIN_FINGERPRINT={rustc} | {cargo}");
}
