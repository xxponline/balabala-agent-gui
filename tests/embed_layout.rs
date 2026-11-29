//! α 渲染管线布局回归：embed ANSI → vt100 → 网格文本（spec: Terminal
//! output rendering 的"输入框贴底"验收项）。
//!
//! 复现验收报告的缺陷：输入框应位于 VT100 网格最下面，而不是第二行。

// add-core-logging 3.3: 测试豁免 — 诊断输出是测试验收的一部分
#![allow(clippy::print_stdout)]


use std::fs;
use std::num::NonZeroU16;
use std::time::{Duration, Instant};

use pi_shell_rs::app::embed::{EmbedConfig, EmbeddedApp};

/// 按需编译共享假 pi 夹具（change fix-windows-test-baseline D1，与
/// `src/app.rs` / `crates/agent-service` 的同名助手保持同步）：rustc 出
/// 到 temp 缓存（源 mtime 键），唯一名临时 + rename 防并行互踩。
fn ensure_fake_pi(variant: &str) -> std::path::PathBuf {
    let src = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("tests")
        .join("fixtures")
        .join("fake_pi.rs");
    let mtime = std::fs::metadata(&src)
        .and_then(|m| m.modified())
        .ok()
        .and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok())
        .map(|d| d.as_millis())
        .unwrap_or(0);
    let exe = if cfg!(windows) { ".exe" } else { "" };
    let out = std::env::temp_dir().join(format!("balabala-fake-pi{variant}-{mtime}{exe}"));
    if out.exists() {
        return out;
    }
    // 串行化编译：并行首跑各起一个 rustc 会把冷路径拖过测试等待预算
    // （实测4并发 → 会话创建超时）；等锁期间赢家建好则直接用。
    static COMPILE_LOCK: std::sync::Mutex<()> = std::sync::Mutex::new(());
    let _guard = COMPILE_LOCK.lock().unwrap_or_else(|e| e.into_inner());
    if out.exists() {
        return out;
    }
    let seq = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_nanos())
        .unwrap_or(0);
    let tmp = std::env::temp_dir().join(format!(
        "balabala-fake-pi{variant}-{mtime}-{}-{seq}.tmp{exe}",
        std::process::id()
    ));
    let st = std::process::Command::new("rustc")
        .arg("--edition")
        .arg("2021")
        .arg(&src)
        .arg("-o")
        .arg(&tmp)
        .status()
        .expect("rustc 应在 PATH（与 cargo 同工具链）");
    assert!(st.success(), "rustc 编译假 pi 应成功: {src:?}");
    let _ = std::fs::remove_file(tmp.with_extension("pdb")); // 孤儿调试符号不进 temp
    match std::fs::rename(&tmp, &out) {
        Ok(_) => out,
        Err(_) if out.exists() => {
            let _ = std::fs::remove_file(&tmp); // 输家用赢家的完整文件
            out
        }
        Err(_) => tmp, // 极端: 目标不可替换 → 用自己的
    }
}

/// 假 pi：记录 cwd 并对每个请求回 success（与 repo A embed 测试同款；
/// 改用共享 Rust 夹具 —— Win32 不能 spawn .sh）。
fn write_stub(_dir: &std::path::Path) -> std::path::PathBuf {
    ensure_fake_pi("")
}

#[test]
fn input_box_sits_at_bottom_of_vt100_grid() {
    let unique = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap()
        .as_nanos();
    let dir = std::env::temp_dir().join(format!("embed-layout-{}-{unique}", std::process::id()));
    fs::create_dir_all(&dir).unwrap();
    let stub = write_stub(&dir);

    let app = EmbeddedApp::spawn(EmbedConfig {
        pi_bin: Some(stub.to_str().unwrap().to_string()),
        cwd: Some(dir.clone()),
        cols: 100,
        rows: 30,
        ..Default::default()
    })
    .expect("embed spawn");

    // 收集一段完整帧（首帧 + 后续命令拉取帧），喂给与 GUI 相同的 vt100 解析器
    let mut ansi = Vec::new();
    let deadline = Instant::now() + Duration::from_millis(800);
    while Instant::now() < deadline {
        ansi.extend(app.take_ansi());
        std::thread::sleep(Duration::from_millis(20));
    }
    app.shutdown();
    assert!(!ansi.is_empty(), "no ANSI produced");

    let mut parser =
        vt100::Parser::new(NonZeroU16::new(30).unwrap(), NonZeroU16::new(100).unwrap(), 1000);
    parser.process(&ansi);

    // 转储网格（验收诊断用）
    let screen = parser.screen();
    let mut grid: Vec<String> = Vec::new();
    for row in 0..30 {
        let mut line = String::new();
        for col in 0..100 {
            let cell = screen.cell(row, col);
            line.push_str(cell.map(|c| c.contents()).unwrap_or(""));
        }
        grid.push(line);
    }
    println!("===== vt100 grid (30 rows x 100 cols) =====");
    for (i, line) in grid.iter().enumerate() {
        println!("{i:02}: |{line}|");
    }

    // 输入框边框标题所在行 (标题渲染为 "input(...", 首尾空格会被裁)
    let input_rows: Vec<usize> = grid
        .iter()
        .enumerate()
        .filter(|(_, l)| l.contains("input("))
        .map(|(i, _)| i)
        .collect();
    println!("input box rows: {input_rows:?}");

    // 断言: 输入框贴在网格底部区域 (最后 6 行内), 而不是顶部
    assert!(
        !input_rows.is_empty(),
        "input box not found in grid; rows dumped above"
    );
    assert!(
        input_rows.iter().all(|&r| r >= 24),
        "input box must sit at the bottom of the grid, found at rows {input_rows:?}"
    );

    let _ = fs::remove_dir_all(&dir);
}
