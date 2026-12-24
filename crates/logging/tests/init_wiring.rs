//! init 接线集成测试（task 1.2/1.5 验证）：全局注册、经 `log` 宏的记录
//! 进 ring 与文件、幂等。

use logging::{DEFAULT_KEEP, DEFAULT_MAX_SIZE, InitOptions};

fn temp_dir(tag: &str) -> std::path::PathBuf {
    let nanos = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap()
        .as_nanos();
    let dir =
        std::env::temp_dir().join(format!("logging-init-{}-{tag}-{nanos}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    dir
}

#[test]
fn init_registers_global_and_is_idempotent() {
    let dir = temp_dir("wire");
    let opts = InitOptions {
        dir: Some(dir.clone()),
        spec: "debug".into(),
        max_size: DEFAULT_MAX_SIZE,
        keep: DEFAULT_KEEP,
        console: false,
    };
    let f1 = logging::init_with(opts.clone());

    // 经 log 宏 (全局 logger = 我们的 funnel) → ring + 文件
    app_core::log::info!(target: "init_test", "经全局宏的记录");
    let snap = logging::ring().snapshot();
    assert!(
        snap.iter()
            .any(|e| e.msg == "经全局宏的记录" && e.src == "host"),
        "ring 应含经全局宏的记录: {snap:?}"
    );
    // 启动标记 (spec: Launcher-phase records are captured)
    assert!(
        snap.iter()
            .any(|e| e.msg.starts_with("logging initialized"))
    );

    // 文件同源 (单漏斗: 同一记录既进 ring 也进文件)
    let in_file = std::fs::read_dir(&dir)
        .unwrap()
        .filter_map(|e| e.ok())
        .any(|e| {
            std::fs::read_to_string(e.path())
                .map(|c| c.contains("经全局宏的记录"))
                .unwrap_or(false)
        });
    assert!(in_file, "文件应含同一记录 (单漏斗同源)");

    // 幂等: 二次 init 首次生效
    let f2 = logging::init_with(InitOptions {
        spec: "error".into(),
        ..opts
    });
    assert!(std::ptr::eq(f1, f2), "重复 init 首次生效");

    let _ = std::fs::remove_dir_all(&dir);
}
