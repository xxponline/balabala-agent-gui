//! change `no-native-dialogs-in-tests` task 3.1：原生对话框源码红线守卫
//! （spec `test-hermeticity` req2；沿 `log_guards` / `launcher_zone_guards`
//! 的 BANNED-token 先例）。
//!
//! **红线**：全仓 `rfd::` 引用必须位于门控区内——命中行须满足其一：
//! ① 回看 5 行内有约定标记 `// rfd-gate: prod-only`；② 命中位于某个
//! `#[cfg(not(test))]` 门控函数体内（向上找最近的 fn 签名行，其紧邻上方
//! （跳过文档/注释）须是该属性）。
//!
//! **怎么修**：把 rfd 胶水收进一个 `#[cfg(not(test))]` 门控函数（生产实现 +
//! `#[cfg(test)]` no-op 实现，参考 `src/host/dialogs.rs`），调用点只走门控
//! 函数；或在确有豁免的行上方 5 行内加 `// rfd-gate: prod-only` 标记。
//!
//! **扫描范围**：各 crate 的 `src/` 与 `tests/`（`.rs` 文本扫描，注释行跳过
//! ——未编译的文本不算引用）。needle 运行时拼接，避免守卫自命中。

use std::path::{Path, PathBuf};

/// 收集扫描根：根 crate 与各成员 crate 的 `src/`、`tests/`。
fn scan_roots() -> Vec<PathBuf> {
    let root = Path::new(env!("CARGO_MANIFEST_DIR"));
    let mut dirs = vec![root.join("src"), root.join("tests")];
    if let Ok(entries) = root.join("crates").read_dir() {
        for entry in entries.flatten() {
            let pkg = entry.path();
            for sub in ["src", "tests"] {
                let p = pkg.join(sub);
                if p.is_dir() {
                    dirs.push(p);
                }
            }
        }
    }
    dirs
}

fn collect_rs(dir: &Path, out: &mut Vec<PathBuf>) {
    let Ok(entries) = std::fs::read_dir(dir) else {
        return;
    };
    for entry in entries.flatten() {
        let p = entry.path();
        if p.is_dir() {
            collect_rs(&p, out);
        } else if p.extension().is_some_and(|e| e == "rs") {
            out.push(p);
        }
    }
}

/// 判定命中行是否在门控区：
/// ① 回看 5 行内有 `// rfd-gate: prod-only` 标记；或
/// ② 命中在某个 `#[cfg(not(test))]` 门控函数体内——向上找最近的 fn
///    签名行，再在其紧邻上方（跳过空行/文档/注释）查该属性。
fn gated(lines: &[&str], hit: usize) -> bool {
    let window = hit.saturating_sub(5);
    if (window..hit).any(|i| lines[i].trim().starts_with("// rfd-gate: prod-only")) {
        return true;
    }
    let Some(fn_line) = (0..hit).rev().find(|&i| is_fn_signature(lines[i])) else {
        return false;
    };
    let mut j = fn_line;
    while j > 0 {
        j -= 1;
        let t = lines[j].trim();
        if t.is_empty() || t.starts_with("//") {
            continue; // 文档/注释夹层不挡属性
        }
        return t == "#[cfg(not(test))]";
    }
    false
}

/// fn 签名行探测（顶层或缩进均可；含 `fn ` 且以 fn/item 前缀开头）。
fn is_fn_signature(line: &str) -> bool {
    let t = line.trim();
    (t.starts_with("fn ")
        || t.starts_with("pub ")
        || t.starts_with("pub(crate) ")
        || t.starts_with("async ")
        || t.starts_with("pub async ")
        || t.starts_with("unsafe ")
        || t.starts_with("const "))
        && t.contains("fn ")
}

#[test]
fn rfd_references_live_only_in_production_gated_regions() {
    // 运行时拼 needle：`"rfd" + "::"`，守卫源码里不出现连续字面量（防自命中）。
    let needle = ["rfd", "::"].concat();

    let mut files = Vec::new();
    for dir in scan_roots() {
        collect_rs(&dir, &mut files);
    }

    let mut violations = Vec::new();
    for file in &files {
        let Ok(text) = std::fs::read_to_string(file) else {
            continue;
        };
        let lines: Vec<&str> = text.lines().collect();
        for (idx, line) in lines.iter().enumerate() {
            let trimmed = line.trim();
            if trimmed.starts_with("//") {
                continue; // 注释行未编译，不算引用
            }
            if line.contains(&needle) && !gated(&lines, idx) {
                let rel = file
                    .strip_prefix(env!("CARGO_MANIFEST_DIR"))
                    .unwrap_or(file)
                    .display();
                violations.push(format!("  {rel}:{}: {trimmed}", idx + 1));
            }
        }
    }

    assert!(
        violations.is_empty(),
        "原生对话框引用必须位于门控区（fn 属性 #[cfg(not(test))] 或\n\
         // rfd-gate: prod-only 标记）——修法见本文件头注释。违规命中:\n{}",
        violations.join("\n")
    );
}
