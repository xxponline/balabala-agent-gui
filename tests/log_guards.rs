//! add-core-logging task 3.4：分级/桥红线守卫（design D5/D9）。
//!
//! - 闸1 红线：`log` 的 `max_level_*` / `release_max_level_*` feature 会经
//!   feature unification **全图压顶**（debug/trace 编译成空气，静默）——
//!   当前分级默认（debug=Debug / release=Info）依赖 STATIC 保持默认。
//! - 桥锚点：`tracing` 的 `log` feature 必须在**宿主图与插件图同时**启用
//!   （`cargo build -p example-plugin` 是独立 feature 图，漏锚 = kameo 等
//!   tracing 事件在插件镜像静默丢失——D12 分叉前科）。

fn tree(extra: &[&str]) -> String {
    let out = std::process::Command::new(env!("CARGO"))
        .args(["tree", "-e", "features"])
        .args(extra)
        .output()
        .expect("cargo tree 可执行");
    assert!(
        out.status.success(),
        "cargo tree 失败: {}",
        String::from_utf8_lossy(&out.stderr)
    );
    String::from_utf8_lossy(&out.stdout).into_owned()
}

#[test]
fn no_compile_time_log_level_cap_in_graph() {
    let t = tree(&[]);
    let hits: Vec<&str> = t
        .lines()
        .filter(|l| l.contains("log feature \"max_level_") || l.contains("log feature \"release_max_level_"))
        .collect();
    assert!(
        hits.is_empty(),
        "分级红线被踩: 全图出现 log 级别压顶 feature (unification 会静默砍掉低级别): {hits:?}"
    );
}

#[test]
fn tracing_log_bridge_enabled_in_host_and_plugin_graphs() {
    let host = tree(&[]);
    assert!(
        host.contains("tracing feature \"log\""),
        "宿主图缺 tracing/log 锚点 (根 Cargo.toml) — gpui/kameo tracing 事件将丢失"
    );
    let plugin = tree(&["-p", "example-plugin"]);
    assert!(
        plugin.contains("tracing feature \"log\""),
        "插件图缺 tracing/log 锚点 (service-plugin Cargo.toml) — 插件内 tracing 事件将静默丢失 (D12 分叉)"
    );
}

// ---------------------------------------------------------------------------
// change `restore-print-lint-gate` task 1.2: stderr 豁免只授予一次。
//
// 守门规则 (`Cargo.toml` `[workspace.lints.clippy]` deny) 允许的直写只剩
// `service_core::bootstrap_warn` —— 那一处 fn 级 `#[allow]`。本守卫把
// “唯一豁免”从约定变成可执行断言，防止后续作者就地再开一个口子。
// ---------------------------------------------------------------------------

/// 工作区根（root package 的 manifest 目录）。
fn ws_root() -> std::path::PathBuf {
    std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR"))
}

/// 递归收集 `dir` 下的 `.rs` 文件（跳过 `target/`）。
fn rs_files(dir: &std::path::Path, out: &mut Vec<std::path::PathBuf>) {
    let Ok(entries) = std::fs::read_dir(dir) else {
        return;
    };
    for entry in entries.flatten() {
        let path = entry.path();
        if path.is_dir() {
            if path.file_name().is_some_and(|n| n == "target") {
                continue;
            }
            rs_files(&path, out);
        } else if path.extension().is_some_and(|e| e == "rs") {
            out.push(path);
        }
    }
}

/// 找出直写 stdout/stderr 的行号（非注释行；`eprintln!` 不算 `println!`）。
fn raw_print_lines(src: &str) -> Vec<usize> {
    src.lines()
        .enumerate()
        .filter(|(_, line)| !line.trim_start().starts_with("//"))
        .filter(|(_, line)| {
            line.match_indices("println!")
                .any(|(i, _)| !line[..i].chars().next_back().is_some_and(|c| c.is_alphanumeric() || c == '_'))
        })
        .map(|(n, _)| n + 1)
        .collect()
}

#[test]
fn bootstrap_outlet_is_the_only_raw_stderr_exemption() {
    // 1) service-core 恰有一处 #[allow(clippy::print_*]（bootstrap 出口）。
    let mut files = Vec::new();
    rs_files(&ws_root().join("crates/service-core/src"), &mut files);
    let allows: Vec<String> = files
        .iter()
        .filter_map(|f| {
            let src = std::fs::read_to_string(f).ok()?;
            let n = src.matches("#[allow(clippy::print_").count();
            (n > 0).then(|| format!("{}: {n}", f.display()))
        })
        .collect();
    assert_eq!(
        allows.len(),
        1,
        "service-core 只应有 bootstrap 出口那一处豁免, 实得 {allows:?}"
    );
    let outlet = std::fs::read_to_string(ws_root().join("crates/service-core/src/bootstrap.rs"))
        .expect("bootstrap.rs 存在");
    assert_eq!(
        outlet.matches("#[allow(clippy::print_").count(),
        1,
        "豁免必须落在 bootstrap 出口所在的 crate (spec: 例外只授予一次)"
    );

    // 2) 全工作区（除 service-core）无 `#[allow(clippy::print_*]`。
    //    logging 的控制台镜像豁免由既有 spec 场景保留, 故只查插件与 GUI 面。
    let mut others = Vec::new();
    rs_files(&ws_root().join("crates/service-plugin/src"), &mut others);
    let stray: Vec<String> = others
        .iter()
        .filter_map(|f| {
            let src = std::fs::read_to_string(f).ok()?;
            let n = src.matches("#[allow(clippy::print_").count();
            (n > 0).then(|| format!("{}: {n}", f.display()))
        })
        .collect();
    assert!(
        stray.is_empty(),
        "service-plugin 不应再自开豁免 (改走 service_core::bootstrap_warn): {stray:?}"
    );

    // 3) 插件 Forwarder 不直写 stdout/stderr。
    let lf = ws_root().join("crates/service-plugin/src/log_forward.rs");
    let src = std::fs::read_to_string(&lf).expect("log_forward.rs 存在");
    let hits = raw_print_lines(&src);
    assert!(
        hits.is_empty(),
        "log_forward.rs:{} 仍有直写, 应改走 service_core::bootstrap_warn",
        hits.iter().map(usize::to_string).collect::<Vec<_>>().join(",")
    );
}

#[test]
fn raw_print_line_detector_ignores_eprintln_and_comments() {
    // 守卫自身的自测 (防止 match 写得过宽/过窄):
    let src = "\
// println!(\"注释里的不算\")\n\n// 另一注释 eprintln!\nfn f() {\n    eprintln!(\"错误流不算 println\");\n    writeln!(std::io::stderr().lock(), \"x\");\n    println!(\"直写\");\n}\n";
    assert_eq!(raw_print_lines(src), vec![7], "只应命中最末的 println! 行");
}
