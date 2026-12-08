//! add-core-logging task 3.4：分级/桥红线守卫（design D5/D9）。
//!
//! - 闸1 红线：`log` 的 `max_level_*` / `release_max_level_*` feature 会经
//!   feature unification **全图压顶**（debug/trace 编译成空气，静默）——
//!   当前分级默认（debug=Debug / release=Info）依赖 STATIC 保持默认。
//! - 桥锚点：`tracing` 的 `log` feature 必须在宿主图启用（change
//!   `retire-router-vml` 5.1：原"宿主图与插件图同时"的插件半边随
//!   example-plugin 退役 —— D12 分叉前科注记留档，插件图不复存在）。

fn tree() -> String {
    let out = std::process::Command::new(env!("CARGO"))
        .args(["tree", "-e", "features"])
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
    let t = tree();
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
fn tracing_log_bridge_enabled_in_host_graph() {
    let host = tree();
    assert!(
        host.contains("tracing feature \"log\""),
        "宿主图缺 tracing/log 锚点 (根 Cargo.toml) — gpui/kameo tracing 事件将丢失"
    );
    // change retire-router-vml 5.1: 插件图半边随 example-plugin 退役
    // (原 `cargo build -p example-plugin` 独立 feature 图的互指锚点 ——
    // D12 分叉前科注记留档, 插件图不复存在)。
}

// ---------------------------------------------------------------------------
// change `restore-print-lint-gate` task 1.2: stderr 豁免只授予一次。
//
// 守门规则 (`Cargo.toml` `[workspace.lints.clippy]` deny) 允许的直写只剩
// `logging::bootstrap_warn` —— 那一处 fn 级 `#[allow]`。本守卫把
// “唯一豁免”从约定变成可执行断言，防止后续作者就地再开一个口子。
// change `retire-router-vml` D1: 出口自 service-core 迁 logging（随
// `bootstrap_warn` 归位），唯一性不变量不变，扫描面随迁。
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
    // 1) logging 恰有两处已知 #[allow(clippy::print_*]：bootstrap 出口
    //    （change retire-router-vml D1 自 service-core 迁入）+ funnel
    //    控制台镜像（既有 spec 场景保留，原守卫已豁免本 crate）。
    //    “唯一豁免”不变量 = 不得出现第三处。
    let mut files = Vec::new();
    rs_files(&ws_root().join("crates/logging/src"), &mut files);
    let mut allows: Vec<String> = files
        .iter()
        .filter_map(|f| {
            let src = std::fs::read_to_string(f).ok()?;
            let n = src.matches("#[allow(clippy::print_").count();
            (n > 0).then(|| format!("{}: {n}", f.display()))
        })
        .collect();
    allows.sort();
    let bootstrap_outlet = ws_root().join("crates/logging/src/bootstrap.rs");
    let funnel_mirror = ws_root().join("crates/logging/src/funnel.rs");
    let mut expect = vec![
        format!("{}: 1", bootstrap_outlet.display()),
        format!("{}: 1", funnel_mirror.display()),
    ];
    expect.sort();
    assert_eq!(
        allows, expect,
        "logging 只应有出口 + 控制台镜像两处已知豁免 (不得开第三口)"
    );
    let outlet = std::fs::read_to_string(&bootstrap_outlet)
        .expect("bootstrap.rs 存在 (随 D1 迁 logging)");
    assert_eq!(
        outlet.matches("#[allow(clippy::print_").count(),
        1,
        "豁免必须落在 bootstrap 出口所在的 crate (spec: 例外只授予一次)"
    );
    // 原载体已清场: service-core 面零豁免 (出口迁走; 该 crate 随本 change
    // 整册退役 — retire-router-vml 5.1)。
    let mut core_files = Vec::new();
    rs_files(&ws_root().join("crates/service-core/src"), &mut core_files);
    let core_allows: Vec<String> = core_files
        .iter()
        .filter_map(|f| {
            let src = std::fs::read_to_string(f).ok()?;
            let n = src.matches("#[allow(clippy::print_").count();
            (n > 0).then(|| format!("{}: {n}", f.display()))
        })
        .collect();
    assert!(
        core_allows.is_empty(),
        "service-core 不应再持豁免 (出口已迁 logging): {core_allows:?}"
    );

    // 2) 全工作区（除 logging 已知两处）无 `#[allow(clippy::print_*]` ——
    //    出口 + 控制台镜像两处由上面钉死，其余一律不许开第三口。
    //    change `retire-router-vml` 5.1：原 service-plugin 扫描面随插件面
    //    退役，扩至全 crates 面（主 crate src 有既有豁免, 不入本守卫原域）。
    let mut others = Vec::new();
    let crates_dir = ws_root().join("crates");
    if let Ok(entries) = std::fs::read_dir(&crates_dir) {
        for entry in entries.flatten() {
            let p = entry.path();
            if p.file_name().is_some_and(|n| n == "logging") {
                continue; // 已知两处豁免由上面钉死
            }
            rs_files(&p.join("src"), &mut others);
        }
    }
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
        "logging 之外不得自开 print 豁免 (改走 logging::bootstrap_warn): {stray:?}"
    );
}

#[test]
fn raw_print_line_detector_ignores_eprintln_and_comments() {
    // 守卫自身的自测 (防止 match 写得过宽/过窄):
    let src = "\
// println!(\"注释里的不算\")\n\n// 另一注释 eprintln!\nfn f() {\n    eprintln!(\"错误流不算 println\");\n    writeln!(std::io::stderr().lock(), \"x\");\n    println!(\"直写\");\n}\n";
    assert_eq!(raw_print_lines(src), vec![7], "只应命中最末的 println! 行");
}
