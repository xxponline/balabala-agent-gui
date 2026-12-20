//! 依赖/契约门禁测试（阶段 A task 1.2 + T1 facade 定案 task 3.4）。
//!
//! - `core/src/contract/**` 不得出现三方/通道类型（`kameo` / `oneshot` /
//!   `tokio::`）—— 端口签名只用 std Future 与 serde 数据（kameo 依赖存在于
//!   core 仅作 facade 折叠，不暴露在契约面）；
//! - `core` 的 `Cargo.toml`：必须折叠 facade 依赖（serde/serde_json/tokio/
//!   kameo/log），不得依赖 `gpui-kit` / `logging` / `pi-shell-rs`。

use std::fs;
use std::path::{Path, PathBuf};

fn walk_rs(dir: &Path, out: &mut Vec<PathBuf>) {
    for entry in fs::read_dir(dir).expect("read_dir") {
        let p = entry.expect("entry").path();
        if p.is_dir() {
            walk_rs(&p, out);
        } else if p.extension().is_some_and(|e| e == "rs") {
            out.push(p);
        }
    }
}

#[test]
fn contract_face_has_no_framework_or_channel_types() {
    let dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("src/contract");
    let mut files = Vec::new();
    walk_rs(&dir, &mut files);
    assert!(!files.is_empty(), "contract 目录应有契约文件");
    let mut bad = Vec::new();
    for f in &files {
        let text = fs::read_to_string(f).expect("read");
        for (i, line) in text.lines().enumerate() {
            let code = line.split("//").next().unwrap_or("");
            for needle in ["kameo", "oneshot", "tokio::"] {
                if code.contains(needle) {
                    bad.push(format!("{}:{}: {needle}", f.display(), i + 1));
                }
            }
        }
    }
    assert!(
        bad.is_empty(),
        "contract 面出现禁用类型（端口签名只允许 std Future + serde 数据）: {bad:#?}"
    );
}

#[test]
fn core_is_the_third_party_facade() {
    let manifest =
        fs::read_to_string(Path::new(env!("CARGO_MANIFEST_DIR")).join("Cargo.toml")).expect("read");
    // facade 折叠必须依赖的第三方（T1 §1.2）。
    for required in ["serde ", "serde_json ", "tokio ", "kameo ", "log ", "schemars "] {
        assert!(
            manifest.lines().any(|l| l.starts_with(required) || l.contains(&format!("{required}="))),
            "core 必须折叠 facade 依赖 {required}"
        );
    }
    // 禁止进 core 的依赖。
    for banned in ["gpui-kit ", "logging ", "pi-shell-rs "] {
        assert!(
            !manifest.lines().any(|l| l.starts_with(banned) || l.contains(&format!("{banned}="))),
            "core 不得依赖 {banned}"
        );
    }
}

#[test]
fn facade_reexports_are_reachable() {
    let _ = crate::log::Level::Info;
    let _ = std::mem::size_of::<crate::schemars::Schema>();
    let _ = std::mem::size_of::<crate::kameo::error::Infallible>();
    let _: crate::serde_json::Value = crate::serde_json::json!({});
    let _ = crate::tokio::runtime::Handle::try_current;
    fn assert_serialize<T: crate::serde::Serialize>() {}
    assert_serialize::<u8>();
}
