//! merge-workspace-domain task 4.2：launcher 三层纪律零例外 —— 源码红线。
//!
//! 对应 `view-model` 四区条款场景 **"The launcher's view-model holds no
//! bus contact"**（本 change delta: view → LauncherVM → 纯函数）：
//!
//! 1. **view 零 I/O** —— `launcher/mod.rs` 的非测试区（`mod tests` 之前，
//!    即渲染 + 事件胶水）零 `fs::`；磁盘只住纯函数模块（`model` / `history`
//!    / `store`，D17 的实际产出）。
//! 2. **LauncherVM 零 I/O** —— `launcher/vm.rs` 无 `std::fs` / `std::io`。
//! 3. **LauncherVM 不挂总线** —— `launcher/vm.rs` 无 transport 词汇；
//!    它先于 `ServiceLayer::bootstrap` 存在、交棒即亡，delta 成文
//!    "不挂总线、不享有任何豁免通道"。
//!
//! 形态照 `agent-subsystem/tests/liveness_no_subscription.rs` 的源码红线
//! 先例（BANNED token + 递归扫 `.rs`）。**只读源码、不链接主 crate**
//! （本包是 bin-only，`tests/` 无法 `use` 主 crate —— 同 `log_guards.rs`）。

use std::fs;
use std::path::{Path, PathBuf};

/// view 区禁的 token：磁盘 I/O（纯函数模块与测试不受此限）。
const VIEW_BANNED: &[&str] = &[
    "std::fs",
    "fs::create_dir_all",
    "fs::read_to_string",
    "fs::write",
    "fs::remove",
    "fs::canonicalize",
];

/// `LauncherVM` 禁的 **I/O** token。
const VM_IO_BANNED: &[&str] = &[
    "std::fs",
    "std::io",
    "read_to_string",
    "fs::create",
    "fs::write",
    "fs::remove",
];

/// `LauncherVM` 禁的 **总线 transport** token（`manager.tell` / `listener` /
/// 提交面，与"裸取 transport 成员同罪"的那几个）。
const VM_BUS_BANNED: &[&str] = &[
    "manager",
    "listener",
    "Envelope",
    "Route::",
    "submit(",
    ".tell(",
    ".ask(",
    "Corr",
];

fn launcher_src() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("src").join("launcher")
}

/// 命中的禁词（**按 token 归类，不按行内容** —— 一行同时含 I/O 与
/// transport 词时，若按行分类会把后者一并剔除、造成漏网）。
///
/// 返回 `token -> 首个命中行`。
fn hits(text: &str, banned: &[&str]) -> Vec<(String, String)> {
    let mut out = Vec::new();
    for (i, line) in text.lines().enumerate() {
        for token in banned {
            if line.contains(token) && !out.iter().any(|(t, _)| t == token) {
                out.push((token.to_string(), format!("L{}: {line}", i + 1)));
            }
        }
    }
    out
}

/// 只留 I/O 类命中。
fn only_io(found: &[(String, String)]) -> Vec<String> {
    found
        .iter()
        .filter(|(t, _)| VM_IO_BANNED.contains(&t.as_str()))
        .map(|(t, at)| format!("`{t}` at {at}"))
        .collect()
}

/// 只留 transport 类命中。
fn only_bus(found: &[(String, String)]) -> Vec<String> {
    found
        .iter()
        .filter(|(t, _)| VM_BUS_BANNED.contains(&t.as_str()))
        .map(|(t, at)| format!("`{t}` at {at}"))
        .collect()
}

/// 4.2 · view 区（渲染 + 事件胶水）零磁盘 I/O。
///
/// 磁盘只住纯函数模块（`model` / `history` / `store`）—— D17 抽取的
/// 实际产出继续有效；这里钉住"抽取后没有回流"。
#[test]
fn launcher_view_never_touches_disk() {
    let text = fs::read_to_string(launcher_src().join("mod.rs")).expect("读 launcher/mod.rs");
    // `mod tests {` 之前 = 非测试区（测试夹具允许 fs，不在门内）。
    let head: &str = &text[..text
        .find("\nmod tests {")
        .expect("launcher/mod.rs 应含 mod tests")];
    let found: Vec<String> = hits(head, VIEW_BANNED)
        .iter()
        .map(|(t, at)| format!("`{t}` at {at}"))
        .collect();
    assert!(
        found.is_empty(),
        "view 区直调 fs（磁盘只应住 model/history/store 纯函数模块）: {found:?}"
    );
}

/// 4.2 · `LauncherVM` 零 I/O（模型区判据之一：零 gpui、零 IO）。
#[test]
fn launcher_vm_never_touches_disk() {
    let text = fs::read_to_string(launcher_src().join("vm.rs")).expect("读 launcher/vm.rs");
    let io_hits = only_io(&hits(&text, VM_IO_BANNED));
    assert!(
        io_hits.is_empty(),
        "LauncherVM 触 IO（它是纯状态，fs 由 shell 调纯函数后作参数回灌）: {io_hits:?}"
    );
}

/// 4.2 · `LauncherVM` 不挂总线 —— 四区条款场景 "The launcher's
/// view-model holds no bus contact" 的可断言形式。
///
/// 它先于 `ServiceLayer::bootstrap` 存在（那时 VM root 还不存在）、交棒
/// 即亡、无服务下属 —— 持任何 transport 句柄都无处可发。
#[test]
fn launcher_vm_holds_no_bus_contact() {
    let text = fs::read_to_string(launcher_src().join("vm.rs")).expect("读 launcher/vm.rs");
    let bus_hits = only_bus(&hits(&text, VM_BUS_BANNED));
    assert!(
        bus_hits.is_empty(),
        "LauncherVM 挂了总线（delta 成文: 不挂总线、不享有任何豁免通道）: {bus_hits:?}"
    );
}
