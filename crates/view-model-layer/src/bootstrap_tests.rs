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
