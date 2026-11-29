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
