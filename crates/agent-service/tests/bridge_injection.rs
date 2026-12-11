//! change `add-agent-ask-tool` task 2.2：`spawn_with_bridge` 装配取证 ——
//!
//! 1. 子进程 argv 带 `-e <bridge.ts>`（指向**存在**的 TS 扩展）；
//! 2. env 带桥地址（只回环）与非空 token（清单不走 env/argv）；
//! 3. Drop 会话 = 桥停听（`BridgeServer::Drop` 置停止位，接纳线程随退）。
//!
//! 假 pi 走根 crate 共享夹具 `tests/fixtures/fake_pi.rs`（rustc 按需编译；
//! 二进制名含 `rpc` 进 rpc 分支，`rpc-bridge-dump` 标记 = 落盘 argv/env）。

use agent_service::rpc_io::RpcSessionIo;
use pi_shell_rs::rpc::{ToolExecResult, ToolInjection, ToolSpec};
use std::fs;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

/// 跨平台假 pi（二进制名含 `rpc` → 走 `rpc_main`，认 `rpc-bridge-dump` 标记）。
fn ensure_fake_rpc_pi() -> PathBuf {
    let src = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("..")
        .join("..")
        .join("tests")
        .join("fixtures")
        .join("fake_pi.rs");
    let mtime = fs::metadata(&src)
        .and_then(|m| m.modified())
        .ok()
        .and_then(|t| t.duration_since(UNIX_EPOCH).ok())
        .map(|d| d.as_millis())
        .unwrap_or(0);
    let exe = if cfg!(windows) { ".exe" } else { "" };
    let out = std::env::temp_dir().join(format!("balabala-fake-pi-rpc-{mtime}{exe}"));
    if out.exists() {
        return out;
    }
    let seq = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap()
        .as_nanos();
    let tmp = std::env::temp_dir().join(format!(
        "balabala-fake-pi-rpc-{mtime}-{}-{seq}.tmp{exe}",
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
    let _ = fs::remove_file(tmp.with_extension("pdb"));
    match fs::rename(&tmp, &out) {
        Ok(_) => out,
        Err(_) if out.exists() => {
            let _ = fs::remove_file(&tmp);
            out
        }
        Err(_) => tmp,
    }
}

/// 独立 cwd（夹具往 cwd 写取证与日志文件，各测试互不串）。
fn temp_cwd(tag: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!(
        "bridge-injection-{tag}-{}-{}",
        std::process::id(),
        SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap()
            .as_nanos()
    ));
    fs::create_dir_all(&dir).expect("测试 cwd 应可建");
    dir
}

/// 装配取证全链：argv `-e` + 桥 env + Drop 停听（design D4）。
#[test]
fn bridge_reaches_child_argv_and_env_and_drop_stops_listener() {
    let bin = ensure_fake_rpc_pi();
    let cwd = temp_cwd("assembly");
    fs::write(cwd.join("rpc-bridge-dump"), "").expect("取证标记应写出");

    let injection = ToolInjection {
        tools: vec![ToolSpec {
            name: "probe_tool".to_string(),
            label: None,
            description: "装配取证用工具".to_string(),
            parameters: serde_json::json!({"type": "object", "properties": {}}),
            prompt_snippet: None,
            prompt_guidelines: None,
        }],
        executor: std::sync::Arc::new(|_, _| ToolExecResult::ok("x")),
    };
    let io = RpcSessionIo::spawn_with_bridge_and_bin(bin.to_str().unwrap(), &cwd, injection)
        .expect("桥装配 spawn 应成功");

    // 1) argv：`-e` 指向存在的 TS 扩展（探活返回 ⇒ 取证已落盘，时序确定）。
    let argv = fs::read_to_string(cwd.join("argv.txt")).expect("argv 取证应落盘");
    let lines: Vec<&str> = argv.lines().collect();
    let pos = lines
        .iter()
        .position(|l| *l == "-e")
        .unwrap_or_else(|| panic!("argv 必含 -e: {argv}"));
    let ext = lines
        .get(pos + 1)
        .unwrap_or_else(|| panic!("-e 后必有扩展路径: {argv}"));
    assert!(ext.ends_with(".ts"), "扩展必须是 TS: {ext}");
    assert!(Path::new(ext).is_file(), "-e 指向的文件必须存在: {ext}");

    // 2) env：回环地址 + 非空 token（清单本身不进 env/argv）。
    let env = fs::read_to_string(cwd.join("bridge-env.txt")).expect("env 取证应落盘");
    let (addr, token) = env.trim().split_once('|').expect("addr|token 形态");
    assert!(addr.starts_with("127.0.0.1:"), "只监听回环: {addr}");
    assert!(!token.is_empty(), "token 必须非空");

    // 桥在听（Drop 前可达）。
    std::net::TcpStream::connect(addr).unwrap_or_else(|e| panic!("Drop 前桥必须可达: {addr}: {e}"));

    // 3) Drop 会话 → 桥停听（接纳线程 ~10ms 轮询退出；1s 内必须拒绝）。
    drop(io);
    let deadline = Instant::now() + Duration::from_secs(1);
    loop {
        if std::net::TcpStream::connect(addr).is_err() {
            break;
        }
        assert!(
            Instant::now() < deadline,
            "Drop 后桥仍在听: {addr}"
        );
        std::thread::sleep(Duration::from_millis(20));
    }

    let _ = fs::remove_dir_all(&cwd);
}
