//! 测试装配（VM 零 IO 门的 `*_tests.rs` 例外面）：`temp_scan` 建目录属
//! 调用方 fixture，不是 VM 逻辑 —— 生产文件零 IO 门见 tasks.md 2.10 /
//! design D27。

use crate::*;
use std::path::PathBuf;
use std::time::{SystemTime, UNIX_EPOCH};

fn temp_scan(tag: &str) -> PathBuf {
    let nanos = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap()
        .as_nanos();
    let dir = std::env::temp_dir().join(format!("vm-layer-{tag}-{}-{nanos}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    dir
}

/// task 1.1 冒烟: 骨架迁入后装载面不变 —— core.fake + 六服务进 Catalog、
/// mailbox 建成 (订阅时序补给的 StateChange 已投进 mailbox 与否取决于
/// 各服务翻转时机, 不在此断言 — 主 crate `bootstrap_loads_core_fake_and_
/// subscribes` 及 watch 握手段测试钉那条链路)。
#[test]
fn bootstrap_loads_core_and_six_services() {
    let dir = temp_scan("boot");
    let mut root =
        ViewModelRoot::bootstrap(&dir, agent_service::service::agent_service_factory)
            .expect("bootstrap");
    for svc in [
        "core.fake",
        "agent",
        "solution",
        "asset",
        "lua",
        "cpp",
        "missive",
    ] {
        assert!(
            root.manager.has_service(&svc.into()),
            "Catalog 登记 {svc}"
        );
    }
    // mailbox 可 poll (listener 已建, 拉模式入口在位); 消费掉避免悬挂件
    if root.listener.poll() {
        let _ = root.listener.drain();
    }
}

/// task 4.1 断言下移: 六域 watch 握手补发在 **root.drain** 层的无头钉
/// —— 刚 load 的实例仍 loading, tell 被 fail-fast 拒; Available 状态
/// 事件到达的那拍补发 (一次性守卫)。主 crate 同款测试保留其装配位。
#[test]
fn pump_once_resends_watches_after_available() {
    let dir = temp_scan("watch");
    let mut root =
        ViewModelRoot::bootstrap(&dir, agent_service::service::agent_service_factory)
            .expect("bootstrap");
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(8);
    loop {
        root.drain();
        // change workspace-kameo-migration: workspace watch 改 typed
        // (VM ensure_service 自持) —— envelope 握手只剩 agent。
        let done = root.watch.agent_watch_sent;
        if done {
            break;
        }
        assert!(std::time::Instant::now() < deadline, "watch 握手未在窗口内补齐");
        std::thread::sleep(std::time::Duration::from_millis(10));
    }
    // 二次守卫: 已发位不因再泵翻转 (一次性)
    for _ in 0..3 {
        root.drain();
    }
    assert!(root.watch.agent_watch_sent);
}
