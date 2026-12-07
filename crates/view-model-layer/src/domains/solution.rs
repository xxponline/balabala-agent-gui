//! solution 域残留: `worktree_gate` 判决纯函数。
//!
//! change merge-workspace-domain 3.1: `SolutionVM`（树镜像 / 操作与 load
//! 台账 / 行徽标 / 表单乐观态）已整体并入 `WorkspaceVM` —— solution 与
//! workspace 是同一份数据边界（P2），分两个 VM 属历史混血。本文件只留
//! `worktree_gate`（纯路径比较, 3.2 起改挂 WorkspaceVM 方法）与它的
//! 判决测试; 台账测试随实现迁 `workspace.rs`。

/// delete-worktree 会话前置门的**判决本体**(task 2.10, D26; change
/// agent-worktree-sessions D2 路线 A)。
///
/// 原实现把 `fs::canonicalize` 磁盘调用混在判决里(app.rs 内联闭包)——
/// "判决里混了 IO"是第三类越界。现拆开:
/// - 规范化归宿主能力(`crate::host::canonicalize_or_self`),shell 在
///   事件边界把一切路径**先规范后入参**;
/// - 本函数只剩纯路径比较,无头可断(输入全是规范化后的事实)。
///
/// 返回 `Some((所属 project 名, 占住它的会话名))` = 应拦下;
/// `None` = 无主 worktree 或无会话占用, 放行。
///
/// 入参形状(全部 canonical 化):
/// - `wt_canon`: 待删 worktree 的规范化路径;
/// - `projects`: `(owner 名, [canon worktree 路径], canon 所属 root)`;
/// - `sessions`: `(会话名, canon project_root)`。
pub fn worktree_gate(
    wt_canon: &std::path::Path,
    projects: &[(String, Vec<std::path::PathBuf>, std::path::PathBuf)],
    sessions: &[(String, std::path::PathBuf)],
) -> Option<(String, String)> {
    // 找 wt 的属主 (原判决: worktree 路径全等 —— canon 后比较)
    let (owner_name, owner_wts, owner_root) = projects
        .iter()
        .find(|(_, wts, _)| wts.iter().any(|w| w == wt_canon))?;
    // 属主 root 或 worktree 根下有任意状态的会话 (含 Exited) → 拦
    let (busy, _) = sessions
        .iter()
        .find(|(_, root)| root == owner_root || owner_wts.iter().any(|w| w == root))?;
    Some((owner_name.clone(), busy.clone()))

}

#[cfg(test)]
mod gate_tests {
    use super::worktree_gate;
    use std::path::PathBuf;

    fn projects() -> Vec<(String, Vec<PathBuf>, PathBuf)> {
        vec![
            ("alpha".into(), vec![PathBuf::from("/repo/wt-a")], PathBuf::from("/repo")),
            ("beta".into(), vec![PathBuf::from("/other/wt-b1"), PathBuf::from("/other/wt-b2")], PathBuf::from("/other")),
        ]
    }

    /// 纯比较三面: 属主命中 / 无主放行 / 有主无会话放行。
    #[test]
    fn gate_verdicts_are_pure_path_equality() {
        let p = projects();
        // wt-a 属 alpha, 但 alpha 无会话 → 放行
        assert_eq!(worktree_gate(PathBuf::from("/repo/wt-a").as_path(), &p, &[]), None);
        // 会话在 alpha 的 root 上 → 拦, 点名 owner+session
        let s = vec![("pi-1".to_string(), PathBuf::from("/repo"))];
        assert_eq!(
            worktree_gate(PathBuf::from("/repo/wt-a").as_path(), &p, &s),
            Some(("alpha".into(), "pi-1".into()))
        );
        // 会话直接挂在 worktree 根上 → 拦
        let s2 = vec![("pi-2".to_string(), PathBuf::from("/other/wt-b2"))];
        assert_eq!(
            worktree_gate(PathBuf::from("/other/wt-b2").as_path(), &p, &s2),
            Some(("beta".into(), "pi-2".into()))
        );
        // 无主 worktree → 放行 (spec: 门只管有主的)
        assert_eq!(worktree_gate(PathBuf::from("/stray").as_path(), &p, &s2), None);
    }
}
