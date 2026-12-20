//! add-core-logging task 5.2：spec 场景抽查（self-exec 子进程模式——
//! 环境变量与 kill 只能在子进程做，不污染并行测试）。
//!
//! - `RUST_LOG` 覆盖默认 spec（spec: Environment override raises the level；
//!   默认值按 cfg：debug=Debug / release=Info —— release 跑同一测试即验
//!   release 默认）；
//! - kill -9 前记录已落盘（spec: A record is readable immediately /
//!   written before the next app_core::log call returns —— 阻塞直写，崩溃尾巴不丢）。

use std::path::PathBuf;
use std::process::Command;
use std::time::{Duration, SystemTime, UNIX_EPOCH};

fn temp_dir(tag: &str) -> PathBuf {
    let nanos = SystemTime::now().duration_since(UNIX_EPOCH).unwrap().as_nanos();
    let dir = std::env::temp_dir().join(format!("spot-{tag}-{}-{nanos}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    dir
}

fn run_child(test: &str, envs: &[(&str, &str)]) -> std::process::Output {
    let exe = std::env::current_exe().unwrap();
    let mut cmd = Command::new(&exe);
    cmd.args([test, "--exact", "--nocapture"]);
    for (k, v) in envs {
        cmd.env(k, v);
    }
    cmd.output().expect("spawn child test process")
}

#[test]
fn rust_log_env_overrides_default_spec() {
    if let Ok(expect) = std::env::var("LOG_SPEC_PROBE_EXPECT") {
        // 子进程：resolve_spec 与 init 同源
        let resolved = logging::resolve_spec();
        assert_eq!(resolved, expect, "RUST_LOG 覆盖 / cfg 默认回落");
        return;
    }
    // change retire-router-vml: 默认档含 app_core::kameo 细化 (actor 的 INFO 级
    // span chatter — lifecycle/handle_message — 滤至 warn+, debug/release
    // 两侧同语义)。
    let default_expect: &str = if cfg!(debug_assertions) {
        "debug,app_core::kameo=warn"
    } else {
        "info,app_core::kameo=warn"
    };

    // 无 RUST_LOG → cfg 默认（debug=Debug / release=Info）
    let out = run_child(
        "rust_log_env_overrides_default_spec",
        &[("LOG_SPEC_PROBE_EXPECT", default_expect)],
    );
    assert!(
        out.status.success(),
        "默认 spec 子进程失败: {}",
        String::from_utf8_lossy(&out.stderr)
    );

    // RUST_LOG=warn → 覆盖默认（spec: Environment override raises the level
    // 的反向面——此处断言"覆盖生效"本身）
    let out = run_child(
        "rust_log_env_overrides_default_spec",
        &[
            ("RUST_LOG", "warn"),
            ("LOG_SPEC_PROBE_EXPECT", "warn"),
        ],
    );
    assert!(
        out.status.success(),
        "RUST_LOG 覆盖子进程失败: {}",
        String::from_utf8_lossy(&out.stderr)
    );
}

#[test]
fn records_survive_sigkill() {
    if std::env::var_os("LOG_KILL_CHILD").is_some() {
        // 子进程：init → 打 200 条 → ready 标记 → 等死
        let dir = std::env::var("LOG_KILL_DIR").expect("LOG_KILL_DIR");
        logging::init_with(logging::InitOptions {
            dir: Some(PathBuf::from(dir.clone())),
            spec: "info".into(),
            max_size: logging::DEFAULT_MAX_SIZE,
            keep: logging::DEFAULT_KEEP,
            console: false,
        });
        for i in 0..200 {
            log::info!(target: "kill_probe", "record {i:03}");
        }
        // 标记在全部 write 返回之后 —— 父进程见标记即知 200 条已 durable
        std::fs::write(PathBuf::from(dir).join("ready"), b"1").unwrap();
        loop {
            std::thread::sleep(Duration::from_secs(60)); // 等父进程 SIGKILL
        }
    }

    let dir = temp_dir("kill");
    let out_dir = dir.clone();
    let exe = std::env::current_exe().unwrap();
    let mut child = Command::new(exe)
        .args(["records_survive_sigkill", "--exact", "--nocapture"])
        .env("LOG_KILL_CHILD", "1")
        .env("LOG_KILL_DIR", &out_dir)
        .spawn()
        .expect("spawn child");

    // 等 ready（5s 上限）
    let deadline = SystemTime::now() + Duration::from_secs(10);
    while !dir.join("ready").exists() {
        assert!(SystemTime::now() < deadline, "子进程未落 ready");
        std::thread::sleep(Duration::from_millis(20));
    }
    let _ = child.kill(); // SIGKILL（unix）——硬崩
    let _ = child.wait();

    // 读盘：200 条 kill_probe 全在（spec: written before the next app_core::log call
    // returns；阻塞直写无缓冲尾巴）
    let lines: Vec<String> = std::fs::read_dir(&dir)
        .unwrap()
        .filter_map(|e| e.ok())
        .filter(|e| e.path().extension().map_or(false, |x| x == "app_core::log"))
        .flat_map(|e| {
            std::fs::read_to_string(e.path())
                .unwrap_or_default()
                .lines()
                .map(str::to_string)
                .collect::<Vec<_>>()
        })
        .filter(|l| l.contains("\"target\":\"kill_probe\""))
        .collect();
    assert_eq!(lines.len(), 200, "kill -9 前 200 条全部落盘");
    // 首尾序：record000..199 按序
    assert!(lines[0].contains("record 000"));
    assert!(lines[199].contains("record 199"));

    let _ = std::fs::remove_dir_all(&dir);
}
