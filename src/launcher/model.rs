//! Launcher 磁盘面纯函数（task 2.9, design D17）。
//!
//! **Launcher 不建 VM**（D17 裁定）：它先于总线存在（`main.rs` 只开
//! Launcher 窗，`ServiceLayer::bootstrap` 发生在 `TerminalApp::new` 内），
//! 交棒即亡、无服务下属。为它立 VM 等于让"VM 必挂总线"的原则给特例让路 —
//! 而 View 越界的实质（渲染体里做 I/O）由本模块的直接抽取消除：
//! `LauncherView` 只剩 rfd 胶水 + 渲染，磁盘调用全部住这里，普通
//! `#[test]`（无窗、无 cx）即可断磁盘结果。
//!
//! 分区归属：本模块属 **shell 区的宿主能力**（D25 第四区）—— 主 crate 内
//! 的纯函数，无 gpui 句柄、无头可测；**不在** `view-model-layer` crate
//! （那里零 IO 的门守的是 VM，宿主能力恰恰就是"IO 的正经住处"）。

use std::path::{Path, PathBuf};

use crate::project_model::{self, MarkerStatus};
use crate::workspace::history::History;

/// `choose` 的建议性预检结局（design D4：关卡不能把自己踢出去 —
/// 失败就地报错并留在原地，只有校验通过才交棒）。
#[derive(Debug)]
pub enum Choice {
    /// 合法工作区 → 交棒主窗。
    Handoff,
    /// marker 缺失 → 弹确认创建。
    CreateConfirm,
    /// 目录不存在 / marker 损坏 → 就地报错文案。
    Error(String),
}

/// 读历史（构造时一次，只读；写侧 `commit_open` 的 push 仍归主窗 —
/// 两窗不共享状态，只交接 path）。
pub fn history_entries(history_path: &Path) -> Vec<PathBuf> {
    History::load_at(history_path).recent
}

/// 建议性预检：目录存在性 + marker 状态合成一个判决（原散在
/// `LauncherView::choose` 体内，task 2.9 抽纯）。
pub fn precheck(path: &Path) -> Choice {
    if !path.is_dir() {
        return Choice::Error(format!("{} does not exist", path.display()));
    }
    match project_model::marker_status(path) {
        MarkerStatus::Corrupt(msg) => Choice::Error(msg),
        MarkerStatus::Missing => Choice::CreateConfirm,
        MarkerStatus::Valid(_) => Choice::Handoff,
    }
}

/// 工作区标识写入（marker + solutions 两文件落盘）。Ok = 已创建，
/// 交棒由壳执行；Err = 就地报错文案（红条契约同今）。
pub fn create(path: &Path) -> Result<(), String> {
    project_model::create_workspace_files(path)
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
    if crate::workspace::store::seed_legacy(&mut history, legacy_path)
        && let Err(e) = history.save_at(history_path)
    {
        log::warn!("workspace history save failed: {e}");
    }
}

#[cfg(test)]
mod tests {
    //! D17 验收：无头直接调 `launcher::model` 断磁盘结果（无窗、无 cx）。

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

    /// create = 工作区标识写入：两文件落盘且可被 precheck 判 Valid。
    #[test]
    fn create_writes_workspace_identity_files() {
        let ws = temp_dir("create");
        let _ = fs::remove_dir_all(&ws);
        assert!(matches!(precheck(&ws), Choice::Error(_)), "目录不存在 = 就地报错");
        fs::create_dir_all(&ws).unwrap();
        assert!(matches!(precheck(&ws), Choice::CreateConfirm), "空目录缺 marker");
        create(&ws).expect("落盘两文件");
        assert!(ws.join(crate::project_model::files::MARKER_FILE).exists());
        assert!(ws.join(crate::project_model::files::SOLUTIONS_FILE).exists());
        assert!(matches!(precheck(&ws), Choice::Handoff), "创建后预检放行");
        let _ = fs::remove_dir_all(&ws);
    }

    /// 坏 marker → 预检点名报错（交棒前拦下, 主窗不必 fatal）。
    #[test]
    fn corrupt_marker_precheck_errors_with_message() {
        let ws = temp_dir("corrupt");
        create(&ws).unwrap();
        fs::write(ws.join(crate::project_model::files::MARKER_FILE), "{oops").unwrap();
        match precheck(&ws) {
            Choice::Error(msg) => assert!(!msg.is_empty(), "损坏必须点名"),
            other => panic!("应拦下: {other:?}"),
        }
        let _ = fs::remove_dir_all(&ws);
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
