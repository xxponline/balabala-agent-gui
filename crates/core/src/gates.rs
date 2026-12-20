//! 依赖/契约门禁测试（阶段 A task 1.2）。
//!
//! - `core/src/contract/**` 不得出现三方/通道类型（`kameo` / `oneshot` /
//!   `tokio::`）—— 端口签名只用 std Future 与 serde 数据；
//! - `core` 的 `Cargo.toml` 不得依赖 `gpui-kit` / `kameo` / `logging` /
//!   `pi-shell-rs`（tokio 仅作 `runtime::Handle` 类型使用）。
//!
//! （`cargo tree -p core` / `-p core-ui` 的命令行门禁见验收清单。）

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
            // 去掉行注释后再判（注释可提及历史形态）。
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
fn core_dependencies_stay_neutral() {
    let manifest =
        fs::read_to_string(Path::new(env!("CARGO_MANIFEST_DIR")).join("Cargo.toml")).expect("read");
    for banned in ["gpui-kit", "kameo", "logging", "pi-shell-rs"] {
        let dep_line = format!("{banned} ");
        assert!(
            !manifest.lines().any(|l| l.contains(&format!("{dep_line}=")) || l.starts_with(&dep_line)),
            "core 不得依赖 {banned}"
        );
    }
}
