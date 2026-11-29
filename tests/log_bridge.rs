//! add-core-logging task 2.4：宿主镜像 tracing→log 桥（spec logging:
//! "Framework tracing event becomes a record" / "Dependency logs from the
//! host image are collected"）。机制 = tracing 的 `log` feature（无
//! dispatcher 时事件同时发 log 记录）→ 本进程单漏斗。

#[test]
fn tracing_event_becomes_log_record() {
    let nanos = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap()
        .as_nanos();
    let log_dir = std::env::temp_dir().join(format!(
        "log-bridge-{}-{nanos}",
        std::process::id()
    ));
    std::fs::create_dir_all(&log_dir).unwrap();

    logging::init_with(logging::InitOptions {
        dir: Some(log_dir.clone()),
        spec: "trace".into(),
        max_size: logging::DEFAULT_MAX_SIZE,
        keep: logging::DEFAULT_KEEP,
        console: false,
    });

    // 同步路径: tracing 宏 → log 记录 → 漏斗 (ring + 文件), 无需等待
    tracing::info!(target: "gpui_base::measure", "host tracing bridge probe");

    let snap = logging::ring().snapshot();
    let rec = snap
        .iter()
        .find(|e| e.msg == "host tracing bridge probe")
        .unwrap_or_else(|| panic!("ring 应含 tracing 桥记录: {snap:?}"));
    assert_eq!(rec.target, "gpui_base::measure");
    assert_eq!(rec.level, "INFO");
    assert_eq!(rec.src, "host");
    assert_eq!(rec.tag, "gpui-base", "DisplayTag 从 tracing target 派生");

    // 文件同源 (单漏斗)
    let in_file = std::fs::read_dir(&log_dir)
        .unwrap()
        .filter_map(|e| e.ok())
        .any(|e| {
            std::fs::read_to_string(e.path())
                .map(|c| c.contains("host tracing bridge probe"))
                .unwrap_or(false)
        });
    assert!(in_file, "JSONL 文件应含同一 tracing 桥记录");

    let _ = std::fs::remove_dir_all(&log_dir);
}
