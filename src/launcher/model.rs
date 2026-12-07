//! Launcher 磁盘面纯函数（task 2.9 起, design D17 抽取; change
//! merge-workspace-domain T5 起由 LauncherVM 消费）。
//!
//! **D17 曾裁定「Launcher 不建 VM」**，理由是：为它立 VM 须给
//! `view-model-layer` 能力补一条「VM 不必挂总线」的例外，等于让原则为
//! 特例让路。**该否决已由本 change 的 T5 取代**——LauncherVM 成立，但
//! **明文不挂总线**（服务未起、交棒即亡，本就无总线可挂）；例外从 D17
//! 担心的「隐性破例」变成 delta 里的成文条款（「不挂总线、不享有任何
//! 豁免通道」），原则并未被悄悄让路。
//!
//! **D17 的实际产出继续有效**：磁盘调用抽成本模块的纯函数（无头可测），
//! 渲染体内零 I/O。分工为 **shell 区的内部壳层调这里的纯函数，结果作
//! 命令参数回灌 LauncherVM**；本模块仍是 IO 的正经住处。
//!
//! 分区归属：本模块属 **shell 区的宿主能力**（D25 第四区）—— 主 crate 内
//! 的纯函数，无 gpui 句柄、无头可测；**不在** `view-model-layer` crate
//! （那里零 IO 的门守的是 VM，宿主能力恰恰就是"IO 的正经住处"）。
//!
//! **change merge-workspace-domain 1.2**：`precheck` / `create` 的数据语义
//! （marker 校验、写两文件）与 `Choice` 判决已迁
//! `workspace-service::lifecycle`（数据边界 P2），本模块留**薄壳 re-export**
//! —— `model::precheck` / `model::create` / `model::Choice` 三个读口形状
//! 不变，`launcher::mod` 与测试零改动。历史读取 / legacy 播种 / picker
//! 规范化仍住这里（B 类，随 change tasks 2.1 归位）。

use std::path::{Path, PathBuf};

use crate::launcher::history::History;

/// 预检判决与创建落盘的读口 —— 实现在 `workspace-service::lifecycle`
/// （经 D2 门面 `view_model_layer::types::solution` 取，不直连服务 crate）。
pub use view_model_layer::types::solution::lifecycle::{Choice, create, precheck};

/// 读历史（构造时一次，只读；写侧 `commit_open` 的 push 仍归主窗 —
/// 两窗不共享状态，只交接 path）。
pub fn history_entries(history_path: &Path) -> Vec<PathBuf> {
    History::load_at(history_path).recent
}

/// picker 回填路径规范化（canonicalize 失败保留原路径 — 同今）。
pub fn normalize_pick(picked: PathBuf) -> PathBuf {
    std::fs::canonicalize(&picked).unwrap_or(picked)
}

/// legacy `.workspaces.json` 一次性播种（design D2, 读侧归 Launcher）。
///
/// 改动才写盘；播种本身永不改写 legacy 文件（workspace-management:
/// Legacy migration — the application SHALL NOT rewrite the legacy file）。
pub fn seed(history_path: &Path, legacy_path: &Path) {
    let mut history = History::load_at(history_path);
    if crate::launcher::store::seed_legacy(&mut history, legacy_path)
        && let Err(e) = history.save_at(history_path)
    {
        log::warn!("workspace history save failed: {e}");
    }
}

#[cfg(test)]
mod tests {
    //! 无头直断磁盘结果（D17 验收面）。
    //!
    //! `precheck` / `create` 的两条磁盘断言随实现迁
    //! `workspace-service::lifecycle::precheck_tests`（断言零改写）；
    //! 本模块保留 legacy 播种的只读契约。

    use super::*;
    use std::fs;
    use std::sync::atomic::{AtomicU64, Ordering};

    fn temp_dir(tag: &str) -> PathBuf {
        static N: AtomicU64 = AtomicU64::new(0);
        let n = N.fetch_add(1, Ordering::Relaxed);
        let pid = std::process::id();
        let dir = std::env::temp_dir().join(format!("launcher-model-{tag}-{pid}-{n}"));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        dir
    }

    /// seed：legacy 条目进历史且**只读不改写** legacy 文件；二次调用幂等
    /// （写盘含 seeded 标志，不再回读 legacy）。
    #[test]
    fn seed_imports_legacy_without_rewriting_it() {
        let history = temp_dir("seed-h").join("history.json");
        let legacy = temp_dir("seed-l").join(".workspaces.json");
        fs::write(
            &legacy,
            r#"{"workspaces":["/legacy/ws"]}"#,
        )
        .unwrap();
        let before = fs::read_to_string(&legacy).unwrap();

        seed(&history, &legacy);
        let entries = history_entries(&history);
        assert_eq!(entries, vec![PathBuf::from("/legacy/ws")], "播种进历史");

        seed(&history, &legacy);
        assert_eq!(history_entries(&history), entries, "二次幂等不重复");
        assert_eq!(fs::read_to_string(&legacy).unwrap(), before, "legacy 只读");
        let _ = fs::remove_dir_all(legacy.parent().unwrap());
        let _ = fs::remove_dir_all(history.parent().unwrap());
    }
}
