//! change `restore-print-lint-gate` task 2.2：降级路径的诊断可见且不重复。
//!
//! spec `logging` — "Logger bootstrap failures report through stderr":
//! 日志文件不可用时应**恰好一行** stderr 命名降级状态，进程继续运行。
//!
//! 自举告警直写 fd 2（不经 `app_core::log` 宏，也不经 libtest 的 print 捕获），故用
//! 自执行子进程把父进程的 stderr 收回来断言——这是唯一能验证"真的落到
//! stderr 且只有一行"的方式（进程内捕获拿不到自己已写出的 fd）。

use std::path::PathBuf;

/// 子进程标记：存在即执行降级并返回（由父进程的同一个测试函数处理）。
const CHILD_ENV: &str = "LOGGING_BOOTSTRAP_CHILD_DIR";

fn temp_base(tag: &str) -> PathBuf {
    let nanos = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap()
        .as_nanos();
    let base = std::env::temp_dir().join(format!(
        "logging-bootstrap-{tag}-{}-{nanos}",
        std::process::id()
    ));
    std::fs::create_dir_all(&base).unwrap();
    base
}

#[test]
fn degraded_start_logs_exactly_one_prefixed_line_to_stderr() {
    // ---- 子进程分支：真的走一次降级启动 ----
    if let Ok(dir) = std::env::var(CHILD_ENV) {
        logging::init_with(logging::InitOptions {
            // 路径被文件占住 → create_dir_all 失败 → file=None 降级
            dir: Some(PathBuf::from(dir)),
            spec: "debug".into(),
            ..logging::InitOptions::production()
        });
        // 降级后漏斗仍可用（进程没被日志阻断）
        log::info!(target: "bootstrap.test", "降级后记录仍可达");
        return;
    }

    // ---- 父进程分支：起子进程并检查 stderr ----
    let base = temp_base("degrade");
    let blocker = base.join("blocker");
    std::fs::write(&blocker, b"x").unwrap();
    let bad_dir = blocker.join("logs");

    let out = std::process::Command::new(std::env::current_exe().unwrap())
        .args([
            "--exact",
            "degraded_start_logs_exactly_one_prefixed_line_to_stderr",
            "--nocapture",
            "--test-threads=1",
        ])
        .env(CHILD_ENV, &bad_dir)
        .output()
        .expect("自执行子进程可启动");

    let stderr = String::from_utf8_lossy(&out.stderr);
    assert!(
        out.status.success(),
        "降级不得阻断启动/测试: status={:?} stderr={stderr}",
        out.status
    );

    let lines: Vec<&str> = stderr
        .lines()
        .filter(|l| l.starts_with("[logging] "))
        .collect();
    assert_eq!(
        lines.len(),
        1,
        "每次降级事件恰一行自举告警（delegate 不得重复写）: {lines:?}\n完整 stderr:\n{stderr}"
    );
    assert!(
        lines[0].contains("日志目录创建失败") && lines[0].contains("降级无文件输出"),
        "告警须命名降级状态: {}",
        lines[0]
    );

    let _ = std::fs::remove_dir_all(&base);
}
